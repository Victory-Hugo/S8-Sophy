#!/usr/bin/env python3
"""Verify the independent V7 WebKit diagnostic results. No source data required."""
from argparse import ArgumentParser
from collections import Counter
from hashlib import sha256
import json
from pathlib import Path

from ui_performance_report import stats


def drag(item):
    assert len(item['motions']) == 120
    assert item['motions'] == sorted(item['motions'])
    assert item['duration_s'] >= 2
    assert item['motions'][-1] <= 1_000 * item['duration_s'] + 1
    seen, previous = [], 0
    for row, when in item['states']:
        assert 0 <= row < 7 and previous != row
        seen.append(when)
        previous = row
    assert seen == sorted(seen)
    # The elapsed time is stored to three decimal places.
    assert abs(item['changes_s'] - len(seen)/item['duration_s']) < .05
    return dict(visible_count=len(seen), visible_per_second=item['changes_s'])


def control(item):
    assert len(item['visible_ms']) == 20
    timing = stats(item['visible_ms'])
    assert timing == item['timing']
    result = dict(timing_ms=timing, **drag(item['drag']))
    if 'dispatch' in item:
        assert len(item['dispatch_ms']) == 20
        measured = stats(item['dispatch_ms'])
        # The unrounded clocks were summarized before saving rounded samples.
        assert all(abs(v - measured[k]) <= .0011 for k, v in item['dispatch'].items())
        result['dispatch_ms'] = item['dispatch']
    if 'toolkit_frames' in item['drag']:
        result['toolkit_frames'] = len(item['drag']['toolkit_frames'])
        result['refresh_millihz'] = item['refresh_millihz']
    if 'policy' in item:
        result['webkit_policy'] = item['policy']
    return result


def application(item):
    assert len(item['idle_frames_ms']) == 60
    result = dict(idle_frame_ms=stats(item['idle_frames_ms']))
    for page in ('estimates', 'trace'):
        timing = item[page]
        record = result[page] = {}
        for key in ('click', 'held'):
            samples = timing[key]['samples']
            assert [s['row'] for s in samples] == [1, 2, 3, 4]*5
            for event in samples:
                elapsed = event['dispatch_ms'] + event['down_to_selected_ms'] + event['selected_to_screen_ms']
                assert abs(elapsed - event['highlight_ms']) <= .0021
            summary = {k: stats(s[k] for s in samples) for k in samples[0] if k.endswith('_ms')}
            assert summary == timing[key]['summary']
            record[key] = dict(summary=summary, opens=timing[key]['opens'],
                               max_abs_clock_delta_ms=max(abs(s['clock_delta_ms']) for s in samples))
        motion = timing['drag']
        assert motion['pointermoves'] == len(motion['input_intervals_ms']) + 1
        assert motion['selection_updates'] == len(motion['selected_intervals_ms']) + 1
        record['drag'] = dict(pointermoves=motion['pointermoves'], selection_updates=motion['selection_updates'],
                              **drag(motion))
    return result


def largest_rectangles(samples):
    sizes = []
    for sample in samples:
        candidates = sample['rectangles']
        assert candidates
        assert all(0 <= x < x+w <= 1600 and 0 <= y < y+h <= 1000 for x, y, w, h in candidates)
        _, _, w, h = max(candidates, key=lambda area: area[2]*area[3])
        sizes.append(f'{w}x{h}')
    return Counter(sizes)


def repaint(items, suite):
    result = {}
    for item in items:
        key = item['name']
        if suite == 'edge':
            key = f"{item['page']}-{key}"
        assert key not in result
        record = result[key] = dict(cpu_percent=item['cpu'])
        if suite == 'edge':
            events = item['events']
            assert [e['row'] for e in events] == [1, 2, 3, 4]*4
            assert [e['held'] for e in events] == [False]*8 + [True]*8
            record.update(click_ms=stats(e['highlight_ms'] for e in events if not e['held']),
                          held_ms=stats(e['highlight_ms'] for e in events if e['held']),
                          ready_ms=stats(max(e['highlight_ms'], e['result_ms']) for e in events if not e['held']),
                          **drag(item['moving']))
        else:
            samples = item['samples']
            assert len(samples) == 12
            timing = stats(s['visible_ms'] for s in samples)
            assert timing == item['timing']
            record.update(timing_ms=timing, largest_updates=largest_rectangles(samples),
                          **drag(item['drag']))
    return result


def press_record(trial, repetitions):
    events = trial['events']
    assert [e['row'] for e in events] == [1, 2, 3, 4]*repetitions
    assert all(e['oldTitle'] for e in events)
    out = dict(name=trial['name'], cpu_percent=trial['cpu'])
    for phase in ('hover', 'press', 'release'):
        key = phase + '_area'
        sizes = [max((rect[2]*rect[3] for rect in e[phase]), default=0) for e in events]
        assert stats(sizes) == trial[key]
        out[key] = trial[key]
    for key in ('press_ms', 'release_ms'):
        actual = stats(e[key] for e in events)
        assert actual == trial[key]
        out[key] = actual
    return out


def capture_record(trial):
    out = press_record(trial, 1)
    assert [e['row'] for e in trial['fast']] == [1, 2, 3, 4]*2
    out['click_ms'] = stats(e['highlight_ms'] for e in trial['fast'])
    out['ready_ms'] = stats(max(e['highlight_ms'], e['result_ms']) for e in trial['fast'])
    idle = trial['unchanged']
    assert len(idle) == 5 and all(item['up'] for item in idle)
    out['repeat_clicks'] = dict(raf1_ms=stats(e['raf1'] for e in idle),
                                paints=sum(bool(e['release']) for e in idle),
                                outside_list_mutations=sum(e['changes'] for e in idle))
    return out


def transfer_record(trial):
    dest = trial['name']
    expected = [['gotpointercapture', 'list', True], ['lostpointercapture', 'list', False]]
    if dest == 'none':
        expected = [['transferred', True]] + expected
    elif dest != 'list':
        expected = [['gotpointercapture', dest, False], ['transferred', True],
                    ['lostpointercapture', dest, True]] + expected
    assert trial['capture'] == expected, 'capture hand-off changed'
    return dict(name=dest, cpu_percent=trial['cpu'], opens=trial['opens'],
                capture=trial['capture'], **drag(trial['drag']))


def stage_record(trial):
    events = trial['samples']
    assert [e['row'] for e in events] == [1, 2, 3, 4]*2
    for key in ('highlight_ms', 'result_ms'):
        assert stats(e[key] for e in events) == trial[key]
    return dict(page=trial['page'], scheduled_ms=trial['scheduled_ms'],
                observed_ms=stats(e['event_delay'][0] for e in events),
                cpu_percent=trial['cpu'], highlight_ms=trial['highlight_ms'],
                ready_ms=stats(max(e['highlight_ms'], e['result_ms']) for e in events))


def pointer_trials(read, check_input):
    report, drivers = {}, {}
    sequence = ('list', 'origin', 'row', 'none', 'origin', 'list')
    for name in ('focus', 'capture', 'transfer', 'staging'):
        data = read(f'focus/ui-{name}.json')
        check_input(data)
        assert data['peak'] < 2400 * 2**20
        for key in ('driver', 'benchmark', 'probe'):
            assert drivers.setdefault(key, data[key]) == data[key]
        trials = data['trials']
        if name == 'focus':
            assert len(trials) == len({r['name'] for r in trials}) == 19
            rows = [press_record(trial, 2) for trial in trials]
        elif name == 'staging':
            assert [(t['page'], t['scheduled_ms']) for t in trials] == [
                (page, delay) for page in ('estimates', 'trace') for delay in (0, 4, 8, 12, 16, 24, 36, 55, 0)]
            rows = [stage_record(t) for t in trials]
        else:
            assert tuple(t['name'] for t in trials) == sequence
            verify = capture_record if name == 'capture' else transfer_record
            rows = [verify(t) for t in trials]
        report[name] = dict(cpu_percent=data['cpu_during'], trials=rows)
    return report


def verify(folder, *, pointer=False):
    hashes = {}
    drivers = {}

    def read(name):
        raw = (folder/name).read_bytes()
        hashes[name] = sha256(raw).hexdigest()
        return json.loads(raw)

    prefix = 'final/' if (folder/'final').is_dir() else ''
    reference = read(prefix+'ui-after-raw-740.json')
    assert reference['app'] == 'after' and reference['status'] == 'measured'
    assert reference['count'] == 100 and reference['page_count'] == 20
    assert not reference['platform']['disable_compositing']
    assert reference['input']['retained'] == 8827 and reference['input']['axis'] == 'raw'
    assert reference['input']['parameters'] == 77 and reference['input']['files'] == 7

    def check_input(item):
        assert item['input'] == reference['input']
        for key in ('desktop_sha256', 'cli_sha256', 'summaries_sha256'):
            assert item['client'][key] == reference['client'][key]

    result = {'reports_sha256': hashes, 'desktop_sha256': reference['client']['desktop_sha256']}
    for mode in ('x11', 'gtk', '2d', 'auto', 'app'):
        data = read(f'pipeline/ui-input-{mode}.json')
        assert set(data['windows']) == {mode}
        assert data['screen'] == [1600, 1000] and data['window'] == [1440, 900]
        assert data['memory_peak_bytes'] < 2400 * 2**20
        for field in ('benchmark_sha256', 'driver', 'controls'):
            assert drivers.setdefault(field, data[field]) == data[field]
        item = data['windows'][mode]
        if mode == 'app':
            check_input(item)
            result[mode] = application(item)
        else:
            result[mode] = control(item)
        result[mode]['cpu_percent'] = data['cpu_during_pct']

    for suite, tag, count in [('effects', 'trace', 10), ('layers', 'parts', 12), ('edge', 'line', 6)]:
        data = read(f'damage/ui-{tag}.json')
        check_input(data)
        assert data['peak'] < 2400 * 2**20 and len(data['trials']) == count
        for field in ('benchmark', 'probe'):
            assert drivers.setdefault(field, data[field]) == data[field]
        result[suite] = repaint(data['trials'], suite)
    if pointer:
        result['pointer'] = pointer_trials(read, check_input)
    return result


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('folder', type=Path)
    parser.add_argument('--pointer', action='store_true', help='also validate four pointer capture trials')
    args = parser.parse_args()
    print(json.dumps(verify(args.folder, pointer=args.pointer), indent=2, allow_nan=False))
