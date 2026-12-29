#!/usr/bin/env python3
"""Untimed native all-parameter sweep. No sampled input values are persisted."""
from argparse import ArgumentParser
import json
from pathlib import Path
import tempfile
import time

from ui_performance import CHAIN_FIELDS, Display, exact, hash_json, io_audit, point, prepare, sha, sophy
from ui_performance_numbers import invoke


def select_row(ui, display, name, index):
    web = ui.app
    # Scroll using the actual list, preserving virtualization. No direct
    # application-state or model mutation. Wait until the target is visible.
    web.js("""
       const list=document.getElementById('parameterList');
       const row=[...list.querySelectorAll('.sp-param')].find(e=>e.dataset.column===arguments[0]);
       if(row) row.scrollIntoView({block:'center',behavior:'instant'});
       else list.scrollTop=arguments[1]*25;
    """, name, index)
    time.sleep(.14)
    rect = web.js("""
       const row=[...document.querySelectorAll('#parameterList .sp-param')].find(
           e=>e.dataset.column===arguments[0]);
       if (!row) return null;
       const r=row.getBoundingClientRect();
       if (!row.contains(document.elementFromPoint(r.x+60,r.y+r.height/2))) return null;
       return [r.x+screenX,r.y+screenY,r.width,r.height].map(Math.round);
    """, name)
    assert rect, f'invisible control at index {index}'
    display.move(*point(rect))
    time.sleep(.03)
    display.click()
    deadline = time.monotonic() + 15
    while time.monotonic() < deadline:
        if web.js("""
           const target=arguments[0];
           return document.querySelector('#traceHeading')?.dataset.column===target &&
             document.querySelector('.sp-param[aria-selected=true],.sp-param[aria-pressed=true]')?.dataset.column===target &&
             !!document.querySelector('#mean') &&
             document.querySelectorAll('#rows tr').length===7 &&
             !document.querySelector('button[aria-label=Export]')?.disabled
        """, name):
            ui.check(index, 'estimates' if ui.after else 'trace')
            return
        time.sleep(.05)
    raise TimeoutError(f'selection at index {index}')


def check_extended(ui, summary):
    """The new estimates view also exposes pooled and parameter-list fields."""
    ui.app.wait("!document.querySelector('#count button[aria-label=\"Cancel ESS index\"]')", 30)
    values, indexed = ui.app.eval("""[
        ['median', 'sd', 'mcse', 'rhatValue'].map(id=>document.getElementById(id).dataset.value),
        ['mean', 'ess'].map(key=>{
            const row=document.querySelector('#parameterList .sp-param[aria-selected=true]');
            return row.querySelector('[data-'+key+']')?.dataset[key]??null;
        })
    ]""")
    expected = [summary[key] for key in ('median', 'sd', 'mcse', 'rhat', 'mean', 'ess')]
    for value, reference in zip(values, expected[:4], strict=True):
        exact(value, reference)
    for value, reference in zip(indexed, expected[4:], strict=True):
        if reference is None:
            assert value is None
        else:
            exact(value, reference)
    return expected


def run(args):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    assert args.app in ('before', 'after')
    data = dict(start=io_audit.now(), app=args.app, desktop_sha256=sha(args.desktop),
                cli_sha256=sha(args.cli), driver_sha256=sha(Path(__file__)),
                benchmark_sha256=sha(Path('tools/ui_performance.py')), groups=[])
    Path('scratch').mkdir(exist_ok=True)
    with Display() as display:
        for burn in args.burns:
            args.burn = burn
            with tempfile.TemporaryDirectory(dir='scratch', prefix='sweep-') as temp:
                root = Path(temp)
                paths, names, info = prepare(root, 'raw', burn)
                with sophy(root, paths, names, args) as ui:
                    # Each visible result must match all unrounded summaries and
                    # all fields in all seven per-chain rows before advancing.
                    memory = [dict(columns=0, **ui.memory())]
                    extended = []
                    for index, name in enumerate(names):
                        if ui.after or index not in ui.expected:
                            rows = invoke(args.cli, paths, name, burn, 512)
                            summary = rows[0]['workspace']['summary']
                            ui.expected[index] = dict(
                                summary=[summary[k] for k in ('mean', 'hpd95', 'ess')],
                                chains=[[r[k] for k in CHAIN_FIELDS] for r in rows])
                        select_row(ui, display, name, index)
                        if ui.after:
                            extended.append(check_extended(ui, summary))
                        if (index+1) % 10 == 0 or index == len(names)-1:
                            memory.append(dict(columns=index+1, **ui.memory()))
                            print(burn, index+1, 'visible selections compared')
                    data['groups'].append(dict(removed_per_file=burn, source_sha256=info['source_sha256'],
                        parameters=len(names), scalar_or_interval_fields=(3+7*len(CHAIN_FIELDS))*len(names),
                        summaries_sha256=hash_json(ui.expected), memory=memory))
                    if ui.after:
                        data['groups'][-1].update(extended_fields=sum(map(len, extended)),
                                                  extended_sha256=hash_json(extended))
    data['finished'] = io_audit.now()
    args.out.parent.mkdir(parents=True, exist_ok=True)
    with args.out.open('x') as stream:
        json.dump(data, stream, allow_nan=False, indent=2)
        stream.write('\n')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    parser.add_argument('--app', choices=['before', 'after'], required=True)
    parser.add_argument('--burns', type=int, choices=(0, 740), nargs='+', default=[740, 0])
    for field in ('desktop', 'cli', 'out'):
        parser.add_argument('--' + field, required=True, type=Path)
    run(parser.parse_args())
