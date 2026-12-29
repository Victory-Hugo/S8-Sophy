#!/usr/bin/env python3
"""Isolated pre-fix WebKit diagnostics. Never use overrides as product timings.

After warming the real analytical view, temporarily change the destination
of native pointer capture or CSS in that window only. Bindings and numbers
come from the same release and seven logs as the main comparison. No
events are injected outside the test Xvfb process group.
"""
from argparse import ArgumentParser
from contextlib import closing
from pathlib import Path
import time

from ui_performance import (Display, ROWS, busy_percent, cpu_ticks, describe, hover,
                            measured, sha, warm)
from ui_performance_damage import Damage, EDGE, diagnose, style
from ui_performance_input import drag_rate


# Mirror both foreground fixes proposed for V8 in this temporary V7 WebView.
TAB = ('.sp-app .tracer-tabs [role=tab][aria-selected=true]{box-shadow:none!important;'
       'background:linear-gradient(to top,var(--sp-accent) 0 2px,transparent 2px) var(--sp-control)!important}')
FILE = ('.sp-app .tracer-files-table tr[data-active=true]>td:first-child:not([colspan]){'
        'box-shadow:none!important;'
        'background-image:linear-gradient(to right,var(--sp-accent) 0 2px,transparent 2px)!important}')
STRIPES = EDGE + TAB + FILE
NO_HOVER = '#parameterList .sp-param[aria-selected=false]:hover{background:transparent!important}'
NO_APPEARANCE = '#parameterList .sp-param{-webkit-appearance:none!important;appearance:none!important}'
NO_INK = '#parameterList .sp-param{font-weight:400!important;color:var(--sp-ink)!important}'
NO_OUTLINE = '#parameterList,#parameterList *{outline:none!important}'
NO_SCROLLBAR = ('*{scrollbar-width:none!important;}'
                '*::-webkit-scrollbar{display:none!important;width:0!important;height:0!important}')
NO_EFFECTS = ('*,*::before,*::after{transition:none!important;animation:none!important;filter:none!important;'
              'backdrop-filter:none!important;-webkit-backdrop-filter:none!important;box-shadow:none!important}')
NO_SHADOW = '*,*::before,*::after{box-shadow:none!important}'
NO_GRADIENT = '#parameterList .sp-param[aria-selected=true]{background-image:none!important}'
STATIC_ROWS = ('#parameterList .sp-param{transition:none!important;animation:none!important;'
               'border:none!important;border-radius:0!important;transform:none!important;box-shadow:none!important}')
NO_LISTBOX = '#parameterList{contain:none!important;isolation:auto!important;background:var(--sp-paper)!important}'


def cases():
    yield 'original', '', []
    yield 'edge', STRIPES, []
    yield 'no-focus', STRIPES, ['focus']
    yield 'no-active-ring', STRIPES + NO_OUTLINE, []
    yield 'no-pointer-capture', STRIPES, ['setPointerCapture']
    yield 'no-selecting-flag', STRIPES, ['dataset']
    yield 'no-hover', STRIPES + NO_HOVER, []
    neutral = ('#parameterList .sp-param:active{outline:none!important;box-shadow:none!important;'
               'transform:none!important;filter:none!important;-webkit-tap-highlight-color:transparent!important}')
    yield 'neutral-active', STRIPES + neutral, []
    yield 'no-native-look', STRIPES + NO_APPEARANCE, []
    yield 'button-target', STRIPES + '#parameterList .sp-param *{pointer-events:none!important}', []
    yield 'stable-ink', STRIPES + NO_INK, []
    yield 'flat-selected', STRIPES + NO_GRADIENT, []
    yield 'no-overflow-effects', STRIPES + NO_LISTBOX, []
    yield 'no-scrollbars', STRIPES + NO_SCROLLBAR, []
    yield 'no-shadows', STRIPES + NO_SHADOW, []
    yield 'no-effects', STRIPES + NO_EFFECTS, []
    yield 'no-events', STRIPES, ['dataset', 'focus', 'setPointerCapture']
    plain = STRIPES + NO_APPEARANCE + NO_HOVER + NO_INK + NO_OUTLINE + NO_LISTBOX + NO_GRADIENT
    yield 'plain', plain + STATIC_ROWS, []
    yield 'edge-restored', STRIPES, []


def override(ui, css, flags):
    app = ui.app
    # Release every previous override. Only window-local DOM operations
    # are intercepted. We never replace the computation engine or its data.
    app.js("""
       const host = document.getElementById('parameterList');
       for (const key of ['focus','dataset','setPointerCapture']) {
           if (Object.hasOwn(host,key)) delete host[key];
       }
       const flags = arguments[0];
       for (const key of flags) {
           const value=key==='dataset' ? {...host.dataset} : ()=>{};
           Object.defineProperty(host,key,{value,configurable:true});
       }
       if (flags.includes('focus')) host.blur();
    """, flags)
    style(ui, css)


def layout(app):
    return app.js("""
      const targets=['.sp-app','.sp-work','#trace','#analysis','.sp-params',
                     '.tracer-parameters','#parameterList','.tracer-grid-body',
                     '.sp-board','#traces','#density','#rows','.sp-detail'];
      const boxes = {};
      for (const query of targets) {
        const e = document.querySelector(query);
        if (!e) continue;
        const r=e.getBoundingClientRect();
        boxes[query]=[r.x+screenX,r.y+screenY,r.width,r.height].map(Math.round);
      }
      return boxes;
    """)


def observe(app):
    app.js("""
      if (window.watchPress) {
        window.watchPress.disconnect();
      }
      window.observeHold={};
      window.watchPress=new MutationObserver(changes=>{
         for (const change of changes) {
           let label=change.attributeName ?? change.type;
           const e=change.target;
           label=(e.closest?.('#parameterList')?'list/':'rest/')+label;
           window.observeHold[label] = (window.observeHold[label] || 0)+1;
         }
      });
      window.watchPress.observe(document.body,{attributes:true,childList:true,subtree:true});
    """)


def capture_at(ui, destination):
    ui.app.js("""
      const list=document.getElementById('parameterList'), destination=arguments[0];
      if (!window.hostProbe) {
        window.hostProbe={};
        const probe=window.hostProbe;
        list.addEventListener("pointerdown",e=>{
            probe.origin=e.target; probe.row=e.target.closest('.sp-param');
        },true);
        list.addEventListener("gotpointercapture",e=>{
           probe.got=e.target===probe.origin?'origin':e.target===probe.row?'row':e.target===list?'list':'other';
        },true);
        list.addEventListener("pointerup",e=>{
           const out=probe.last={got:probe.got??'none',source:probe.origin.tagName,up:e.isTrusted,t:performance.now(),changes:0};
           probe.got=null;
           requestAnimationFrame(()=>{
             out.raf1=performance.now()-out.t;
             requestAnimationFrame(()=>{out.raf2=performance.now()-out.t});
           });
        },true);
        new MutationObserver(changes=>{
          if (!probe.last) return;
          for (const c of changes) {
            if (!c.target.closest?.('#parameterList')) probe.last.changes++;
          }
        }).observe(document.body,{attributes:true,childList:true,subtree:true,characterData:true});
      }
      if(destination==='list') return;
      Object.defineProperty(list,'setPointerCapture',{configurable:true,value(id){
        if (destination==='none') return;
        const to=window.hostProbe[destination];
        to.setPointerCapture(id);
        if(!to.hasPointerCapture(id)) throw Error('no capture');
      }});
    """, destination)


def transfer_to_list(ui, dest):
    ui.app.js("""
        const node = document.getElementById('parameterList');
        const destination = arguments[0];
        if (!window.transfer) {
           const probe=window.transfer={};
           const take = node.setPointerCapture.bind(node);
           node.addEventListener('pointerdown',e=>{
             probe.down=e.clientY; probe.id=e.pointerId; probe.transferred=false;
             probe.origin=e.target; probe.row=e.target.closest('.sp-param');
             probe.events=[];
           },true);
           node.addEventListener('pointermove',e=>{
             if(!e.buttons || probe.transferred || e.pointerId!==probe.id ||
                Math.abs(e.clientY-probe.down)<2 || probe.destination==='list') return;
             probe.transferred=true;
             take(probe.id);
             probe.events.push(['transferred',node.hasPointerCapture(probe.id)]);
           },true);
           for (const type of ['gotpointercapture','lostpointercapture']) {
             node.addEventListener(type,e=>{
               const holding = node.hasPointerCapture(e.pointerId);
               const which = e.target===node?'list':e.target===probe.origin?'origin':'row';
               probe.events.push([type,which,holding]);
               if (type==='lostpointercapture' && e.target!==node && holding) {
                 e.stopPropagation();
               }
             });
           }
           probe.take=take;
        }
        window.transfer.destination=destination;
        Object.defineProperty(node,'setPointerCapture',{configurable:true,value(id){
           const probe=window.transfer;
           if(probe.destination==='list') probe.take(id);
           else if(probe.destination!=='none') probe[probe.destination].setPointerCapture(id);
        }})
    """, dest)


def press_trials(ui, display, damage, watch, page, repeats):
    app = ui.app
    time.sleep(.4)
    targets = warm(display, ui, page, .28)
    positions = ui.rows()
    geometry = layout(app)
    watch.opens()
    events = []
    for row in ROWS * repeats:
        damage.drain()
        hover(display, positions[row])
        hovering = damage.drain()
        observe(app)
        damage.drain()
        start = time.monotonic_ns()
        display.button(True)
        try:
            timing, _ = display.until(start, {'press_ms': targets[row]['highlight_ms']})
            time.sleep(.054)
            down = damage.drain()
            log = app.js("""
              const host=document.getElementById('parameterList');
              const row=host.querySelector('[aria-selected=true]');
              const css=getComputedStyle(row);
              const fields=['boxShadow','fontWeight','appearance','backgroundColor','color'];
              const summary={};
              for (const key of fields) summary[key]=css[key];
              summary.backgroundImage=css.backgroundImage!=='none';
              return {attributes:window.observeHold,focus:host===document.activeElement,
                  row:parseInt(row.dataset.index),applied:host.hasAttribute('data-selecting'),
                  hovered:row.matches(':hover'),active:row.matches(':active'),
                  activeHost:host.matches(':active'),
                  oldTitle:row.dataset.column!==document.querySelector('#traceHeading').dataset.column,
                  style:summary};
            """)
            assert log['oldTitle'] and log['row'] == row, 'selection must precede analysis'
            assert watch.opens() == 0
        finally:
            released = time.monotonic_ns()
            display.button(False)
        actual, _ = display.until(released, {'release_ms': targets[row]['result_ms']})
        time.sleep(.06)
        up = damage.drain()
        ui.check(row, page)
        assert watch.opens() == 0
        events.append(dict(**timing, **actual, hover=hovering, press=down, release=up, **log))
    result = dict(layout=geometry, events=events)
    for field in ('press_ms', 'release_ms'):
        result[field] = describe([e[field] for e in events])
    for field in ('hover', 'press', 'release'):
        sizes = [max((r[2]*r[3] for r in e[field]), default=0) for e in events]
        result[field+'_area'] = describe(sizes)
    return result


def unchanged(ui, display, damage, watch, page):
    """choose() leaves the analysis unchanged when the same row is clicked."""
    hover(display, ui.rows()[4])
    events = []
    for _ in range(5):
        damage.drain()
        display.button(True)
        try:
            time.sleep(.115)
            down = damage.drain()
        finally:
            release = time.monotonic_ns()
            display.button(False)
        first = None
        while time.monotonic_ns()-release < 115_000_000:
            if damage.pending(display.d):
                first = round((time.monotonic_ns()-release)*1e-6, 3)
                break
            time.sleep(.001)
        until = release + 128_000_000
        time.sleep(max(0, (until-time.monotonic_ns())*1e-9))
        up = damage.drain()
        metrics = ui.app.eval('window.hostProbe.last')
        assert metrics['up']
        del metrics['t']
        ui.check(4, page)
        events.append(dict(**metrics, press=down, release=up, first_damage_ms=first if up else None))
    assert watch.opens() == 0
    return events


def capture_trials(ui, display, damage, watch, page, report):
    override(ui, STRIPES, [])
    time.sleep(.45)
    targets = warm(display, ui, page, .35)
    for dest in ('list', 'origin', 'row', 'none', 'origin', 'list'):
        start = cpu_ticks()
        override(ui, STRIPES, [])
        capture_at(ui, dest)
        item = press_trials(ui, display, damage, watch, page, 1)
        idle = unchanged(ui, display, damage, watch, page)
        fast = []
        for slot in ROWS*2:
            timing, _ = measured(display, ui.rows()[slot], targets[slot], watch)
            ui.check(slot, page)
            fast.append(dict(row=slot, **timing))
        cpu = busy_percent(start, cpu_ticks())
        report['trials'].append(dict(name=dest, cpu=cpu, fast=fast, unchanged=idle, **item))
        print(dest, cpu, item['press_ms'], item['release_ms'])


def staging(ui, display, watch, report):
    """An input delay is prescribed for this diagnostic only, never for scoring."""
    with Display() as capture, closing(Damage(capture)) as damage:
        for page in ('estimates', 'trace'):
            if page == 'trace':
                hover(display, ui.switch('trace'))
                display.click()
                time.sleep(.95)
            override(ui, STRIPES, [])
            capture_at(ui, 'row')
            ui.app.js("""
              if (window.stageProbe) return;
              const s=window.stageProbe={};
              const list=document.querySelector('#parameterList');
              list.addEventListener('pointerdown',e=>{s.down=e.timeStamp; s.now=performance.now();},true);
              list.addEventListener('pointerup',e=>{
                s.time=e.timeStamp-s.down;
                s.delta=performance.now()-s.now;
              },true);
            """)
            time.sleep(.55)
            targets = warm(capture, ui, page, .37)
            rows = ui.rows()
            watch.opens()
            for wait in (0, 4, 8, 12, 16, 24, 36, 55, 0):
                samples = []
                start = cpu_ticks()
                for index in ROWS*2:
                    hover(display, rows[index])
                    damage.drain()
                    started = time.monotonic_ns()
                    display.button(True)
                    # A separate X connection reads from the virtual screen
                    # while XTEST delays button-up on the input connection.
                    assert display._button(display.d, 1, 0, wait)
                    display._flush(display.d)
                    timing, _ = capture.until(started, targets[index])
                    time.sleep(.05)
                    rectangles = damage.drain()
                    ui.check(index, page)
                    elapsed = ui.app.eval('[window.stageProbe.time,window.stageProbe.delta]')
                    samples.append(dict(**timing, rectangles=rectangles, row=index, event_delay=elapsed))
                cpu = busy_percent(start, cpu_ticks())
                assert watch.opens() == 0
                times = {k: describe([s[k] for s in samples]) for k in ('result_ms', 'highlight_ms')}
                report['trials'].append(dict(page=page, scheduled_ms=wait, cpu=cpu, samples=samples, **times))
                print(page, wait, cpu, times['highlight_ms'], times['result_ms'])


def run(args, report, display, ui, watch):
    report.update(diagnostic=sha(Path(__file__)), suite=args.suite, page=args.page)
    if args.suite == 'staging':
        staging(ui, display, watch, report)
    else:
        if args.page == 'trace':
            hover(display, ui.switch('trace'))
            display.click()
            time.sleep(.9)
        if args.suite == 'transfer':
            for dest in ('list', 'origin', 'row', 'none', 'origin', 'list'):
                start = cpu_ticks()
                override(ui, STRIPES, [])
                transfer_to_list(ui, dest)
                time.sleep(.48)
                watch.opens()
                drag = drag_rate(display, ui.rows()[1:8])
                time.sleep(.48)
                events = ui.app.eval('window.transfer.events')
                ui.check(1, args.page)
                opens = watch.opens()
                cpu = busy_percent(start, cpu_ticks())
                report['trials'].append(dict(name=dest, cpu=cpu, opens=opens, drag=drag, capture=events))
                print(dest, cpu, drag['changes_s'], events)
        else:
            with closing(Damage(display)) as damage:
                if args.suite == 'capture':
                    capture_trials(ui, display, damage, watch, args.page, report)
                else:
                    for name, css, flags in cases():
                        start = cpu_ticks()
                        override(ui, css, flags)
                        item = press_trials(ui, display, damage, watch, args.page, 2)
                        cpu = busy_percent(start, cpu_ticks())
                        report['trials'].append(dict(name=name, cpu=cpu, **item))
                        print(name, cpu, item['press_ms'], item['press_area'])
    override(ui, '', [])


if __name__ == '__main__':
    parser = ArgumentParser(description=__doc__)
    for key in ('desktop', 'cli', 'out'):
        parser.add_argument('--'+key, type=Path, required=True)
    parser.add_argument('--page', choices=('estimates', 'trace'), default='estimates')
    parser.add_argument('--suite', choices=('focus', 'capture', 'transfer', 'staging'), required=True)
    diagnose(parser.parse_args(), run)
