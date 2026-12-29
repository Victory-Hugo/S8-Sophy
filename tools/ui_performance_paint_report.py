#!/usr/bin/env python3
"""Validate and summarise the non-scoring paint probes against a real native run."""
from argparse import ArgumentParser
import json
from pathlib import Path
from statistics import median

from ui_performance_compare import sha
from ui_performance_home import variants
from ui_performance_paint import cases
from ui_performance_report import stats, summarise


def events_summary(events):
    def midpoint(value):
        return round(median(value(e) for e in events), 3)

    def timer(name):
        return midpoint(lambda event: event['ticks'][name])

    def thread(role, name):
        return midpoint(lambda event: event['main_threads'][role][name])

    for event in events:
        times = event['ticks']
        assert -2 <= times['down'] <= times['selected'] <= times['summary']
        assert times['frame'] >= times['down'] and times['up'] >= times['down']
        assert event['clock_bracket_ms'] >= 0 and abs(event['wall_drift_ms']) < 2
        assert event['result_ms'] > 0 and event['poll_p95_ms'] > 0
        assert event['rects'] and event['rects'][0][0] == 0
        for offset, x, y, w, h in event['rects']:
            assert 0 <= offset < 3000 and 0 < w <= 1600 and 0 < h <= 1000
            assert x < 1600 and y < 1000
        for role in ('desktop', 'webview'):
            assert min(event['main_threads'][role].values()) >= 0

    return dict(
        input_ms=timer('down'), selected_ms=timer('selected'), raf_ms=timer('frame'),
        title_or_page_ms=timer('summary'),
        selection_work_ms=midpoint(lambda e: e['ticks']['selected'] - e['ticks']['down']),
        after_title_or_page_ms=midpoint(lambda e: e['result_ms'] - e['ticks']['summary']),
        ready_ms=stats(e['result_ms'] for e in events),
        first_area_px=midpoint(lambda e: e['rects'][0][3] * e['rects'][0][4]),
        max_area_px=midpoint(lambda e: max(w*h for _, _, _, w, h in e['rects'])),
        x_damage_span_ms=midpoint(lambda e: max(rect[0] for rect in e['rects'])),
        desktop_ms=thread('desktop', 'runtime_ms'), webview_ms=thread('webview', 'runtime_ms'),
        desktop_wait_ms=thread('desktop', 'runnable_wait_ms'), webview_wait_ms=thread('webview', 'runnable_wait_ms'),
        max_anchor_ms=max(e['clock_bracket_ms'] for e in events),
        max_drift_ms=max(abs(e['wall_drift_ms']) for e in events))


def analyse(path, phase, baseline, home=False):
    data = json.loads(path.read_bytes())
    assert data['phase'] == phase
    assert data['input'] == baseline['input']
    for key in ('cli_sha256', 'desktop_sha256', 'summaries_sha256'):
        assert data['client'][key] == baseline['client'][key]
    assert data['benchmark'] == baseline['drivers_sha256']['ui_performance.py']
    assert 0 < data['peak'] < 2400 * 1024**2
    assert len(data['clock_checks']) == 2
    for sweep in data['clock_checks']:
        assert len(sweep) == 4
        assert all(low <= 2 and high >= -2 and low <= high for low, high in sweep)
    profiles = {}
    expected = {'trace': [1, 2, 3, 4]*3, 'tabs': ['estimates', 'trace']*6, 'tools': ['dashboard', 'tool']*6}
    geometry = {}
    options = variants() if home else cases(phase)
    for item, (name, css) in zip(data['trials'], options, strict=True):
        assert (item['name'], item['css']) == (name, css)
        events = item['events']
        assert [event['action'] for event in events] == expected[phase]
        assert item['opens'] == 0 and 0 <= item['busy_pct'] <= 100
        for event in events:
            figure = event['geometry']
            if phase == 'trace':
                assert event['highlight_ms'] > 0 and figure['strokes'] > 0 and figure['chars'] > 0
            extent = (figure['strokes'], figure['chars'])
            assert extent == geometry.setdefault(event['action'], extent), 'changed data geometry'
        profile = events_summary(events)
        if phase == 'trace':
            profile['highlight_ms'] = stats(event['highlight_ms'] for event in events)
        else:
            profile['by_page_ms'] = {
                action: stats(e['result_ms'] for e in events if e['action'] == action)
                for action in expected[phase][:2]}
        profiles[name] = dict(profile, busy_pct=item['busy_pct'])
    return dict(sha256=sha(path), experiment=data['experiment'], driver=data['driver'],
                peak_mib=round(data['peak'] / 2**20, 1), cpu=data['cpu_during'], profiles=profiles)


def results(directory, reference):
    assert 'raw-8827-after' in summarise([reference])
    run = json.loads(reference.read_bytes())
    out = {phase: analyse(directory / (phase + '.json'), phase, run) for phase in ('trace', 'tabs', 'tools')}
    assert len({item['experiment'] for item in out.values()}) == 1
    assert len({item['driver'] for item in out.values()}) == 1
    home = directory / 'home.json'
    assert json.loads(home.read_bytes())['probe_script'] == out['tools']['experiment']
    out['home'] = analyse(home, 'tools', run, home=True)
    assert out['home']['driver'] == out['tools']['driver']
    return dict(reference=sha(reference), phases=out)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('directory', type=Path)
    parser.add_argument('reference', type=Path)
    args = parser.parse_args()
    print(json.dumps(results(args.directory, args.reference), indent=2))
