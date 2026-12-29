#!/usr/bin/env python3
"""Local repaint diagnostics for a pre-fix release, separate from scored timings.

Read XDamage rectangles on an isolated Xvfb root window. Never persist the
rendered image or the sampled values. Temporary CSS applies to this process
only and is removed for the last control in each run.
"""
from argparse import ArgumentParser
from contextlib import closing
import ctypes as C
import json
import os
from pathlib import Path
import tempfile
import time

from ui_performance import (Display, FileWatch, ROWS, background_sample, busy_percent, cgroup,
                            cpu_ticks, describe, hover, io_audit, point, prepare, reference, sha,
                            sophy, warm)
from ui_performance_input import drag_rate
from ui_performance_x11 import bind


class Rectangle(C.Structure):
    _fields_ = [('x', C.c_short), ('y', C.c_short), ('width', C.c_ushort), ('height', C.c_ushort)]


class DamageEvent(C.Structure):
    # XDamageNotifyEvent plus room for any unrelated XEvent read by XNextEvent.
    _fields_ = [
        ('type', C.c_int), ('serial', C.c_ulong), ('sent', C.c_int), ('display', C.c_void_p),
        ('drawable', C.c_ulong), ('damage', C.c_ulong), ('level', C.c_int), ('more', C.c_int),
        ('timestamp', C.c_ulong), ('area', Rectangle), ('geometry', Rectangle), ('pad', C.c_long*24),
    ]


class Damage:
    def __init__(self, display):
        self.d = display.d
        damage = C.CDLL('libXdamage.so.1')
        x11 = C.CDLL('libX11.so.6')
        ptr, word, num = C.c_void_p, C.c_ulong, C.c_int
        base, error, major, minor = num(), num(), num(), num()
        query = bind(damage, 'XDamageQueryExtension', num, ptr, ptr, ptr)
        version = bind(damage, 'XDamageQueryVersion', num, ptr, ptr, ptr)
        assert query(self.d, C.byref(base), C.byref(error))
        assert version(self.d, C.byref(major), C.byref(minor))
        self.base = base.value
        # XDamageReportRawRectangles = 0. XDamageNotify has event offset 0.
        self.id = bind(damage, 'XDamageCreate', word, ptr, word, num)(self.d, display.root, 0)
        self.pending = bind(x11, 'XPending', num, ptr)
        self.next = bind(x11, 'XNextEvent', num, ptr, ptr)
        self.sync = bind(x11, 'XSync', num, ptr, num)
        self.destroy = bind(damage, 'XDamageDestroy', None, ptr, word)
        self.drain()

    def close(self):
        self.destroy(self.d, self.id)

    def drain(self):
        self.sync(self.d, 0)
        event = DamageEvent()
        result = []
        while self.pending(self.d):
            self.next(self.d, C.byref(event))
            if event.type == self.base and event.damage == self.id:
                area = event.area
                result.append([area.x, area.y, area.width, area.height])
        return result


EDGE = ('#parameterList .sp-param[aria-selected=true]{box-shadow:none!important;'
        'background-image:linear-gradient(to right,var(--sp-accent) 0 2px,transparent 2px)!important}')
FLAT = '#parameterList,.sp-param{isolation:auto!important;contain:none!important;box-shadow:none!important}'


def effects():
    yield 'default', ''
    yield 'list-opaque', '#parameterList{background:var(--sp-paper)!important}'
    yield 'flat-list', FLAT
    yield 'no-ice', '.sp-app::before{display:none!important}'
    yield 'no-wash', '.sp-app::after{display:none!important}'
    yield 'no-background', '.sp-app::before,.sp-app::after{display:none!important}'
    yield 'no-clip', '.sp-card,.sp-rail,.sp-chart{border-radius:0!important}'
    yield 'no-effects', ('*,*::before,*::after{filter:none!important;box-shadow:none!important;'
                         'transition:none!important;animation:none!important}')
    yield 'flat-all', ('.sp-app::before,.sp-app::after{display:none!important} '
                       '.sp-card,.sp-rail,.sp-chart{border-radius:0!important;background:var(--sp-paper)!important} '
                       '*,*::before,*::after{box-shadow:none!important;transition:none!important;animation:none!important}')
    yield 'restored', ''


def layers():
    yield 'initial', ''
    yield 'clear-contain', '#parameterList{contain:none!important}'
    yield 'clear-isolation', '#parameterList{isolation:auto!important}'
    yield 'clear-shadow', '#parameterList .sp-param{box-shadow:none!important}'
    yield 'layout', '#parameterList{contain:layout!important}'
    yield 'paint', '#parameterList{contain:paint!important}'
    yield 'no-stack', '#parameterList{contain:none!important;isolation:auto!important}'
    yield 'no-contain-shadow', ('#parameterList{contain:none!important} '
                                '#parameterList .sp-param{box-shadow:none!important}')
    yield 'no-iso-shadow', ('#parameterList{isolation:auto!important} '
                            '#parameterList .sp-param{box-shadow:none!important}')
    yield 'flat-list', FLAT
    yield 'left-line', EDGE
    yield 'initial-again', ''


def style(ui, css):
    ui.app.js("""
        document.querySelector('#trial')?.remove()
        if (arguments[0]) {
            const s = document.createElement('style');
            s.id = 'trial';
            s.textContent = arguments[0];
            document.head.appendChild(s);
        }
    """, css)


def motion_trial(ui, display, damage, css, rows, watch):
    style(ui, css)
    time.sleep(.4)
    assert ui.rows()[1:8] == rows
    region = (rows[0][0]+5, rows[0][1]+2, 22, rows[-1][1]+rows[-1][3]-rows[0][1]-4)
    hover(display, rows[0])
    display.button(True)
    samples = []
    try:
        expected = []
        for row in rows:
            display.move(*point(row))
            time.sleep(.115)
            expected.append(display.pixels(region))
        probes = [reference(region, item, expected[:i]+expected[i+1:])
                  for i, item in enumerate(expected)]
        watch.opens()
        for slot in (5, 4, 3, 2, 1, 0, 1, 2, 3, 4, 5, 6):
            damage.drain()
            start = time.monotonic_ns()
            display.move(*point(rows[slot]))
            timing, _ = display.until(start, {'visible_ms': [probes[slot]]})
            time.sleep(.045)
            samples.append(dict(**timing, rectangles=damage.drain()))
        display.move(*point(rows[0]))
        time.sleep(.16)
        assert watch.opens() == 0
    finally:
        display.button(False)
    time.sleep(.45)
    drag = drag_rate(display, rows)
    time.sleep(.4)
    return dict(timing=describe([s['visible_ms'] for s in samples]), samples=samples, drag=drag)



def edge_trial(ui, display, css, page, watch):
    """Time both the initial highlight and a second fast gesture without XDamage."""
    style(ui, css)
    time.sleep(.5)
    targets = warm(display, ui, page, .37)
    watch.opens()
    events = []
    for held in (False, True):
        for row in ROWS*2:
            hover(display, ui.rows()[row])
            start = time.monotonic_ns()
            display.button(True)
            try:
                timing = {}
                if held:
                    timing, _ = display.until(start, {'highlight_ms': targets[row]['highlight_ms']})
                    time.sleep(.095)
            finally:
                display.button(False)
            values, _ = display.until(start, targets[row])
            # For held clicks, retain the highlight time measured before release.
            values.update(timing)
            events.append(dict(row=row, held=held, **values))
            ui.check(row, page)
    assert watch.opens() == 0
    moving = drag_rate(display, ui.rows()[1:8])
    time.sleep(.55)
    ui.check(1, page)
    return dict(events=events, moving=moving)


def run_suite(args, report, display, ui, watch):
    if args.suite == 'edge':
        report['css'] = EDGE
        for page in ('estimates', 'trace'):
            if page == 'trace':
                hover(display, ui.switch('trace'))
                display.click()
                time.sleep(.9)
            for name, css in [('default', ''), ('temp-css', EDGE), ('restored', '')]:
                start = cpu_ticks()
                item = edge_trial(ui, display, css, page, watch)
                cpu = busy_percent(start, cpu_ticks())
                report['trials'].append(dict(name=name, cpu=cpu, page=page, **item))
                print(page, name, cpu, item['moving']['changes_s'])
        return

    report['page'] = args.page
    if args.page == 'trace':
        hover(display, ui.switch('trace'))
        display.click()
        time.sleep(.9)
    rows = report['rows'] = ui.rows()[1:8]
    variants = effects() if args.suite == 'effects' else layers()
    with closing(Damage(display)) as damage:
        for name, css in variants:
            start = cpu_ticks()
            item = motion_trial(ui, display, damage, css, rows, watch)
            cpu = busy_percent(start, cpu_ticks())
            report['trials'].append(dict(name=name, cpu=cpu, **item))
            print(name, cpu, item['timing'], item['drag']['changes_s'])
    ui.check(1, args.page)


def diagnose(args, suite=run_suite):
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    assert not os.getenv('WEBKIT_DISABLE_COMPOSITING_MODE')
    assert not os.getenv('WEBKIT_FORCE_COMPOSITING_MODE')
    args.burn, args.app = 740, 'after'
    report = dict(start=io_audit.now(), driver=sha(Path(__file__)),
                  benchmark=sha(Path('tools/ui_performance.py')),
                  probe=sha(Path('tools/ui_performance_input.py')),
                  load=os.getloadavg(), cpu_before=background_sample(), trials=[])
    ticks = cpu_ticks()
    Path('scratch').mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir='scratch', prefix='repaint-') as temp, Display() as display:
        root = Path(temp)
        files, names, report['input'] = prepare(root, 'raw', args.burn)
        with sophy(root, files, names, args) as ui, FileWatch(files) as watch:
            report['client'] = ui.report()
            suite(args, report, display, ui, watch)
    report.update(finished=io_audit.now(), cpu_during=busy_percent(ticks, cpu_ticks()),
                  cpu_after=background_sample(), peak=int((cgroup()/'memory.peak').read_text()))
    args.out.parent.mkdir(exist_ok=True, parents=True)
    with args.out.open('x') as out:
        json.dump(report, out, allow_nan=False, indent=2)
        out.write('\n')


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    parser.add_argument('--page', choices=('estimates', 'trace'), default='trace',
                        help='drag diagnostics only. The edge test always runs both pages.')
    parser.add_argument('--suite', choices=('effects', 'layers', 'edge'), required=True)
    diagnose(parser.parse_args())
