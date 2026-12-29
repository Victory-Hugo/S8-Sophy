#!/usr/bin/env python3
"""Recompute the GUI timing table and verify matching anonymous workloads."""
from argparse import ArgumentParser
import hashlib
import json
import math
from pathlib import Path
from statistics import median


def stats(values):
    ordered = sorted(values)
    return dict(n=len(ordered), median=round(median(ordered), 3),
                p95=round(ordered[math.ceil(len(ordered)*.95)-1], 3), maximum=ordered[-1])


def summarise(paths):
    expected, rows = {}, {}
    for path in paths:
        raw = path.read_bytes()
        run = json.loads(raw)
        info, client, app = run['input'], run['client'], run['app']
        assert run['count'] == 100 and run['page_count'] == 20
        assert (run['x11'], run['window']) == ([1600, 1000], [1440, 900])
        assert not run['platform']['disable_compositing']
        assert run['memory_peak_bytes'] < run['memory_max_bytes'] <= 2400*1024*1024
        axis, retained = info['axis'], info['retained']
        large = axis in ('single', 'segments')
        if large:
            assert info['parameters'] == 131 and info['unique_sources'] == 1
            assert info['files'] == len(info['rows_per_file']) == (7 if axis == 'segments' else 1)
            assert sum(info['rows_per_file']) == retained == 47573 and info['removed_per_file'] == 0
        else:
            assert (info['parameters'], info['files'], info['rows_per_file']) == (77, 7, 2001)
            assert retained == 7*(2001-info['removed_per_file'])
        platform = run['platform']
        host = [platform[k] for k in ('kernel', 'architecture', 'cpus')]
        assert expected.setdefault('host', host) == host, 'different test platform'
        key = (axis, retained, app)
        assert key not in rows
        for item, value in (
            (('inputs', large), info['source_sha256']),
            (('parameters', large), info.get('excluding_states_sha256')),
            (('measured', axis), info['measured_sha256']),
            (('app', app), client['tracer_sha256'] if app == 'tracer' else client['desktop_sha256']),
        ):
            assert expected.setdefault(item, value) == value, 'mismatch ' + str(item)
        if app != 'tracer':
            assert expected.setdefault(('CLI', app), client['cli_sha256']) == client['cli_sha256']
            item = ('CLI and GUI values', axis, retained)
            assert expected.setdefault(item, client['summaries_sha256']) == client['summaries_sha256']
        record = dict(sha256=hashlib.sha256(raw).hexdigest(), peak_mib=round(run['memory_peak_bytes']/2**20, 1))
        record['load_1min'] = [round(platform[k][0], 2) for k in ('initial_load', 'final_load')]
        if 'cpu_before_pct' in platform:
            record['cpu_percent'] = [platform[k] for k in ('cpu_before_pct', 'cpu_during_pct', 'cpu_after_pct')]
        rows[key] = record
        if run['status'] == 'input_rejected':
            assert (app, axis) == ('tracer', 'raw') and client['rejections'] == ['spacing']*7
            record['rejected'] = 7
            continue
        assert run['status'] == 'measured'
        for name in ['trace', 'estimates', 'tools', 'tabs']:
            if name not in run:
                assert (app == 'before' and name in ('estimates', 'tabs')) or (app == 'tracer' and name == 'tools')
                continue
            phase = run[name]
            events = phase['events']
            page = name in ('tools', 'tabs')
            assert len(events) == (20 if page else 100)
            if not page:
                assert [e['row'] for e in events] == [1, 2, 3, 4]*25
            for field, saved in phase['timing_ms'].items():
                summary = stats(e[field] for e in events)
                assert saved == summary
                record.setdefault(name, {})[field] = [summary['median'], summary['p95']]
            record[name]['poll_p95_ms'] = phase['poll_interval_ms']['p95']
            assert sum(e['opens'] for e in events) == phase['click_to_frame_opens']
            assert sum(e['preceding_opens'] for e in events) == phase['between_clicks_opens']
            record[name]['opens'] = phase['click_to_frame_opens'] + phase['between_clicks_opens'] + phase.get('trailing_opens', 0)
            if not page:
                assert [m['clicks'] for m in phase['memory']] == list(range(0, 101, 10))
                record[name]['pss_mib'] = [round(m['pss_kib']/1024, 1) for m in (*phase['memory'], phase['after_idle'])]
        if app != 'before':
            drag = run['drag']
            assert len(drag['motion_ms']) == 120
            assert abs(drag['changes_per_second'] - len(drag['changes'])/drag['duration_s']) <= .05
            record.update(visible_changes_s=drag['changes_per_second'], drag_opens=drag['before_release_opens'],
                          drag_commands=drag['during_drag_commands'])
        if app != 'tracer':
            profile = run['profile']
            assert len(profile) == 4 and all(p['trusted'] for p in profile)
            record['ipc_counts'] = [len(p['calls']) for p in profile]
            record['ipc_reply_bytes'] = [sum(c['bytes'] for c in p['calls']) for p in profile]
            record['profile_opens'] = [p['snapshot_opens'] for p in profile]
    return {'-'.join(map(str, k)): rows[k] for k in sorted(rows)}


def endurance(path):
    run = json.loads(path.read_text())
    assert run['count'] == 400 and run['page_count'] == 0
    assert run['app'] == 'after' and run['status'] == 'measured'
    assert run['input']['axis'] == 'raw' and run['input']['retained'] == 8827
    assert not run['platform']['disable_compositing']
    report = dict(sha256=hashlib.sha256(path.read_bytes()).hexdigest(),
                  platform=run['platform'], desktop_sha256=run['client']['desktop_sha256'])
    for pane in ('estimates', 'trace'):
        phase = run[pane]
        assert [s['row'] for s in phase['events']] == [1, 2, 3, 4]*100
        readings = phase['memory']
        assert [m['clicks'] for m in readings] == list(range(0, 401, 10))
        windows = []
        for end in (10, 20, 30, 40):
            window = [r['pss_kib'] for r in readings[end-10:end+1]]
            windows.append(dict(clicks=end*10, end_mib=round(window[-1]/1024, 2),
                                minimum_mib=round(min(window)/1024, 2), maximum_mib=round(max(window)/1024, 2),
                                delta_mib=round((window[-1]-window[0])/1024, 2)))
        report[pane] = dict(start_mib=round(readings[0]['pss_kib']/1024, 2), windows=windows,
                            idle_mib=round(phase['after_idle']['pss_kib']/1024, 2),
                            opens=sum(s['opens']+s['preceding_opens'] for s in phase['events']) + phase['trailing_opens'])
    return report


def sweeps(paths):
    before, after = sorted((json.loads(p.read_text()) for p in paths), key=lambda v: v['app'], reverse=True)
    assert (before['app'], after['app']) == ('before', 'after')
    result = {}
    for first, second in zip(before['groups'], after['groups'], strict=True):
        for key in ('source_sha256', 'parameters', 'scalar_or_interval_fields', 'removed_per_file', 'summaries_sha256'):
            assert first[key] == second[key], 'different displayed results or inputs'
        burn = first['removed_per_file']
        assert burn not in result and first['parameters'] == 77 and first['scalar_or_interval_fields'] == 77*52
        assert second['extended_fields'] == 77*6
        result[burn] = dict(parameters=77, fields=77*52, matching_sha256=first['summaries_sha256'],
                            extended_fields=second['extended_fields'], extended_sha256=second['extended_sha256'])
    assert set(result) == {740, 0}
    return result


def bundle(folder):
    """Validate all profiles against each other without QA reruns or source logs."""
    apps = ('before', 'tracer', 'after')
    jobs = [f'ui-{app}-{axis}-{burn}' for app in apps for axis in ('raw', 'index') for burn in (740, 0)]
    jobs += [f'ui-{app}-single-0' for app in apps] + [f'ui-{app}-segments-0' for app in ('before', 'after')]
    paths = [folder / (name + '.json') for name in jobs]
    timings = summarise(paths)
    assert len(timings) == len(jobs)
    hashes = {path.name: hashlib.sha256(path.read_bytes()).hexdigest() for path in paths}

    def extra(name):
        path = folder / (name + '.json')
        payload = path.read_bytes()
        hashes[path.name] = hashlib.sha256(payload).hexdigest()
        return json.loads(payload)

    baselines = {}
    targets = {}
    for path in paths:
        timing = json.loads(path.read_bytes())
        app = timing['app']
        info = timing['input']
        if timing['status'] == 'measured':
            key = f"{info['axis']}-{info['retained']}-{app}"
            for pane in ('estimates', 'trace'):
                if pane not in timing:
                    continue
                # Observe the later matching region of each individual click
                # before aggregation. The graph can appear before the highlight.
                completed = stats(max(e['result_ms'], e['highlight_ms']) for e in timing[pane]['events'])
                timings[key][pane]['all_regions_ms'] = [completed['median'], completed['p95']]
        if app != 'tracer' and info['axis'] == 'raw' and info['retained'] == 8827:
            baselines[app] = timing
        if app != 'after':
            continue
        profile = {}
        for name in ('estimates', 'trace'):
            clicks = timing[name]['events']
            profile[name] = dict(
                highlighted_under_16_ms=sum(evt['highlight_ms'] < 16 for evt in clicks),
                max_highlight_ms=max(evt['highlight_ms'] for evt in clicks),
                result_p95_under_50_ms=stats(evt['result_ms'] for evt in clicks)['p95'] < 50,
                all_regions_p95_under_50_ms=timings[key][name]['all_regions_ms'][1] < 50)
        for page in ('tabs', 'tools'):
            profile[page + '_p95_under_100_ms'] = stats(
                evt['page_ms'] for evt in timing[page]['events'])['p95'] < 100
        drag = timing['drag']
        profile.update(visible_changes_s=drag['changes_per_second'],
                       opens_before_release=drag['before_release_opens'],
                       calls_before_release=drag['during_drag_commands'])
        targets[path.stem] = profile

    reference = baselines['after']
    numerics = extra('ui-values')
    assert numerics['source_sha256'] == reference['input']['source_sha256']
    assert numerics['columns'] == 77
    assert [g['removed_per_file'] for g in numerics['groups']] == [740, 0]
    for group in numerics['groups']:
        assert group['widths'] == [4, 512]
        assert group['validated_points'] >= group['nonempty_pixel_bins'] > 0
        assert group['old_numeric_fields'] > 0 and group['cross_width_numeric_fields'] > 0
    sweep_paths = []
    for app in ('before', 'after'):
        baseline = baselines[app]
        assert numerics[app + '_sha256'] == baseline['client']['cli_sha256']
        sweep = extra('ui-sweep-' + app)
        sweep_paths.append(folder / ('ui-sweep-' + app + '.json'))
        for key in ('desktop_sha256', 'cli_sha256'):
            assert sweep[key] == baseline['client'][key]
        assert all(g['source_sha256'] == numerics['source_sha256'] for g in sweep['groups'])
    endurance_path = folder / 'ui-after-raw-740-400-0.json'
    memory = extra(endurance_path.stem)
    pressed = extra('ui-pressed')
    for supplement in (memory, pressed):
        assert supplement['input'] == reference['input']
        for key in ('desktop_sha256', 'cli_sha256', 'summaries_sha256'):
            assert supplement['client'][key] == reference['client'][key]
    press = {}
    for name in ('estimates', 'trace'):
        phase = pressed['groups'][name]
        assert [evt['row'] for evt in phase['events']] == [1, 2, 3, 4]*5
        assert min(evt['actual_hold_ms'] for evt in phase['events']) >= 160
        press[name] = dict()
        for field in ('highlight_ms', 'result_ms', 'actual_hold_ms'):
            actual = stats(evt[field] for evt in phase['events'])
            assert actual == phase[field]
            press[name][field] = actual
    return dict(timings=timings, diagnostics=targets, press=press, endurance=endurance(endurance_path),
                cli=numerics['groups'], columns=sweeps(sweep_paths), reports_sha256=hashes)


if __name__ == '__main__':
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('reports', nargs='+', type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument('--endurance', action='store_true', help='one 400-click report')
    mode.add_argument('--sweeps', action='store_true', help='two full GUI column sweeps')
    mode.add_argument('--bundle', action='store_true', help='single directory of full reports')
    args = parser.parse_args()
    if args.bundle:
        assert len(args.reports) == 1
        result = bundle(args.reports[0])
    elif args.endurance:
        assert len(args.reports) == 1
        result = endurance(args.reports[0])
    elif args.sweeps:
        result = sweeps(args.reports)
    else:
        result = summarise(args.reports)
    print(json.dumps(result, indent=2))
