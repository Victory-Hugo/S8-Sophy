#!/usr/bin/env python3
"""Verify both native chain scrollbars with real mouse drags and keyboard input."""
import argparse
import json
from pathlib import Path
import tempfile
import time

from desktop_ice import theme
from desktop_x11 import xdo, find
from pty_matrix import sha, write
from ui_performance import Display, hover, prepare, sophy


def geometry(app, selector):
    return app.js("""
        const box=document.querySelector(arguments[0]);
        const r=box.getBoundingClientRect();
        return {x:Math.round(r.left+screenX),y:Math.round(r.top+screenY),
            width:box.offsetWidth, height:box.offsetHeight, rail:box.offsetWidth-box.clientWidth,
            extra:box.scrollHeight-box.clientHeight, top:box.scrollTop,
            focus:box.tabIndex};
    """, selector)


def exercise(ui, display, selector):
    app = ui.app
    start = geometry(app, selector)
    assert start['focus'] == 0 and start['top'] == 0 and start['extra'] > 25, start
    assert 6 <= start['rail'] <= 16, start
    x = start['x'] + start['width'] - start['rail'] // 2
    y = start['y'] + 18
    display.move(x, y)
    time.sleep(.25)
    display.button(True)
    try:
        for dy in range(0, start['height']-18, 6):
            display.move(x, y+dy)
            time.sleep(.012)
    finally:
        display.button(False)
    box = 'document.querySelector(' + json.dumps(selector) + ')'
    app.wait(box+'.scrollTop >= '+str(start['extra']-1))
    dragged = geometry(app, selector)
    assert dragged['extra'] == start['extra'] and dragged['rail'] == start['rail']
    # Isolate scrolling from traversal order. Reverse as soon as the end
    # is visible, since native smooth scrolling could strand Home at 1px.
    display.move(35, 42)
    app.js('document.querySelector(arguments[0]).focus({preventScroll:true})', selector)
    app.wait('document.activeElement === '+box)
    xdo('key', '--clearmodifiers', 'Home')
    app.wait(box+'.scrollTop === 0')
    trips = []
    for _ in range(8):
        xdo('key', '--clearmodifiers', 'End')
        app.wait(box+'.scrollTop >= '+str(start['extra']-1))
        keyboard = geometry(app, selector)
        xdo('key', '--clearmodifiers', 'Home')
        app.wait(box+'.scrollTop === 0')
        trips.append([keyboard['top'], geometry(app, selector)['top']])
    time.sleep(.25)
    assert start == geometry(app, selector), 'chain geometry changed'
    assert trips == [[start['extra'], 0]] * 8
    return dict(layout=start, drag=dragged['top'], end=keyboard['top'], trips=trips)


def probe_samples(app):
    """The plot itself must keep its existing first/last sample shortcuts."""
    svg = 'document.querySelector(".ice-trace-row svg")'
    spot = svg + """.querySelector('circle[r="3.5"]')"""
    app.js(svg+'.focus({preventScroll:true})')
    app.wait('document.activeElement === '+svg)
    xdo('key', '--clearmodifiers', 'End')
    app.wait(spot)
    last = app.eval(spot+'.cx.baseVal.value')
    assert app.eval('document.querySelector(".ice-trace-scroll").scrollTop===0')
    xdo('key', '--clearmodifiers', 'Home')
    app.wait(spot+'.cx.baseVal.value < '+str(last))
    first = app.eval(spot+'.cx.baseVal.value')
    assert app.eval('document.querySelector(".ice-trace-scroll").scrollTop===0')
    return [first, last]


def run(a):
    assert __debug__
    a.out.mkdir(parents=True, exist_ok=False)
    a.app, a.burn = 'after', 740
    with tempfile.TemporaryDirectory(dir='scratch') as temp, Display() as display:
        root = Path(temp)
        files, names, info = prepare(root, 'raw', a.burn)
        with sophy(root, files, names, a) as ui:
            app = ui.app
            result = dict(driver_sha256=sha(Path(__file__)), input=info, checks={}, probes={}, **ui.report())
            xdo('windowfocus', '--sync', find('Sophy'))
            hover(display, ui.rows()[1])
            display.click()
            app.wait("document.querySelector('#traceHeading').dataset.column==="+json.dumps(names[1]))
            hover(display, ui.switch('trace'))
            display.click()
            app.wait("document.querySelector('.ice-trace-scroll svg') && "+
                     "!document.querySelector('button[aria-label=Export]').disabled")
            for mode in ('light', 'dark'):
                theme(app, mode)
                for name, selector in (('statistics', '.sp-detail .sp-scroller'),
                                       ('traces', '.ice-trace-scroll')):
                    result['checks'][mode+'-'+name] = exercise(ui, display, selector)
                    ui.check(1, 'trace')
                    assert app.eval("""Math.abs(document.querySelector('.ice-trace-scroll').clientWidth -
                        document.querySelector('.ice-trace-row svg').getBoundingClientRect().width) <= 1""")
                result['probes'][mode] = probe_samples(app)
                ui.check(1, 'trace')
    result['status'] = 'PASS'
    write(a.out/'summary.json', result)
    print('Native chain scrolling and numeric regression PASS', len(result['checks']))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    run(parser.parse_args())
