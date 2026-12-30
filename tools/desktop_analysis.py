#!/usr/bin/env python3
"""Exercise Temporal Analysis project persistence in an isolated Linux WebKit profile."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess as sp
import tempfile

from desktop_driver import Native
from desktop_ice import add
from pty_matrix import sha, write
from trace_history import fixtures


def menu(app, action):
    app.click('button[aria-label="Analysis"]')
    selector = f'[data-analysis="{action}"]'
    app.wait(f'document.querySelector(\'{selector}\')')
    app.click(selector)
    app.wait('document.querySelector("[role=dialog]")')


def grid(app, size):
    app.wait(f"""!document.querySelector('[role=dialog]') &&
        document.querySelectorAll("table[aria-label=History] tbody tr").length==={size} &&
        document.querySelector('[data-testid=plot]') && !document.querySelector('[role=alert]')""")


def project(app, path, save):
    app.click('[aria-label="Project menu"]')
    app.click(f'section.file-menu button:nth-of-type({3 if save else 2})')
    app.wait('document.querySelector(\'[aria-label="Project path"]\')')
    app.type('input[aria-label="Project path"]', path.resolve())
    app.button('Save project' if save else 'Open project')
    app.wait('!document.querySelector("[role=dialog]")')


def exercise(app, root, cli, record):
    app.wait('document.body.textContent.includes("Ready") && !document.querySelector("#sophy-launch")')
    if shutil.which('xprop'):
        # GTK may accept a PNG yet omit it from the X11 window property if
        # it exceeds the server's request limit. Check the actual property.
        raw = sp.check_output(['xprop', '-name', 'Sophy', '-len', '1048576', '-notype',
                               '-f', '_NET_WM_ICON', '32c', '_NET_WM_ICON'], text=True)
        assert raw.startswith('_NET_WM_ICON = '), 'native taskbar icon missing'
        width, height, *pixels = map(int, raw.split('=', 1)[1].split(','))
        assert width == height == 256 and len(pixels) == width * height
        ink, cyan = pixels.count(0xff04141a), pixels.count(0xff87e2dd)
        assert ink > len(pixels) // 2 and cyan > len(pixels) // 20
        record['x11_icon'] = dict(size=width, ink=ink, cyan=cyan)
    app.do('/window/rect', dict(width=1260, height=790))
    log, trees, document = root/'history.log', root/'history.trees', root/'temporal.json'
    fixtures(log, trees)
    add(app, [log])
    app.wait('document.querySelector("#trace[data-ready=true]")')
    menu(app, 'skygrid')
    app.wait('document.querySelectorAll(".binding-origin").length===3')
    defaults = {
        'Bind skygrid-populations': 'skygrid.logPopSize', 'Bind cutoff': 'skygrid.cutOff',
        'Bind root-height': 'rootHeight', 'Maximum time from root height': 'upper',
        'Reconstruction method': 'tracer', 'Time grid': 'SkyGrid knots from log',
        'Time direction': '', 'Age of youngest tip': '0.0',
    }
    for key, value in defaults.items():
        assert app.eval('document.querySelector(arguments[0]).value', f'[aria-label="{key}"]') == value, key
    manual = '.time-grid-editor input[type=checkbox]'
    app.wait('document.querySelectorAll(".time-grid-editor input:disabled").length===2')
    app.shot('skygrid-defaults')
    app.click(manual)
    app.wait('!document.querySelector(".time-grid-editor input:disabled")')
    app.type('input[aria-label="Minimum time"]', '0')
    app.type('input[aria-label="Maximum time"]', '8')
    app.click(manual)
    app.button('Reconstruct')
    grid(app, 1)
    app.click('button[aria-label="Inspect original result"]')
    app.wait('document.querySelector(".source-code")')
    actual, = json.loads(app.eval('document.querySelector(".source-code").textContent'))
    expected, = json.loads(sp.check_output([str(cli), 'demography', '--model', 'skygrid',
        '--compat', 'tracer', '--burnin-percent', '10', '--max-height', 'upper', str(log)]))
    for key in ('grid', 'root', 'mapping', 'points', 'retained', 'removed'):
        assert actual[key] == expected[key], key
    assert actual['grid']['max_height'] == actual['root']['hpd95'][1] != actual['root']['median']
    assert actual['compat'] == 'tracer' and actual['preview'][0]['axis']['log']
    record.update(skygrid_defaults=defaults, skygrid_upper_matches_cli=True,
                  skygrid_points=len(actual['points']))
    app.click('button[aria-label="Inspect original result"]')
    app.click('nav [data-screen="Traces"]')
    app.wait('document.querySelector("#trace[data-ready=true]")')
    menu(app, 'createTemporal')
    app.type('input[aria-label="Minimum time"]', '0')
    app.type('input[aria-label="Maximum time"]', '8')
    app.type('input[aria-label="Number of bins"]', '23')
    app.button('Create analysis')
    app.wait('document.querySelector(".temporal-start")')
    layers = []
    for i, col in enumerate(('transition', 'transition2')):
        menu(app, 'appendDensity')
        app.type('input[aria-label="Bind density-column"]', col)
        app.button('Add curve')
        grid(app, i + 1)
        layers.append({'model': 'time-density', 'density-column': col})
    project(app, document, True)
    saved = json.loads(document.read_bytes())
    workspace = saved['project']['workspace']
    assert workspace['screen'] == 'Temporal'
    assert json.loads(workspace['options']['demography']['overlay']) == layers
    assert document.stat().st_size < 16384
    app.click('[aria-label="Close Temporal Analysis"]')
    app.button('Close analysis')
    app.wait('document.querySelector("#trace[data-ready=true]")')
    project(app, document, False)
    grid(app, 2)
    app.shot('restored')
    app.click('button[aria-label="Inspect original result"]')
    app.wait('document.querySelector(".source-code")')
    restored = json.loads(app.eval('document.querySelector(".source-code").textContent'))
    assert [v['model'] for v in restored] == ['time-density','time-density #2']
    for value, layer in zip(restored, layers):
        single, = json.loads(sp.check_output([str(cli), 'demography', '--model', 'time-density',
            '--density-column', layer['density-column'], '--time-range','0..8', '--bins', '23',
            '--burnin-percent', '10', str(log)]))
        for k in ('grid', 'mapping', 'points', 'retained', 'removed'):
            assert value[k] == single[k], k
    assert restored[0]['points'] != restored[1]['points']
    record.update(project_bytes=document.stat().st_size, independent_bindings=True,
                  compared_points=sum(len(v['points']) for v in restored), equal_to_individual_cli=True)


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--bin', required=True, type=Path)
    p.add_argument('--out', required=True, type=Path)
    args = p.parse_args()
    assert __debug__
    args.out.mkdir(parents=True)
    Path('scratch').mkdir(exist_ok=True)
    binary, cli = args.bin/'sophy-desktop', args.bin/'sophy'
    result = dict(status='FAIL', desktop_sha256=sha(binary), cli_sha256=sha(cli))
    try:
        with Native(binary.resolve(), args.out) as app, tempfile.TemporaryDirectory(dir='scratch') as d:
            try:
                exercise(app, Path(d).resolve(), cli.resolve(), result)
            except Exception:
                app.shot('failure')
                raise
        result['status'] = 'PASS'
    finally:
        write(args.out/'summary.json', result)
    print(result['status'], result['compared_points'], 'points after project reload')


if __name__ == '__main__':
    main()
