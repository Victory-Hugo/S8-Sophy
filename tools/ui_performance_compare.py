#!/usr/bin/env python3
"""Compare native UI builds against identical archived controls and workloads."""
from argparse import ArgumentParser
from collections import Counter
import hashlib
import json
from pathlib import Path

from ui_performance_report import bundle, stats, summarise


def selection(clicks):
    ready = stats(max(event['highlight_ms'], event['result_ms']) for event in clicks)
    return dict(count=len(clicks), ready_ms=ready,
                highlights_under_16_ms=sum(event['highlight_ms'] < 16 for event in clicks),
                ready_under_50_ms=sum(max(event['highlight_ms'], event['result_ms']) < 50 for event in clicks))


def overview(data):
    tests = data['diagnostics']
    actions = [(key, pane) for key in tests for pane in ('estimates', 'trace')]
    return dict(
        highlights_under_16_ms=sum(tests[key][pane]['highlighted_under_16_ms'] for key, pane in actions),
        clicks=len(actions) * 100,
        ready_p95_under_50_ms=sum(tests[key][pane]['all_regions_p95_under_50_ms'] for key, pane in actions),
        selection_groups=len(actions),
        tabs_p95_under_100_ms=sum(record['tabs_p95_under_100_ms'] for record in tests.values()),
        tools_p95_under_100_ms=sum(record['tools_p95_under_100_ms'] for record in tests.values()),
        page_groups=len(tests),
        visible_changes_s=[min(r['visible_changes_s'] for r in tests.values()),
                           max(r['visible_changes_s'] for r in tests.values())],
        raw_opens_during_drags=sum(r['opens_before_release'] for r in tests.values()),
        ipc_during_drags=sum(len(r['calls_before_release']) for r in tests.values()))


def compare(earlier, later):
    roots = earlier, later
    first, second = (bundle(path) for path in roots)
    keys = first['reports_sha256'].keys()
    assert keys == second['reports_sha256'].keys()
    controls = sorted(name for name in keys if name.startswith(('ui-before-', 'ui-tracer-', 'ui-sweep-before.')))
    assert len(controls) == 12
    for name in controls:
        assert first['reports_sha256'][name] == second['reports_sha256'][name], f'changed control {name}'
    assert first['columns'] == second['columns'], 'changed displayed statistics'
    assert first['cli'] == second['cli'], 'changed CLI statistics or extrema'
    assert first['diagnostics'].keys() == second['diagnostics'].keys()
    versions = []
    for root in roots:
        base = json.loads((root / 'ui-after-raw-740.json').read_bytes())['client']
        versions.append({key: base[key] for key in ('desktop_sha256', 'cli_sha256')})
    changed_drivers = Counter()
    comparison = {}
    for name in sorted(first['diagnostics']):
        a, b = (json.loads((root / (name + '.json')).read_bytes()) for root in roots)
        assert a['input'] == b['input']
        assert a['client']['summaries_sha256'] == b['client']['summaries_sha256']
        drivers = a['drivers_sha256']
        assert drivers.keys() == b['drivers_sha256'].keys()
        changed_drivers.update(key for key in drivers if drivers[key] != b['drivers_sha256'][key])
        assert drivers['ui_performance_x11.py'] == b['drivers_sha256']['ui_performance_x11.py']
        assert drivers['desktop_driver.py'] == b['drivers_sha256']['desktop_driver.py']
        comparison[name] = [
            dict(cpu_percent=run['platform']['cpu_during_pct'],
                 estimates=selection(run['estimates']['events']),
                 trace=selection(run['trace']['events']),
                 changes_s=run['drag']['changes_per_second'])
            for run in (a, b)]
    return dict(binaries=versions, identical_controls=len(controls), changed_driver_counts=changed_drivers,
                overview=[overview(first), overview(second)], measurements=comparison)


def pooled(folder, names):
    """Aggregate the actual clicks in the six primary conditions, never a mean of percentiles."""
    reports = [json.loads((folder / (name + '.json')).read_bytes()) for name in names]
    clicks = [event for report in reports for pane in ('estimates', 'trace') for event in report[pane]['events']]
    assert len(clicks) == 1200
    values = [event['highlight_ms'] for event in clicks]
    out = dict(selection(clicks), highlight_ms=stats(values),
               highlights_at_or_over_16_ms=sum(value >= 16 for value in values))
    for page in ('tabs', 'tools'):
        times = [e['page_ms'] for report in reports for e in report[page]['events']]
        assert len(times) == 120
        out[page] = dict(page_ms=stats(times), under_100_ms=sum(value < 100 for value in times))
    return out


def sha(path):
    digest = hashlib.sha256()
    with path.open('rb') as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def windows_release(later, report, binaries):
    """Check the separate native WebView2 workflow. No Windows timing claim."""
    source = json.loads((later / 'ui-after-raw-740.json').read_bytes())
    info = json.loads((report / 'inputs.json').read_bytes())
    summary = json.loads((report / 'summary.json').read_bytes())
    assert source['input'] == info and info['retained'] == 8827
    assert summary['platform'] == 'win32' and summary['arch'] == 'x64'
    assert summary['status'] == 'PASS' and summary['exit'] == 0
    checks = summary['checks']
    assert checks['retained'] == info['retained'] and checks['matches_cli'] is True
    assert checks['seven_chain_selection'] is True and checks['escape'] is True
    assert set(checks['menus']) == {'light', 'dark'}
    assert sha(binaries / 'sophy-desktop.exe') == summary['desktop_sha256']
    assert sha(binaries / 'sophy.exe') == summary['cli_sha256']
    screens = summary['screens']
    assert {'dashboard', 'chain-menu-light', 'chain-menu-dark', 'export-picker',
            'compare', 'marginal', 'joint', 'trace', 'estimates'} == screens.keys()
    commands = summary['commands']
    assert {'analyse', 'trace', 'combine', 'annotate', 'treetrace', 'demography', 'monitor'} == commands.keys()
    for name, digest in screens.items():
        assert sha(report / (name + '.png')) == digest, name
    for cmd, entry in commands.items():
        assert entry['config'] == f'docs/examples/{cmd}.json'
        assert sha(report / (cmd + '.json')) == entry['sha256'], cmd
    data = {k: summary[k] for k in ('platform', 'arch', 'release', 'engine', 'desktop_sha256', 'cli_sha256')}
    return dict(data, inputs_sha256=sha(report / 'inputs.json'), summary_sha256=sha(report / 'summary.json'),
                screenshots=len(screens), example_outputs=len(commands), retained=info['retained'])


def repeat_run(later, extra):
    """Report both numbers for a repeat using the very same program and probes."""
    original = later / 'ui-after-raw-740.json'
    assert sha(original) != sha(extra), 'repeat must be a separate measurement'
    a, b = (json.loads(path.read_bytes()) for path in (original, extra))
    for key in ('input', 'x11', 'window', 'drivers_sha256', 'status', 'memory_max_bytes'):
        assert a[key] == b[key], key
    for key in ('desktop_sha256', 'cli_sha256', 'summaries_sha256'):
        assert a['client'][key] == b['client'][key], key
    for key in ('kernel', 'architecture', 'cpus', 'disable_compositing'):
        assert a['platform'][key] == b['platform'][key], key
    rows = []
    for path, run in ((original, a), (extra, b)):
        result = summarise([path])['raw-8827-after']
        for phase in ('estimates', 'trace'):
            result[phase].update(selection(run[phase]['events']))
        rows.append(result)
    return rows


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('earlier', type=Path)
    parser.add_argument('later', type=Path)
    parser.add_argument('--windows', type=Path, help='native functional test directory')
    parser.add_argument('--release-bin', type=Path, help='directory containing all four tested executables')
    parser.add_argument('--repeat', type=Path, help='an additional unchanged 8,827-sample measurement')
    parser.add_argument('--pooled', action='store_true', help='include click-level totals for all six conditions')
    args = parser.parse_args()
    if bool(args.windows) != bool(args.release_bin):
        parser.error('--windows and --release-bin must be specified together')
    result = compare(args.earlier, args.later)
    if args.pooled:
        result['pooled'] = [pooled(folder, result['measurements']) for folder in (args.earlier, args.later)]
    if args.windows:
        result['windows'] = windows_release(args.later, args.windows, args.release_bin)
        native = result['binaries'][1]
        assert sha(args.release_bin / 'sophy') == native['cli_sha256']
        assert sha(args.release_bin / 'sophy-desktop') == native['desktop_sha256']
        result['loader_sha256'] = sha(args.release_bin / 'WebView2Loader.dll')
    if args.repeat:
        result['repeat'] = repeat_run(args.later, args.repeat)
    print(json.dumps(result, indent=2))
