#!/usr/bin/env python3
"""Native trace checks. Keep all real snapshots, screenshots and terminal transcripts ephemeral."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import subprocess as sp
import tempfile
import time

from desktop_controls import export, select
from desktop_controls import trace_tab, verify_rail
from desktop_driver import Native
import io_audit
from pty_matrix import Terminal, sha, write


def binaries(ap):
    ap.add_argument('--out', type=Path, required=True)
    ap.add_argument('--desktop', type=Path, default=Path('bin/sophy-desktop'))
    ap.add_argument('--cli', type=Path, default=Path('target/release/sophy'))
    ap.add_argument('--core', type=Path, default=Path('target/release/examples/replay'))


def build_ids(args):
    assert __debug__, 'assertions must be enabled'
    return {name + '_sha256': sha(getattr(args, name)) for name in ('desktop', 'cli', 'core')}


def snapshot_sources(root, group):
    key = {'mtdna': 'MT', 'chry': 'Y'}[group]
    selected = io_audit.reference_pairs(io_audit.SOURCE, group=key, logs_only=True)
    assert len(selected) >= 2
    paths, inputs = [], []
    for i, (path, _, ref) in enumerate(selected[:2]):
        dest = root / f'chain-{i+1}.log'
        meta = io_audit.snapshot(path, dest)
        io_audit.check_reference(ref, meta)
        with dest.open('rb') as f:
            f.seek(-1, 2)
            assert f.read(1) == b'\n', 'incomplete log line'
        inputs.append(dict(bytes=meta['bytes'], sha256=meta['sha256'], id=i+1))
        paths.append(dest)
    return inputs, paths


def launch(app):
    app.wait('document.body.innerText.includes("Ready")', 30)
    app.do('/window/rect', {'width': 1440, 'height': 900})
    app.wait("innerWidth===1440 && innerHeight===900")


def add(app, inputs):
    app.button('Enter paths')
    app.wait('document.querySelector("textarea")')
    paths = [str(p.resolve()) for p in inputs]
    app.type('textarea[aria-label="File paths"]', '\ue007'.join(paths))
    assert app.eval("document.querySelector('textarea').value") == '\n'.join(paths)
    app.button('Import')
    app.wait("document.querySelectorAll('.review-file').length===" + str(len(paths)), 30)
    app.wait("[...document.querySelectorAll('button')].some(b=>b.textContent==='Import files' && !b.disabled)", 30)
    app.button('Import files')
    app.wait("!document.querySelector('[role=dialog]')")
    trace_tab(app)
    ready(app, len(inputs))
    if app.eval("document.querySelector('#detail').getAttribute('aria-expanded')") != 'true':
        app.click('#detail')
    app.wait("document.querySelector('#analysis').dataset.detail==='open'")


def ready(app, n):
    expr = f"""!document.querySelector('[role=dialog]') &&
        document.querySelectorAll('#rows tr').length==={n} &&
        document.querySelectorAll('#traces .ice-trace-row svg').length==={n} &&
        document.querySelector('#mean') && !document.querySelector('button[aria-label=Export]').disabled"""
    app.wait(expr, 45)
    # Both fallible operations have independent debounce periods (210/230 ms).
    time.sleep(.55)
    app.wait(expr, 45)


def inspector(app, opened):
    if app.eval("!!document.querySelector('[data-testid=inspector]')") != opened:
        app.click('[aria-label="Toggle properties"]')
    app.wait("!!document.querySelector('[data-testid=inspector]')===" + json.dumps(opened))


def configure(app, profile, unit, amount):
    inspector(app, True)
    select(app, 'select[aria-label="Compatibility"]', profile)
    select(app, '[data-testid=inspector] select[aria-label="Burn-in unit"]', unit)
    app.wait("document.querySelector('[data-testid=burn-in]')")
    app.type('[data-testid=burn-in]', amount)
    app.wait("document.querySelector('[data-testid=burn-in]').value===" + json.dumps(str(amount)))
    inspector(app, False)


def replay(args, folder, inputs, column, profile, burn, width, gui, *, public=False, extras=()):
    """Use the same unrounded request in all four clients, with fresh destinations."""
    cfg = folder / 'task.json'
    kind, amount = burn
    cmd = ['trace', '--workspace', '--threads', '1', '--compat', profile,
           '--burnin-' + kind, str(amount), '--panel', 'trace', '--preview-width', str(width),
           '--column', column, *extras, '--save-config', str(cfg), *map(str, inputs)]
    actual = sp.run([args.cli, *cmd], capture_output=True, timeout=60)
    assert actual.returncode == 0, 'corresponding CLI trace failed'
    core = sp.run([args.core, cfg], capture_output=True, timeout=60)
    assert core.returncode == 0 and core.stdout == actual.stdout, 'core and CLI differ'
    request = json.loads(cfg.read_bytes())
    dest = folder / 'tui.json'
    request['output'] = str(dest)
    config = folder / 'tui-task.json'
    write(config, request)
    tty = {}
    with Terminal([args.cli, 'tui', '--config', config], folder, tty) as terminal:
        terminal.until('Sophy', timeout=30)
        assert terminal.until('Ready ·', 'Error ·', timeout=45) == 'Ready ·'
        assert terminal.until('Exported ·', 'Error ·', keys=b'x', timeout=45) == 'Exported ·'
    assert dest.read_bytes() == actual.stdout, 'terminal and CLI differ'
    assert gui.read_bytes() == actual.stdout, 'pinned desktop output and CLI differ'
    checks = dict(core_sha256=hashlib.sha256(core.stdout).hexdigest(),
                  cli_sha256=hashlib.sha256(actual.stdout).hexdigest(),
                  tui_sha256=sha(dest), gui_sha256=sha(gui), identical_bytes=True,
                  terminal_restored=tty['terminal_restored'], tui_exit=tty['tui_exit'],
                  terminal_events=[{'match': x['match'], 'keys': x['keys']} for x in tty['events']])
    if public:
        checks['cli_arguments'] = cmd
        checks['core_arguments'] = [str(cfg)]
        checks['tui_arguments'] = ['tui', '--config', str(config)]
        checks['config_sha256'] = sha(cfg)
        checks['tui_config_sha256'] = sha(config)
        (folder / 'cli.json').write_bytes(actual.stdout)
        (folder / 'core.json').write_bytes(core.stdout)
    return checks


def exact(value, expected):
    if expected is None:
        assert value == 'Unavailable', 'missing value has no explicit placeholder'
    elif isinstance(expected, list):
        assert list(map(float, value.split(' – '))) == expected, 'displayed interval mismatch'
    else:
        assert float(value) == expected, 'displayed numeric value mismatch'


def capture(app):
    """Read only rendered DOM nodes. No state injection or test-only bridge."""
    fields = app.js("""return [...document.querySelectorAll('#rows tr')].map(row=>({
        slot:Number(row.dataset.chain), fields:Object.fromEntries([...row.querySelectorAll('td[data-value]')]
        .map(td=>[td.dataset.field,td.dataset.value]))}))""")
    values = app.js("""return Object.fromEntries(['mean','hpd','essValue','rhatValue'].map(id=>{
      const n=document.getElementById(id); return [id, [n.dataset.value,n.parentNode.getAttribute('aria-label')]]}))""")
    if app.eval("document.querySelector('#detail').getAttribute('aria-expanded')") != 'true':
        app.click('#detail')
    app.wait("""(()=>{const b=document.querySelector('#more button.ice-text-button[aria-pressed=false]');
              if(!b || b.closest('[inert]'))return false;
              const r=b.getBoundingClientRect();
              return b.contains(document.elementFromPoint(r.x+r.width/2,r.y+r.height/2))})()""")
    app.click('#more button.ice-text-button[aria-pressed=false]')
    app.wait("document.querySelector('#rows [data-field=first_state]')")
    sampling = app.js("""return [...document.querySelectorAll('#rows tr')].map(row=>({
        fields:Object.fromEntries([...row.querySelectorAll('td[data-field]')]
         .map(td=>[td.dataset.field,td.dataset.value??td.textContent])),
        gaps:Number(row.cells[9].textContent), restarts:Number(row.cells[10].textContent),
        method:row.cells[11].textContent, warnings:row.cells[12].textContent}))""")
    app.click('#more button.ice-text-button')
    app.wait("document.querySelector('#rows [data-field=ess]')")
    app.click('[aria-label="Methods and diagnostics"]')
    app.wait("document.querySelector('.ice-methods')")
    methods = app.eval("document.querySelector('.ice-methods').textContent")
    app.click('[aria-label="Show posterior summary"]')
    app.wait("document.querySelector('#mean')")
    return fields, sampling, values, methods


def verify_numbers(data, rows):
    fields, sampling, summary_ui, methods = data
    assert len(fields) == len(rows) == len(sampling)
    count = 0
    for chain, bounds, row in zip(fields, sampling, rows):
        view = row['workspace']
        for key in ('retained', 'mean', 'median', 'sd', 'mcse', 'hpd95', 'ess'):
            exact(chain['fields'][key], row[key])
            count += 1
        for key in ('removed', 'thin', 'count', 'missing'):
            exact(bounds['fields'][key], row[key])
            count += 1
        for key, source in [('first_state', 'first_retained_state'), ('last_state', 'last_retained_state')]:
            assert bounds['fields'][key] == (view[source] or '—'), 'retained state mismatch'
            count += 1
        for key in ('restarts', 'gaps'):
            assert bounds[key] == view[key]
            count += 1
        assert bounds['method'] == view['ess_method']
        for warning in [view['ess_reason'], view['density_reason'], *row['warnings']]:
            if warning:
                assert warning in bounds['warnings'], 'missing per-chain warning'
                count += 1
    summary = rows[0]['workspace']['summary']
    for key, element in [('mean', 'mean'), ('hpd95', 'hpd'), ('ess', 'essValue'), ('rhat', 'rhatValue')]:
        exact(summary_ui[element][0], summary[key])
        count += 1
    for key in ('ess_method', 'rhat_method', 'ess_reason', 'rhat_reason'):
        if summary[key]:
            assert summary[key] in methods, 'diagnostic explanation omitted'
            assert summary[key] in summary_ui['essValue' if key.startswith('ess') else 'rhatValue'][1]
            count += 1
    diagnostics = rows[0]['diagnostics']
    for i, interval in enumerate(diagnostics['state_ranges']):
        state = ' – '.join(interval) if interval else 'Unavailable'
        assert 'States ' + state in methods, 'cross-chain cutoff missing'
        for key in ('used', 'discarded'):
            assert f"{diagnostics[key][i]:,} {key}" in methods
        count += 3
    return count

def plot_geometry(app):
    return app.js("""const traces = [...document.querySelectorAll('#traces .ice-trace-row')].map(holder=>{
      const svg=holder.querySelector('svg');
      const grid=svg.querySelector('g[transform] line.ice-grid');
      const boundary=svg.querySelector('[data-state]');
      return {
        id:Number(holder.dataset.slotId), height:Number(svg.getAttribute('height')),
        left:Number(grid?.getAttribute('x1')??0), right:Number(grid?.getAttribute('x2')??0),
        boundary:boundary?.dataset.state??null, cutoff:Number(boundary?.getAttribute('x1')??0),
        shade:[...svg.querySelectorAll('.ice-burn')].map(node=>[+node.getAttribute('x'),+node.getAttribute('width')]),
        series:[...svg.querySelectorAll('[data-burn]')].map(group=>{
          const dot=group.querySelector('circle');
          return {burn:group.dataset.burn==='true',
            path:group.querySelector('path[fill=none]')?.getAttribute('d')??null,
            single:dot?[+dot.getAttribute('cx'),+dot.getAttribute('cy')]:null}
        })
      }
    });
    const axis = document.querySelector('#traces svg[aria-label^="MCMC state"]');
    const density=document.querySelector('svg[aria-label^="Posterior density"]');
    const grid=density?.querySelector('line.ice-grid');
    return {traces,axis:axis?.getAttribute('aria-label')??'',
        density:density?{
            height:+density.getAttribute('height'),left:+grid.getAttribute('x1'),right:+grid.getAttribute('x2'),
            paths:[...density.querySelectorAll('g[data-slot-id] path[fill=none]')].map(p=>p.getAttribute('d')),
            mean:density.querySelector('[data-mean]')?.dataset.mean??null,
            hpd:density.querySelector('[data-hpd]')?.dataset.hpd??null
        }:null}""")


def path_points(path):
    assert path.startswith('M') and path.count('M') == 1 and not re.search(r'[^ML0-9.,-]', path)
    return [tuple(map(float, p.split(','))) for p in path[1:].split('L')]


def check_points(actual, samples, px, py):
    assert samples and len(actual) == len(samples), 'SVG path cardinality'
    for (x, y), (state, value) in zip(actual, samples):
        # SVG emits hundredth-of-a-pixel coordinates. JSON and DOM statistics use exact comparisons.
        assert abs(x - px(state)) <= .005001, 'SVG horizontal projection'
        assert abs(y - py(value)) <= .005001, 'SVG vertical projection'
    return len(actual)


def verify_geometry(geometry, rows):
    n, m, pieces = 0, 0, 0
    views = [r['workspace'] for r in rows]
    summary = views[0]['summary']
    assert len(views) == len(geometry['traces'])
    lo, hi = int(views[0]['state_min']), int(views[0]['state_max'])
    assert geometry['axis'].endswith(f'{lo} to {hi}'), 'shared state domain'
    values = [y for v in views for k in ('burnin_segments', 'segments') for seg in v[k] for _, y in seg]
    low, high = (min(values), max(values)) if values else (0, 0)
    for chain, row in zip(geometry['traces'], rows):
        v = row['workspace']
        left, right, height = chain['left'], chain['right'], chain['height']

        def px(state):
            return left + (.5 if lo == hi else (int(state)-lo)/(hi-lo)) * (right-left)

        def py(value):
            return height - 9 - (.5 if low == high else (value-low)/(high-low)) * (height-18)

        boundary = v['first_retained_state'] if row['removed'] else None
        assert chain['boundary'] == boundary, 'actual burn-in boundary'
        if boundary is not None and values:
            assert abs(chain['cutoff'] - px(boundary)) < 1e-6
        if row['removed'] and not v['restarts'] and values:
            start = px(v['raw_first_state'])
            stop = px(boundary or v['raw_last_state'])
            assert len(chain['shade']) == 1
            assert abs(chain['shade'][0][0] - start) < 1e-6
            assert abs(chain['shade'][0][1] - (stop - start)) < 1e-6
        segments = [(burn, seg) for burn, key in ((True, 'burnin_segments'), (False, 'segments')) for seg in v[key]]
        assert len(segments) == len(chain['series']), 'disconnected SVG segment count'
        for seg, (burn, samples) in zip(chain['series'], segments):
            assert burn == seg['burn'], 'burn-in trace assigned to wrong section'
            points = path_points(seg['path']) if seg['path'] else [seg['single']]
            n += check_points(points, samples, px, py)
            pieces += 1
    density = geometry['density']
    curves = [v['density'] for v in views if v['density']]
    assert bool(density) == bool(curves), 'density availability mismatch'
    if curves:
        assert len(curves) == len(density['paths'])
        domain = [x for series in curves for x, _ in series]
        if summary['mean'] is not None:
            domain.append(summary['mean'])
            exact(density['mean'], summary['mean'])
        if summary['hpd95'] is not None:
            domain.extend(summary['hpd95'])
            exact(density['hpd'], summary['hpd95'])
        xmin, xmax = min(domain), max(domain)
        ys = [0., *(y for series in curves for _, y in series)]
        ymin, ymax = min(ys), max(ys)
        bottom = max(20, density['height'] - (64 if summary['hpd95'] else 44))
        for path, samples in zip(density['paths'], curves):
            m += check_points(path_points(path), samples,
                              lambda x: density['left']+(density['right']-density['left'])*(x-xmin)/(xmax-xmin),
                              lambda y: bottom-(bottom-10)*(y-ymin)/(ymax-ymin))
    return dict(trace_points=n, density_points=m, trace_segments=pieces)


def compare(app, args, folder, inputs, column, profile, burn, *, public=False, extras=()):
    folder.mkdir()
    ready(app, len(inputs))
    pressed = "#parameterList [aria-pressed=true]"
    app.wait(f"document.querySelector('{pressed} .sp-param-value')?.title.includes('classic positive-sequence ESS')", 45)
    assert app.eval(f"document.querySelector('{pressed}').dataset.column") == column
    score = app.eval(f"document.querySelector('{pressed} .sp-param-value').dataset.ess??null")
    ui = capture(app)
    geometry = plot_geometry(app)
    primary = folder / 'gui.json'
    export(app, {'Primary output': primary})
    rows = json.loads(primary.read_bytes())
    assert len(rows) == len(inputs)
    assert all(row['column'] == column and row['compat'] == profile and
               row['burnin'] == {burn[0]: burn[1]} for row in rows), 'wrong selection exported'
    width = rows[0]['workspace']['width']
    result = replay(args, folder, inputs, column, profile, burn, width, primary, public=public, extras=extras)
    result.update(width=width, profile=profile, burnin={burn[0]: burn[1]},
                  ui_fields=verify_numbers(ui, rows), **verify_geometry(geometry, rows))
    expected = rows[0]['workspace']['summary']['ess']
    assert (None if score is None else float(score)) == expected, 'parameter list and summary ESS disagree'
    result['parameter_index_matches'] = True
    result['gui_all_fields_equal'] = True
    ready(app, len(inputs))
    return rows, result


def measure(args, app, root, group, report):
    report['input'], paths = snapshot_sources(root, group)
    start = time.monotonic()
    add(app, paths)
    report['load_s'] = time.monotonic() - start
    with paths[0].open() as f:
        header = next(line.split() for line in f if line.strip() and not line.startswith(('#', '[')))
    columns = app.eval("Array.from(document.querySelectorAll('#parameterList [data-column]'),b=>b.dataset.column)")
    assert len(columns) > 1 and columns == header[1:len(columns)+1], 'parameter header mismatch'
    report['columns'] = len(header)-1
    for percent in (10, 20, 0):
        changed = time.monotonic()
        if percent != 10:
            before = app.eval("document.querySelector('#rows [data-field=retained]').dataset.value")
            select(app, '#burn', str(percent))
            app.wait("document.querySelector('#rows [data-field=retained]')?.dataset.value!=="
                     + json.dumps(before) + " && document.querySelector('#rows [data-field=retained]')"
                     + f" && document.querySelector('#burn').value==='{percent}'", 45)
        ms = (time.monotonic() - changed) * 1000
        rows, check = compare(app, args, root / str(percent), paths, columns[0], 'sophy', ('percent', percent))
        check.update(percent=percent, refresh_ms=ms if percent != 10 else None,
                     parameter_index=1, core_cli_tui_sha256=check['cli_sha256'],
                     counts=[r['count'] for r in rows])
        report['series'].append(check)
        print(group, percent, 'native values and four exports match', flush=True)
        if percent == 10:
            app.shot('traces')
    select(app, 'select[aria-label="Appearance"]', 'dark')
    app.wait("document.querySelector('.sp-app').dataset.theme==='dark'")
    inspector(app, True)
    inspector(app, False)
    app.shot('dark')
    assert not app.eval("document.querySelector('[data-testid=inspector]')!=null")
    inspector(app, True)
    select(app, 'select[aria-label="Appearance"]', 'light')
    app.wait("document.querySelector('.sp-app').dataset.theme==='light'")
    report['theme_and_inspector'] = True


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    binaries(ap)
    ap.add_argument('--groups', nargs='+', choices=['chry', 'mtdna'], default=['chry', 'mtdna'])
    args = ap.parse_args()
    args.out.mkdir(parents=True, exist_ok=False)
    builds = build_ids(args)
    audit = dict(status='FAIL', driver_sha256=sha(Path(__file__)), groups=[], **builds)
    try:
        for group in args.groups:
            folder = args.out / group
            folder.mkdir()
            report = dict(group=group, status='FAIL', series=[], **builds)
            audit['groups'].append(report)
            try:
                with tempfile.TemporaryDirectory(dir='scratch') as tmp:
                    root = Path(tmp)
                    with Native(args.desktop, root) as app:
                        launch(app)
                        app.shot('dashboard')
                        report['startup_s'] = app.startup_s
                        measure(args, app, root, group, report)
                    report['ephemeral_screens'] = {n: sha(root / (n+'.png')) for n in ['dashboard', 'traces', 'dark']}
                assert build_ids(args) == builds, 'executable changed during run'
                report['status'] = 'PASS'
            except Exception as error:
                # No browser text, file identifiers, paths, labels, draws, or raw exceptions in this report.
                tb = error.__traceback__
                frames = []
                while tb:
                    frames.append([tb.tb_frame.f_code.co_name, tb.tb_lineno])
                    tb = tb.tb_next
                report['error'] = {'type': type(error).__name__, 'frames': frames}
                if isinstance(error, RuntimeError):
                    for kind in ['no such element', 'stale element reference', 'javascript error',
                                 'element click intercepted', 'element not interactable', 'invalid session id']:
                        if kind in str(error):
                            report['error']['webdriver_code'] = kind
                print(group, 'failed', report['error'], flush=True)
            finally:
                write(folder / 'result.json', report)
        if all(g['status'] == 'PASS' for g in audit['groups']):
            audit['status'] = 'PASS'
    finally:
        write(args.out / 'summary.json', audit)
    return int(audit['status'] != 'PASS')


if __name__ == '__main__':
    raise SystemExit(main())
