#!/usr/bin/env python3
"""Native numerical regressions on public fixtures and deterministic generated traces."""
import argparse
import json
from pathlib import Path
import subprocess as sp
import tempfile
import time
import traceback

from desktop_controls import export, select
from desktop_driver import Native
from desktop_real import add, binaries, build_ids, compare, configure, launch, ready
from pdf_check import fingerprint
from pty_matrix import Terminal, sha, write


FIX = Path('tests/fixtures/inputs')
GROUPS = ('ordered', 'shuffled', 'burn', 'typed', 'gaps', 'different', 'absent', 'offset', 'publish')


def inputs(group, root):
    if group == 'publish':
        copy = root / 'mutable.log'
        copy.write_bytes((FIX / 'stats10.log').read_bytes())
        return [copy]
    if group in ('ordered', 'shuffled'):
        return [FIX / ('stats4.log' if group == 'ordered' else 'stats4-shuffled.log')]
    if group == 'burn':
        return [FIX / 'burn10005.log']
    if group == 'typed':
        return [Path('docs/examples/missing.tsv')]
    if group == 'different':
        return [FIX / 'stats10.log', FIX / 'stats20.log']
    if group == 'offset':
        paths = [root / 'short-span.log', root / 'long-span.log']
        for p, first, step, draws in [
                (paths[0], 100, 3, (1., 4., 2., 9., 5., 3., 8., 6.)),
                (paths[1], 99, 5, (1.5, 5., 2.1, 7., 2., 8., 9., 4.))]:
            with p.open('x') as file:
                print('state\tx', file=file)
                for i, y in enumerate(draws):
                    print(2**53 + first + step*i, y, sep='\t', file=file)
        return paths
    if group == 'absent':
        paths = [root / 'first.log', root / 'second.log']
        paths[0].write_text('state\tx\ty\n0\t1\t1\n3\t2\t1\n6\t3\t1\n9\t4\t1\n')
        paths[1].write_text('state\ty\n0\t1\n2\t1\n4\t1\n6\t1\n8\t1\n')
        return paths
    assert group == 'gaps'
    origin = 2**53 + 17
    path = root / 'large.log'
    with path.open('x') as f:
        print('state\tx', file=f)
        for i in range(5000):
            # Both extrema fall in one plot pixel at most widths. Each row is still used in statistics.
            value = {1: 500., 2: -450., 2111: 'NA', 4477: 'NaN'}.get(i, ((i * 19) % 31) / 10)
            delta = i + (90 if i >= 3100 else 0) if i < 4200 else i - 4100
            print(origin + delta, value, sep='\t', file=f)
    return [path]


def choose_column(app, name):
    selector = '#parameterList [data-column="' + name + '"]'
    app.wait(f"document.querySelector({json.dumps(selector)})")
    if app.eval(f"document.querySelector({json.dumps(selector)}).getAttribute('aria-pressed')") != 'true':
        app.click(selector)
    app.wait(f"document.querySelector({json.dumps(selector)}).getAttribute('aria-pressed')==='true'")


def vector_export(app, args, case, count):
    ready(app, count)
    gui = case / 'gui-extra'
    gui.mkdir()
    extra = {'SVG': 'trace.svg', 'PDF': 'trace.pdf', 'Panel data': 'points.tsv'}
    targets = {key: gui / name for key, name in extra.items()}
    targets['Primary output'] = gui / 'trace.json'
    export(app, targets)
    expected = (case / 'gui.json').read_bytes()
    assert (gui / 'trace.json').read_bytes() == expected
    task = json.loads((case / 'task.json').read_bytes())
    evidence = {}
    for channel in ['core', 'cli', 'tui']:
        folder = case / (channel + '-extra')
        folder.mkdir()
        for key, name in zip(('svg', 'pdf', 'panel-data'), extra.values()):
            task['options'][key] = str(folder / name)
        config = folder / 'task.json'
        if channel == 'tui':
            primary = folder / 'trace.json'
            task['output'] = str(primary)
            write(config, task)
            terminal = {}
            with Terminal([args.cli, 'tui', '--config', config], folder, terminal) as tui:
                tui.until('Sophy', timeout=30)
                assert tui.until('Ready ·', 'Error ·', timeout=30) == 'Ready ·'
                assert tui.until('Exported ·', 'Error ·', keys=b'x', timeout=40) == 'Exported ·'
            assert terminal['terminal_restored'] and primary.read_bytes() == expected
        else:
            write(config, task)
            argv = [args.core, config] if channel == 'core' else [args.cli, 'trace', '--config', config]
            result = sp.run(argv, timeout=40, capture_output=True)
            assert result.returncode == 0 and result.stdout == expected, 'vector export changed statistics'
        for name in extra.values():
            assert (folder / name).read_bytes() == (gui / name).read_bytes()
            evidence[name] = sha(gui / name)
    assert b'<svg' in (gui / 'trace.svg').read_bytes()
    assert (gui / 'trace.pdf').read_bytes().startswith(b'%PDF')
    image = fingerprint(gui / 'trace.pdf')
    points = (gui / 'points.tsv').read_text().splitlines()
    rows = json.loads(expected)
    assert len(points) == sum(r['raw'] for r in rows)+1
    assert sum(p.split('\t')[12] == 'true' for p in points[1:]) == sum(r['removed'] for r in rows)
    ready(app, count)
    return dict(files=evidence, exact_panel_rows=len(points)-1, matching_hosts=['gui','core','cli','tui'],
                full_snapshot_unchanged=True, pdf_render=image)

def publications(app, args, root, source, width):
    """A pinned workspace may issue regular trace reports only while its inputs still match."""
    original = source.read_bytes()
    assert source == root / 'mutable.log' and source.is_file() and not source.is_symlink()
    results = []
    count = 10

    def write_format(fmt, phase, mutate=False):
        nonlocal count
        folder = root / (fmt + '-' + phase)
        folder.mkdir()
        archive = folder / source.name
        archive.write_bytes(source.read_bytes())
        target = folder / ('gui.' + fmt)
        ready(app, 1)
        app.wait("document.querySelector('#rows tr [data-field=retained]')?.dataset.value===" +
                 json.dumps(str(count)))
        app.button('Export')
        app.wait("document.querySelector('[role=dialog]')?.textContent.includes('require unchanged inputs')")
        select(app, 'select[aria-label="Primary format"]', fmt)
        app.type('input[aria-label="Primary output"]', target.resolve())
        if mutate:
            with source.open('a') as stream:
                print(count * 1000, count + .5, sep='\t', file=stream)
            count += 1
        app.button('Write files')
        item = dict(format=fmt, phase=phase, before_sha256=sha(archive), after_sha256=sha(source))
        if mutate:
            rejection = 'inputs changed since preview, refresh before exporting'
            app.wait("document.querySelector('[role=dialog]')?.textContent.includes(" + json.dumps(rejection) + ")")
            assert app.eval("[...document.querySelectorAll('[role=dialog] button')].some("
                            "b=>b.textContent==='Write files' && b.disabled)")
            app.button('Cancel')
            ready(app, 1)
            assert not target.exists() and not target.is_symlink()
            assert item['before_sha256'] != item['after_sha256']
            item.update(rejection=rejection, no_file_written=True, write_disabled=True)
        else:
            app.wait("document.querySelector('[role=dialog]')?.textContent.includes('Export complete')")
            app.button('Done')
            ready(app, 1)
            command = ['trace', '--threads', '1', '--compat', 'beastx', '--burnin-samples', '0',
                       '--column', 'x', '--panel', 'trace', '--preview-width', str(width), '--format', fmt,
                       str(archive)]
            run = sp.run([args.cli, *command], timeout=40, capture_output=True)
            assert run.returncode == 0 and run.stdout
            reference = folder / ('cli.' + fmt)
            reference.write_bytes(run.stdout)
            assert target.read_bytes() == run.stdout and item['before_sha256'] == item['after_sha256']
            lines = run.stdout.decode().splitlines()
            if fmt == 'tsv':
                row = dict(zip(lines[0].split('\t'), lines[1].split('\t'), strict=True))
                assert len(lines) == 2 and row['column'] == 'x' and row['count'] == str(count)
            else:
                assert lines[0].endswith('= ' + str((count - 1) * 1000)) and lines[2].startswith('x\t')
            item.update(gui_sha256=sha(target), cli_sha256=sha(reference), ordinary_cli_argv=command,
                        identical_bytes=True, count=count)
        results.append(item)
        print('verified', 'publish', fmt, phase, flush=True)

    try:
        for fmt in ('tsv', 'native'):
            write_format(fmt, 'fixed')
        for fmt in ('tsv', 'native'):
            write_format(fmt, 'changed', True)
            write_format(fmt, 'refreshed')
    finally:
        # Only this generated copy changes. Every input revision is archived under its own phase.
        source.write_bytes(original)
    return results


def verify(group, label, rows):
    row = rows[0]
    view = row['workspace']
    summary = view['summary']
    if len(rows) == 1:
        assert summary['rhat'] is None and summary['rhat_reason'] == 'at least two chains required'
    if group in ('ordered', 'shuffled'):
        expected = (2, [1,100]) if label == 'beastx' else (3, [1,3])
        assert (row['median'], row['hpd95']) == expected and summary['hpd95'] == expected[1]
        sequence = [1, 2, 3, 100] if group == 'ordered' else [3, 100, 1, 2]
        assert view['segments'] == [[[str(i*1000), v] for i,v in enumerate(sequence)]]
    elif group == 'burn':
        removed = {'samples':1001, 'states':1001, 'percent':1000, 'zero':10005}[label]
        assert row['raw'] == 10005 and row['retained'] == 10005 - removed and row['removed'] == removed
        assert view['burnin_segments'][-1][-1][0] == str((removed-1)*1000)
        if label == 'zero':
            assert not view['segments'] and view['first_retained_state'] is None
            assert summary['mean'] is None and summary['hpd95'] is None
            assert view['ess_reason'] == 'no retained draws'
        else:
            assert view['first_retained_state'] == str(removed*1000)
            assert view['segments'][0][0][0] == str(removed*1000)
    elif group == 'typed':
        assert row['ess'] is None
        if label == 'theta':
            assert row['missing'] == 4 and row['count'] == 4 and row['mean'] == .625
            assert list(row['missing_reasons'].values()) == [1,1,1,1]
            assert view['gaps'] == 1 and len(view['segments']) == 2
        elif label == 'flat':
            assert row['constant'] and row['mean'] == 4 and not view['density']
            assert view['ess_reason'] == 'constant draws'
        elif label == 'empty':
            assert row['count'] == 0 and summary['count'] == 0 and not view['segments']
            assert view['density_reason'] == 'no finite observations'
        else:
            assert view['labels'] == ['alpha', 'beta'] and view['density_reason'] == 'categorical parameter'
            assert row['mode_frequency'] == 4
    elif group == 'gaps':
        origin = 2**53 + 17
        assert view['state_min'] == str(origin) and view['state_max'] == str(origin+4289)
        assert view['restarts'] == 1 and view['gaps'] == 3 and len(view['segments']) == 5
        assert view['first_retained_state'] == str(origin)
        assert view['last_retained_state'] == str(origin+899)
        assert row['count'] == 4998 and summary['ess'] is None and row['mcse'] is None
        assert view['segments'][0][:3] == [[str(origin),0],[str(origin+1),500],[str(origin+2),-450]]
        assert sum(map(len,view['segments'])) <= 4*view['width']
    elif group == 'different':
        if label == 'chain2':
            assert row['count'] == 20
        else:
            assert [r['retained'] for r in rows] == [10,20]
            assert summary['count'] == 30 and summary['rhat'] is None
            assert 'unequal' in summary['rhat_reason']
            assert view['last_retained_state'] == '9000' and view['state_max'] == '19000'
            assert rows[1]['workspace']['last_retained_state'] == '19000'
    elif group == 'offset':
        first, last = [str(2**53+i) for i in (103,104)], [str(2**53+i) for i in (121,134)]
        assert [r['workspace']['first_retained_state'] for r in rows] == first
        assert [r['workspace']['last_retained_state'] for r in rows] == last
        assert all(r['removed']==1 and r['count']==7 for r in rows)
        assert row['diagnostics']['state_ranges'] == [[a,b] for a,b in zip(first,last)]
        assert row['diagnostics']['used'] == [7,7] and row['diagnostics']['discarded'] == [0,0]
        assert summary['rhat'] is not None and summary['rhat_reason'] is None
    elif group == 'absent':
        assert rows[1]['parameter_absent'] and rows[1]['count'] == 0
        assert rows[1]['workspace']['ess_reason'] == 'parameter absent from chain'
        assert summary['count'] == 4 and summary['mean'] == 2.5 and summary['ess'] is None


def scenarios(group, app, args, root, files, record):
    t = time.monotonic()
    add(app, files)
    record['import_s'] = time.monotonic()-t
    reported = record['cases']

    def check(label, selected, *, column='x', profile='sophy', unit='percent', amount=0, vectors=False):
        print('running', group, label, flush=True)
        start = time.monotonic()
        case = root / label
        choose_column(app,column)
        if profile != 'sophy' or unit != 'percent' or amount not in (0, 5, 10, 20, 25, 50):
            configure(app, profile, unit, amount)
        else:
            select(app, '#burn', str(amount))
        rows, outcome = compare(app, args, case, selected, column, profile, (unit, amount), public=True)
        verify(group, label, rows)
        outcome.update(case=label, column=column, retained=[r['retained'] for r in rows],
                       slots=app.eval("Array.from(document.querySelectorAll('#rows tr'),e=>Number(e.dataset.chain))"))
        outcome['chain_colors'] = app.eval(
            "Array.from(document.querySelectorAll('#rows tr .sp-dot'), e=>getComputedStyle(e).backgroundColor)")
        if vectors:
            outcome['vector_export'] = vector_export(app, args, case, len(selected))
        outcome['seconds'] = time.monotonic() - start
        reported.append(outcome)
        print('verified', group, label, flush=True)
        return outcome

    if group == 'publish':
        base = check('snapshot', files, profile='beastx', unit='samples')
        record['publications'] = publications(app, args, root, files[0], base['width'])
    elif group in ('ordered', 'shuffled'):
        for profile in ('beastx', 'beast2'):
            check(profile, files, profile=profile, unit='samples', vectors=(group=='ordered' and profile=='beastx'))
    elif group == 'burn':
        check('percent', files, amount=10)
        check('samples', files, unit='samples', amount=1001)
        check('states', files, unit='states', amount=1000001, vectors=True)
        check('zero', files, amount=100)
    elif group == 'typed':
        for column in ('theta', 'flat', 'empty', 'group'):
            check(column, files, column=column)
    elif group == 'different':
        initial = check('all', files)
        select(app, '#chain', 'c2')
        second = check('chain2', files[1:])
        select(app, '#chain', 'all')
        restored = check('restored', files)
        assert initial['gui_sha256'] == restored['gui_sha256']
        assert initial['slots'] == restored['slots'] == [1,2] and second['slots'] == [2]
        assert len(set(initial['chain_colors'])) == 2
        assert initial['chain_colors'] == restored['chain_colors']
        assert second['chain_colors'] == initial['chain_colors'][1:]
    elif group == 'absent':
        check('unmatched', files)
    elif group == 'offset':
        check('exact-threshold', files, unit='states', amount=str(2**53+103))
    else:
        wide = check('restart', files, vectors=True)
        app.do('/window/rect', {'width': 1180, 'height': 900})
        app.wait('innerWidth===1180')
        narrow = check('restart-compact', files)
        assert wide['width'] > narrow['width']
        def numerical(label):
            exported, = json.loads((root / label / 'gui.json').read_bytes())
            for key in ('width', 'segments', 'burnin_segments'):
                del exported['workspace'][key]
            return exported
        assert numerical('restart') == numerical('restart-compact')
        record['resolution_independent'] = True


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    binaries(parser)
    parser.add_argument('--groups', nargs='+', choices=GROUPS, default=GROUPS)
    args = parser.parse_args()
    assert not args.out.is_absolute(), 'use a relative output directory for replay'
    args.out.mkdir(parents=True, exist_ok=False)
    ids = build_ids(args)
    report = dict(status='FAIL', groups=[], driver_sha256=sha(Path(__file__)),
                  helpers_sha256=sha(Path(__file__).with_name('desktop_real.py')), **ids)
    try:
        for group in args.groups:
            root = args.out / group
            root.mkdir()
            files = inputs(group, root)
            record = dict(group=group, inputs=[{'path': str(p), 'bytes':p.stat().st_size, 'sha256':sha(p)}
                                               for p in files], status='FAIL', cases=[])
            report['groups'].append(record)
            try:
                with tempfile.TemporaryDirectory(dir='scratch') as tmp, Native(args.desktop, Path(tmp)) as app:
                    launch(app)
                    scenarios(group, app, args, root, files, record)
                assert build_ids(args) == ids, 'executable changed during verification'
                assert all(sha(Path(item['path'])) == item['sha256'] for item in record['inputs'])
                record['status'] = 'PASS'
            except Exception as error:
                frames = traceback.extract_tb(error.__traceback__)
                record['error'] = {'type':type(error).__name__,
                                   'condition': next((frame.line for frame in reversed(frames) if Path(frame.filename).name
                                                     in ('desktop_trace_cases.py', 'desktop_real.py')), ''),
                                   'frames': [[frame.name, frame.lineno] for frame in frames]}
                print('FAIL', group, record['error'], flush=True)
            finally:
                write(root / 'result.json', record)
        report['verified_publications'] = sum(len(g.get('publications', [])) for g in report['groups'])
        report['verified_cases'] = sum(len(g['cases']) for g in report['groups'])
        if all(g['status'] == 'PASS' for g in report['groups']):
            report['status'] = 'PASS'
    finally:
        write(args.out / 'summary.json', report)
    print(report['status'], report['verified_cases'], 'native cases verified', flush=True)
    return int(report['status'] != 'PASS')


if __name__ == '__main__':
    raise SystemExit(main())
