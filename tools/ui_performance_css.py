#!/usr/bin/env python3
"""Separate CSS diagnostic in a temporary instance of the original and interim builds.

The scored benchmark does not alter any styles. This diagnostic compares the
same four controls before, during and after temporary WebView style overrides.
"""
from argparse import ArgumentParser
import json
import os
from pathlib import Path
import tempfile
import time

from ui_performance import (Display, FileWatch, background_sample, busy_percent, cgroup,
                            cpu_ticks, hover, io_audit, prepare, selections, sha, sophy)


def shading(root, args, report, display):
    """For a build with the dense single-file gradient still enabled."""
    from ui_performance_large import large_input
    args.app, args.burn = 'after', 0
    files, names, report['input'] = large_input(root, False)
    styles = [
        ('original', ''),
        ('no-shade', '#traces path[fill^="url"]{display:none!important}'),
        ('no-hit', '#traces svg path{pointer-events:none!important}'),
        ('speed', '#traces path[stroke]{shape-rendering:optimizeSpeed!important}'),
        ('bevel', '#traces path[stroke]{stroke-linejoin:bevel!important}'),
        ('restored', ''),
    ]
    with sophy(root, files, names, args, report['input']['rows_per_file']) as ui, FileWatch(files) as watch:
        report['client'] = ui.report()
        hover(display, ui.switch('trace'))
        display.click()
        time.sleep(1.4)
        for name, style in styles:
            ui.app.js("""
                document.getElementById('temporary-style-probe')?.remove()
                const style=document.createElement('style')
                style.id='temporary-style-probe';style.textContent=arguments[0];document.head.appendChild(style)
            """, style)
            time.sleep(.4)
            trial = selections(display, ui, 'trace', watch, args)
            effects = ui.app.js("""
                const group = document.querySelector('#traces')
                const canvas = group.querySelector('.ice-trace-row svg')
                const line = [...canvas.querySelectorAll('path[stroke]')]
                const fills = [...canvas.querySelectorAll('path[fill^="url"]')]
                return {width:group.dataset.previewWidth, w:canvas.clientWidth, h:canvas.clientHeight,
                  paths:line.length,segments:canvas.querySelectorAll('g[data-burn]').length,
                  chars:line.reduce((a,p)=>a+p.getAttribute('d').length,0),
                  vertices:line.reduce((a,p)=>a+(p.getAttribute('d').match(/[ML]/g)||[]).length,0),
                  fill:fills.reduce((a,p)=>a+p.getAttribute('d').length,0),
                  visibleFill:fills.filter(p=>getComputedStyle(p).display!=='none').length,
                  rendering:getComputedStyle(line[0]).shapeRendering, joins:getComputedStyle(line[0]).strokeLinejoin,
                  hit:getComputedStyle(line[0]).pointerEvents}
            """)
            assert effects['paths'] == 1 and effects['visibleFill'] == int(name != 'no-shade')
            if report['trials']:
                baseline = report['trials'][0]['effects']
                for key in ('width', 'w', 'h', 'vertices', 'chars', 'fill'):
                    assert effects[key] == baseline[key]
                if name == 'restored':
                    assert effects == baseline
            report['trials'].append(dict(name=name, effects=effects, **trial))
            print(name, effects, trial['timing_ms'])


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    Path('scratch').mkdir(exist_ok=True)
    args.burn, args.count, args.app = 740, 8, 'before'
    background = background_sample()
    host_start = cpu_ticks()
    report = dict(start=io_audit.now(), trials=[], initial_load=os.getloadavg(), cpu_before_pct=background,
                  driver_sha256=sha(Path(__file__)),
                  benchmark_sha256=sha(Path('tools/ui_performance.py')))
    backdrop = 'backdrop-filter:none!important;-webkit-backdrop-filter:none!important;'
    shadows = 'box-shadow:none!important;'
    motion = 'animation:none!important;transition:none!important;'
    all_effects = backdrop + shadows + motion + 'filter:none!important;'
    trials = [('default', ''), ('no_backdrop', backdrop), ('no_shadows', shadows),
              ('static', all_effects), ('restored', '')]
    with tempfile.TemporaryDirectory(dir='scratch', prefix='styles-') as temp, Display() as display:
        root = Path(temp)
        if args.shading:
            shading(root, args, report, display)
        else:
            effects_trial(root, args, report, display, trials)
    report.update(finished=io_audit.now(), final_load=os.getloadavg(),
                  cpu_during_pct=busy_percent(host_start, cpu_ticks()),
                  cpu_after_pct=background_sample())
    report['peak_bytes'] = int((cgroup() / 'memory.peak').read_text())
    args.out.parent.mkdir(exist_ok=True, parents=True)
    with args.out.open('x') as stream:
        json.dump(report, stream, indent=2, allow_nan=False)
        stream.write('\n')


def effects_trial(root, args, report, display, trials):
    files, names, report['input'] = prepare(root, 'raw', args.burn)
    with sophy(root, files, names, args) as ui, FileWatch(files) as watch:
        report['client'] = ui.report()
        for name, style in trials:
            ui.app.js("""
                document.getElementById('temporary-style-probe')?.remove();
                if (arguments[0]) {
                    const s=document.createElement('style');
                    s.id='temporary-style-probe';
                    s.textContent='*,*::before,*::after{'+arguments[0]+'}';
                    document.head.appendChild(s);
                }""", style)
            time.sleep(.8)
            effects = ui.app.js("""
                const card=getComputedStyle(document.querySelector('.sp-card'));
                const background=getComputedStyle(document.querySelector('.sp-app'),'::before');
                return {filter:background.filter!=='none',
                    backdrop:(card.backdropFilter||card.webkitBackdropFilter||'none')!=='none',
                    shadow:card.boxShadow!=='none'}""")
            if name == 'static':
                assert not any(effects.values())
            if name == 'restored':
                assert effects == report['trials'][0]['effects']
            trial = selections(display, ui, 'trace', watch, args)
            report['trials'].append(dict(name=name, effects=effects, **trial))
            print(name, effects, trial['timing_ms'])


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('--shading', action='store_true', help='isolate the single-file SVG fill cost')
    for arg in ['desktop', 'cli', 'out']:
        parser.add_argument('--' + arg, type=Path, required=True)
    run(parser.parse_args())
