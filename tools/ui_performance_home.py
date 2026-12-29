#!/usr/bin/env python3
"""Localise the dashboard shadow effect observed in the separate WebKit probe."""
from argparse import ArgumentParser
from contextlib import closing
from pathlib import Path
import time

from ui_performance import ROWS, busy_percent, cpu_ticks, hover, sha
from ui_performance_damage import diagnose, style
from ui_performance_paint import Timeline, calibration, clock_check, core_threads, measure, observe
from ui_performance_report import stats


def variants():
    base = '.sp-app .sp-home '
    hero = base + '.sp-hero'
    blank = '{box-shadow:none!important}'
    yield 'initial', ''
    yield 'hero', hero + blank
    yield 'import', base + '.sp-import' + blank
    yield 'buttons', base + ':is(.sp-btn,.sp-icon-btn)' + blank
    yield 'except-hero', base + ':not(.sp-hero)' + blank
    yield 'entire-home', base + '*' + blank
    yield 'restored', ''
    yield 'hero-border', hero + '{box-shadow:0 1px 0 rgb(4 28 33 / 8%)!important}'
    yield 'hero-repeat', hero + blank
    yield 'reset', ''


def suite(args, report, display, ui, watch):
    report.update(experiment=sha(Path(__file__)), phase='tools',
                  probe_script=sha(Path(__file__).with_name('ui_performance_paint.py')))
    hover(display, ui.switch('trace'))
    display.click()
    time.sleep(.8)
    hover(display, ui.rows()[ROWS[-1]])
    display.click()
    time.sleep(.8)
    ui.check(ROWS[-1], 'trace')
    report['clock_checks'] = [clock_check(ui.app)]
    observe(ui.app)
    threads = core_threads(ui)
    with closing(Timeline(display)) as damage:
        for name, css in variants():
            style(ui, css)
            time.sleep(.32)
            actions, targets = calibration('tools', display, ui)
            watch.opens()
            ui.app.js('window.sophyPaint.enabled=true')
            cpu = cpu_ticks()
            events = [measure(ui, display, damage, threads, i, targets[i]) for i in actions]
            load = busy_percent(cpu, cpu_ticks())
            ui.app.js('window.sophyPaint.enabled=false; window.sophyPaint.active=null')
            opens = watch.opens()
            assert opens == 0
            report['trials'].append(dict(name=name, css=css, events=events, opens=opens, busy_pct=load))
            print(name, load, stats(e['result_ms'] for e in events if e['action'] == 'dashboard'), flush=True)
    report['clock_checks'].append(clock_check(ui.app))


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    diagnose(parser.parse_args(), suite)
