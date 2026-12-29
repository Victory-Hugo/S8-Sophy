#!/usr/bin/env python3
"""Separate X11 dispatch, WebKit scheduling and drawing in an isolated diagnostic.

This does not participate in scored measurements. Each style is temporary and
recalibrated against real, warmed output. No coordinates encode parameter names.
"""
from argparse import ArgumentParser
from contextlib import closing
import ctypes as C
import os
from pathlib import Path
import time

from ui_performance import ROWS, busy_percent, cgroup, cpu_ticks, hover, reference, sha, warm
from ui_performance_damage import Damage, DamageEvent, diagnose, style
from ui_performance_report import stats


class Timeline(Damage):
    def frames(self):
        """Keep the X server's own event times relative to its first rectangle."""
        self.sync(self.d, 0)
        event = DamageEvent()
        result = []
        while self.pending(self.d):
            self.next(self.d, C.byref(event))
            if event.type == self.base and event.damage == self.id:
                if not result:
                    first = event.timestamp
                area = event.area
                offset = (event.timestamp - first) % 2**32
                result.append([offset, area.x, area.y, area.width, area.height])
        return result


def cases(phase):
    # Keep scientific geometry, downsampling and data identical. The speed
    # and line-style variants are only for locating rasterization costs.
    photo = '.sp-app::before{background-image:none!important}'
    wash = '.sp-app::after{background-image:none!important}'
    shadows = '.sp-app *,.sp-app *::before,.sp-app *::after{box-shadow:none!important}'
    corners = '#trace .sp-card{border-radius:0!important}'
    paper = '#trace .sp-card{background:var(--sp-paper)!important}'
    lines = '#traces .ice-trace-row path[stroke]'
    yield 'initial', ''
    yield 'card-shadow', '#trace .sp-card{box-shadow:none!important}'
    yield 'all-shadows', shadows
    yield 'card-corners', corners
    yield 'card-paper', paper
    yield 'glacier', photo
    yield 'wash', wash
    yield 'glacier-wash', photo + wash
    if phase == 'trace':
        yield 'midpoint', ''
        yield 'bevel', lines + '{stroke-linejoin:bevel!important}'
        yield 'solid-lines', lines + '{stroke-dasharray:none!important}'
        yield 'raster-hint', lines + '{shape-rendering:optimizeSpeed!important}'
    yield 'flat-surfaces', photo + wash + shadows + corners + paper
    yield 'restored', ''


def observe(app):
    # No serialisation or layout queries on the critical path. All timestamps
    # are coarse wall-clock samples. Pixel matching remains on a monotonic clock.
    app.js("""
        const probe = window.sophyPaint = {enabled:false, active:null};
        let target = null;
        document.addEventListener('pointerdown',e=>{
            if (!probe.enabled) return;
            const stamp = Date.now();
            const hit = e.target.closest('#parameterList .sp-param[data-column],'
                +'[role=tab][data-tracer-tab],button[data-screen]');
            if (!hit) return;
            target = hit;
            const active = probe.active = {trusted:e.isTrusted, times:{down:stamp}};
            requestAnimationFrame(()=>{
                active.times.frame = Date.now();
                setTimeout(()=>{ active.times.task = Date.now() },0);
            });
        },true);
        document.addEventListener('pointerup',()=>{
            if (probe.active) probe.active.times.up = Date.now();
        },true);
        const observer = new MutationObserver(()=>{
            const state = probe.active;
            if (!state || state.times.summary) return;
            const t = state.times;
            const {column,screen,tracerTab} = target.dataset;
            if (!t.selected && (target.getAttribute('aria-selected')==='true' ||
                    target.getAttribute('aria-current')==='page')) t.selected = Date.now();
            if (!t.selected) return;
            if (column && document.getElementById('traceHeading')?.dataset.column!==column) return;
            if (screen && document.querySelector('.sp-app').dataset.screenActive!==screen) return;
            if (tracerTab && document.getElementById('trace')?.dataset.tab!==tracerTab) return;
            t.summary = Date.now();
            requestAnimationFrame(()=>{ t.next = Date.now() });
        });
        observer.observe(document.querySelector('.sp-app'),{
            attributes:true, subtree:true, childList:true,
            attributeFilter:['aria-selected','aria-current','data-column','data-screen-active','data-tab']
        });
    """)


def clock_check(app):
    readings = []
    for _ in range(4):
        start = time.time_ns() / 1e6
        clock = app.eval('Date.now()')
        stop = time.time_ns() / 1e6
        readings.append([round(clock - stop, 3), round(clock - start, 3)])
    # A millisecond Date.now tick can be rounded or truncated.
    assert all(low <= 2 and high >= -2 for low, high in readings), 'different wall clocks'
    return readings


def geometry(ui):
    return ui.app.eval("""(()=>{
        const paths=[...document.querySelectorAll('#traces .ice-trace-row path[stroke]')];
        return {
            chars:paths.reduce((sum,p)=>sum+p.getAttribute('d').length,0),
            strokes:paths.length,
            dashed:paths.filter(p=>getComputedStyle(p).strokeDasharray!=='none').length,
            join:paths.length?getComputedStyle(paths[0]).strokeLinejoin:null,
            rendering:paths.length?getComputedStyle(paths[0]).shapeRendering:null
        }
    })()""")


def core_threads(ui):
    """Retain only main-thread counters for the current, isolated session."""
    sid = ui.app.process.pid
    found = {}
    for pid in map(int, (cgroup() / 'cgroup.procs').read_text().split()):
        try:
            if pid != sid and os.getsid(pid) != sid:
                continue
            folder = Path('/proc') / str(pid)
            role = {'sophy-desktop': 'desktop', 'WebKitWebProces': 'webview'}.get(
                (folder / 'comm').read_text().strip())
            if role:
                assert role not in found
                found[role] = folder / 'schedstat'
        except (FileNotFoundError, ProcessLookupError):
            continue
    assert sorted(found) == ['desktop', 'webview']
    return found


def counters(threads):
    return {role: list(map(int, file.read_text().split()[:2])) for role, file in threads.items()}


def per_thread(start, stop):
    return {role: dict(runtime_ms=round((stop[role][0] - times[0]) / 1e6, 3),
                       runnable_wait_ms=round((stop[role][1] - times[1]) / 1e6, 3))
            for role, times in start.items()}


def measure(ui, display, damage, threads, action, target):
    selecting = isinstance(action, int)
    hover(display, ui.rows()[action] if selecting else ui.switch(action))
    for group in target.values():
        assert any((display.pixels(r) ^ v).bit_count() > gap for r, v, gap in group)
    damage.drain()
    initial = counters(threads)
    before = time.monotonic_ns()
    wall = time.time_ns()
    start = display.click()
    pixels, gaps = display.until(start, target)
    stop_wall = time.time_ns()
    stop = time.monotonic_ns()
    usage = per_thread(initial, counters(threads))
    time.sleep(.075)
    frames = damage.frames()
    if selecting:
        ui.check(action, 'trace')
    else:
        ui.check(ROWS[-1], action)
    data = ui.app.eval('window.sophyPaint.active')
    assert data['trusted'] and frames
    ticks = {k: round(t - wall / 1e6, 3) for k, t in data['times'].items()}
    assert {'down', 'up', 'selected', 'summary', 'frame'} <= set(ticks), 'missing UI phase'
    return dict(action=action, ticks=ticks, main_threads=usage, rects=frames, **pixels,
                clock_bracket_ms=round((start-before) / 1e6, 3),
                wall_drift_ms=round(((stop_wall-wall) - (stop-before)) / 1e6, 3),
                poll_p95_ms=stats(gaps)['p95'], geometry=geometry(ui))


def calibration(phase, display, ui):
    if phase == 'trace':
        return ROWS * 3, warm(display, ui, 'trace', .36)
    pair = ('dashboard', 'tool') if phase == 'tools' else ('estimates', 'trace')
    areas = ui.areas('trace') + [(740, 250, 186, 30), (840, 435, 20, 290), (1130, 300, 18, 400)]
    targets, probes = {}, {}
    for action in pair:
        hover(display, ui.switch(action))
        display.click()
        time.sleep(.65)
        ui.check(ROWS[-1], action)
        targets[action] = [display.pixels(rect) for rect in areas]
    for active, other in (pair, tuple(reversed(pair))):
        checks = [reference(rect, a, [b]) for rect, a, b in zip(areas, targets[active], targets[other])
                  if (a ^ b).bit_count() >= 100]
        assert len(checks) >= 2
        probes[active] = {'result_ms': checks}
    return pair * 6, probes


def suite(args, report, display, ui, watch):
    report['experiment'] = sha(Path(__file__))
    report['phase'] = args.phase
    hover(display, ui.switch('trace'))
    display.click()
    time.sleep(.8)
    if args.phase != 'trace':
        hover(display, ui.rows()[ROWS[-1]])
        display.click()
        time.sleep(.8)
        ui.check(ROWS[-1], 'trace')
    report['clock_checks'] = [clock_check(ui.app)]
    observe(ui.app)
    threads = core_threads(ui)
    with closing(Timeline(display)) as damage:
        for name, css in cases(args.phase):
            style(ui, css)
            time.sleep(.32)
            actions, targets = calibration(args.phase, display, ui)
            watch.opens()
            ui.app.js('window.sophyPaint.enabled=true')
            cpu = cpu_ticks()
            events = [measure(ui, display, damage, threads, i, targets[i]) for i in actions]
            load = busy_percent(cpu, cpu_ticks())
            ui.app.js('window.sophyPaint.enabled=false; window.sophyPaint.active=null')
            opens = watch.opens()
            assert opens == 0
            item = dict(name=name, css=css, events=events, opens=opens, busy_pct=load)
            report['trials'].append(item)
            print(name, load, stats(e['result_ms'] for e in events), flush=True)
    report['clock_checks'].append(clock_check(ui.app))


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    parser.add_argument('--phase', choices=('trace', 'tabs', 'tools'), default='trace')
    diagnose(parser.parse_args(), suite)
