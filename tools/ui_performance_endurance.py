#!/usr/bin/env python3
"""Verify 100, 400 and 1,200-click native sessions, retaining separate PSS histories."""
from argparse import ArgumentParser
import json
from pathlib import Path

from ui_performance_compare import selection, sha
from ui_performance_report import stats


ROLES = ('desktop', 'webview', 'network')


def pss_kib(reading):
    parts = reading['pss_by_role_kib']
    assert reading['processes'] == len(ROLES) and set(parts) == set(ROLES)
    assert min(parts.values()) > 0 and sum(parts.values()) == reading['pss_kib'] <= reading['rss_kib']
    return dict(total=reading['pss_kib'], **parts)


def compare_pss(first, last):
    start, end = pss_kib(first), pss_kib(last)
    return dict(start_kib=start, end_kib=end, delta_kib={role: end[role]-k for role, k in start.items()})


def analyse_page(page, count):
    events, readings = page['events'], page['memory']
    assert [e['row'] for e in events] == [1, 2, 3, 4]*(count//4)
    assert [r['clicks'] for r in readings] == list(range(0, count+1, 10))
    for field in ('highlight_ms', 'result_ms'):
        assert all(event[field] >= 0 for event in events)
        assert page['timing_ms'][field] == stats(event[field] for event in events)
    assert sum(e['opens'] for e in events) == page['click_to_frame_opens']
    assert sum(e['preceding_opens'] for e in events) == page['between_clicks_opens']
    opens = page['click_to_frame_opens'] + page['between_clicks_opens'] + page['trailing_opens']
    memory = [pss_kib(r)['total'] for r in readings]
    windows = []
    for end in range(100, count+1, 100):
        block = events[end-100:end]
        segment = memory[end//10-10:end//10+1]
        windows.append(dict(end_click=end, minimum_kib=min(segment), maximum_kib=max(segment),
                            pss=compare_pss(readings[end//10-10], readings[end//10]),
                            **selection(block)))
    changes = [b-a for a, b in zip(memory, memory[1:])]
    remaining = {str(at): compare_pss(readings[at//10], readings[-1]) for at in (100, 400) if at < count}
    return dict(**selection(events), highlight_ms=page['timing_ms']['highlight_ms'],
                windows=windows, opens=opens, peak_kib=max(memory),
                increasing_steps=sum(x > 0 for x in changes), decreasing_steps=sum(x < 0 for x in changes),
                since_click=remaining,
                idle=compare_pss(readings[-1], page['after_idle']))


def compare(folder, extra):
    paths = (folder / 'ui-after-raw-740.json', folder / 'ui-after-raw-740-400-0.json', extra)
    reports = []
    baseline = json.loads(paths[0].read_bytes())
    info = baseline['input']
    assert (info['axis'], info['files'], info['parameters'], info['rows_per_file']) == ('raw', 7, 77, 2001)
    assert info['retained'] == 8827 and info['removed_per_file'] == 740
    assert (baseline['x11'], baseline['window']) == ([1600, 1000], [1440, 900])
    for count, path in zip((100, 400, 1200), paths, strict=True):
        run = json.loads(path.read_bytes())
        assert run['status'] == 'measured' and run['app'] == 'after'
        assert run['count'] == count and run['page_count'] == (20 if count == 100 else 0)
        for field in ('input', 'drivers_sha256', 'x11', 'window', 'memory_max_bytes'):
            assert run[field] == baseline[field], field
        for field in ('desktop_sha256', 'cli_sha256', 'summaries_sha256'):
            assert run['client'][field] == baseline['client'][field], field
        for field in ('kernel', 'architecture', 'cpus'):
            assert run['platform'][field] == baseline['platform'][field], field
        assert not run['platform']['disable_compositing']
        assert 0 < run['memory_peak_bytes'] < run['memory_max_bytes'] <= 2400*1024*1024
        reports.append(dict(sha256=sha(path), count=count, platform=run['platform'],
                            peak_bytes=run['memory_peak_bytes'],
                            estimates=analyse_page(run['estimates'], count),
                            trace=analyse_page(run['trace'], count)))
    return reports


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path, help='directory containing the primary 100 and 400-click records')
    parser.add_argument('extra', type=Path, help='independent 1,200-click record')
    args = parser.parse_args()
    print(json.dumps(compare(args.folder, args.extra), indent=2, sort_keys=True))
