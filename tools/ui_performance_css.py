#!/usr/bin/env python3
"""Separate CSS diagnostic in a temporary instance of the original build.

The scored benchmark does not alter any styles. This diagnostic compares the
same four controls before, during and after temporary WebView style overrides.
"""
from argparse import ArgumentParser
import json
from pathlib import Path
import tempfile
import time

from ui_performance import Display, FileWatch, cgroup, io_audit, prepare, selections, sha, sophy


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    args.burn, args.count, args.app = 740, 8, 'before'
    report = dict(start=io_audit.now(), trials=[], driver_sha256=sha(Path(__file__)),
                  benchmark_sha256=sha(Path('tools/ui_performance.py')))
    backdrop = 'backdrop-filter:none!important;-webkit-backdrop-filter:none!important;'
    shadows = 'box-shadow:none!important;'
    motion = 'animation:none!important;transition:none!important;'
    all_effects = backdrop + shadows + motion + 'filter:none!important;'
    trials = [('default', ''), ('no_backdrop', backdrop), ('no_shadows', shadows),
              ('static', all_effects), ('restored', '')]
    with tempfile.TemporaryDirectory(dir='scratch', prefix='styles-') as temp, Display() as display:
        root = Path(temp)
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
    report['finished'] = io_audit.now()
    report['peak_bytes'] = int((cgroup() / 'memory.peak').read_text())
    args.out.parent.mkdir(exist_ok=True, parents=True)
    with args.out.open('x') as stream:
        json.dump(report, stream, indent=2, allow_nan=False)
        stream.write('\n')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for arg in ['desktop', 'cli', 'out']:
        parser.add_argument('--' + arg, type=Path, required=True)
    run(parser.parse_args())
