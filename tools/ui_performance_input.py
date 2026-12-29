"""Local X11, GTK3 and WebKit frame controls. No mock statistics or scoring."""
from argparse import ArgumentParser
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import tempfile
import time

from ui_performance import (Display, FileWatch, ROWS, background_sample, busy_percent, cgroup,
                            cpu_ticks, describe, hover, io_audit, point, prepare, reference,
                            sha, sophy, warm)


def drag_rate(display, rows, ready=None):
    """Look for changes among the seven calibrated selection states at 60 inputs/s."""
    region = (rows[0][0] + 5, rows[0][1] + 2, 22, rows[-1][1] + rows[-1][3] - rows[0][1] - 4)
    hover(display, rows[0])
    display.button(True)
    try:
        states = []
        for row in rows:
            display.move(*point(row))
            time.sleep(.18)
            states.append(display.pixels(region))
        references = [reference(region, current, states[:i] + states[i+1:])
                      for i, current in enumerate(states)]
        display.move(*point(rows[0]))
        time.sleep(.25)
        if ready:
            ready()
        trajectory = (list(range(1, 7)) + list(range(5, -1, -1))) * 10
        start = time.monotonic_ns()
        fired, shown, last = [], [], 0
        while (now := time.monotonic_ns()) - start < 2_000_000_000:
            if len(fired) < len(trajectory) and now - start >= len(fired)*1e9/60:
                display.move(*point(rows[trajectory[len(fired)]]))
                fired.append(round((now - start)*1e-6, 3))
            sample = display.pixels(region)
            for index, (_, value, margin) in enumerate(references):
                if (sample ^ value).bit_count() <= margin:
                    if index != last:
                        shown.append([index, round((time.monotonic_ns() - start)*1e-6, 3)])
                        last = index
                    break
            time.sleep(.001)
        duration = (time.monotonic_ns() - start) * 1e-9
        time.sleep(.22)
    finally:
        display.button(False)
    assert len(fired) == 120
    return dict(begin=start, end=start+int(duration*1e9), motions=fired, states=shown,
                duration_s=round(duration, 3), changes_s=round(len(shown)/duration, 2))


def baseline(display, report):
    rows = [(140, 260+j*24, 260, 24) for j in range(7)]
    area = (149, 263, 24, 7*24-6)
    targets = {}
    for i in (0, *ROWS):
        hover(display, rows[i])
        display.click()
        time.sleep(.2)
        targets[i] = display.pixels(area)
    references = {row: reference(area, current, [v for j,v in targets.items() if j!=row])
                  for row,current in targets.items()}
    starts, values = [], []
    for i in ROWS*5:
        hover(display, rows[i])
        t = display.click()
        starts.append(t)
        latency,_ = display.until(t,{'visible_ms':[references[i]]})
        values.append(latency['visible_ms'])
    report.update(visible_ms=values, timing=describe(values), drag=drag_rate(display, rows))
    return starts


def control(mode, display, root, report):
    temp = (root / mode).resolve()
    temp.mkdir(mode=0o700)
    env = dict(os.environ, HOME=str(temp), XDG_RUNTIME_DIR=str(temp),
               XDG_CACHE_HOME=str(temp/'cache'), XDG_CONFIG_HOME=str(temp/'config'),
               XDG_DATA_HOME=str(temp/'data'), NO_AT_BRIDGE='1')
    for key in ('GDK_SCALE','GTK_THEME','WEBKIT_DISABLE_COMPOSITING_MODE','WEBKIT_FORCE_COMPOSITING_MODE'):
        env.pop(key,None)
    log = temp/'out'
    with log.open('xb') as out, (temp/'err').open('xb') as err:
        with sp.Popen([sys.executable, '-u', 'tools/ui_performance_controls.py', mode],
                      stdin=sp.PIPE, stdout=out, stderr=err, env=env, start_new_session=True) as child:
            try:
                deadline = time.monotonic()+12
                while b'ready ' not in log.read_bytes():
                    if child.poll() is not None or time.monotonic() > deadline:
                        raise RuntimeError(mode+' did not start: '+(temp/'err').read_text()[-400:])
                    time.sleep(.05)
                time.sleep(1.2)
                starts = baseline(display, report)
            finally:
                if mode=='x11':
                    child.terminate()
                else:
                    child.stdin.close()
                try:
                    child.wait(timeout=3)
                except sp.TimeoutExpired:
                    child.terminate()
                    child.wait(timeout=3)
    events = {}
    for line in log.read_text().splitlines():
        label, num = line.split()
        if label in ('ready','policy','down','paint'):
            events.setdefault(label,[]).append(int(num))
    if 'down' in events:
        assert len(events['down']) == 5+20+1
        response = [(b-a)*1e-6 for a,b in zip(starts, events['down'][5:-1],strict=True)]
        report['dispatch_ms'] = [round(v,3) for v in response]
        report['dispatch'] = describe(response)
    begin, end = report['drag'].pop('begin'), report['drag'].pop('end')
    if 'paint' in events:
        report['refresh_millihz'] = events['ready'][0]
        frames = [t for t in events['paint'] if begin <= t < end]
        report['drag']['toolkit_frames'] = [round((v-begin)*1e-6,3) for v in frames]
    if 'policy' in events:
        report['policy'] = events['policy'][0]
    print(mode, report.get('dispatch'), report['timing'], report['drag']['changes_s'],
          'toolkit',len(report['drag'].get('toolkit_frames',[])), 'refresh',report.get('refresh_millihz'))


def clock(app):
    """Align coarse browser time to the host clock, using the shortest round trip."""
    samples=[]
    for _ in range(5):
        a=time.monotonic_ns()*1e-6
        ts=app.eval('performance.now()')
        b=time.monotonic_ns()*1e-6
        samples.append((b-a, (a+b)*.5-ts))
    return min(samples)


def install(app):
    app.js("""
        const t = () => performance.now();
        window.inputTiming = {record:false};
        const state=window.inputTiming;
        document.addEventListener('pointerdown', e=>{
            if (!state.record||!e.target.closest('#parameterList .sp-param')) return;
            const event = state.last = {down:t(), trusted:e.isTrusted};
            requestAnimationFrame(()=>{
               event.firstFrame=t();
               requestAnimationFrame(()=>{event.secondFrame=t()})
            });
        },true);
        document.addEventListener('pointerup', e=>{
            if(state.record&&state.last) state.last.up=t();
        },true);
        document.addEventListener('pointermove', e=>{
            if(state.motion&&e.buttons===1) state.motion.input.push(t());
        },{capture:true,passive:true});
        const observer=new MutationObserver(changes=>{
            if(!changes.some(c=>c.target.classList.contains('sp-param')))return;
            if(state.motion) state.motion.selected.push(t());
            if(state.record&&state.last&&state.last.selected==null) state.last.selected=t();
        });
        observer.observe(document.body,{
            attributes:true,subtree:true,attributeFilter:['aria-selected']
        });
    """)


def application(args,display,root,report):
    args.app,args.burn='after',740
    files,names,report['input']=prepare(root,'raw',args.burn)
    with sophy(root,files,names,args) as ui,FileWatch(files) as watch:
        report['client']=ui.report()
        app=ui.app
        install(app)
        app.js("""
           const frames=window.inputTiming.frames=[];
           const tick=()=>{frames.push(performance.now()); if(frames.length<61)requestAnimationFrame(tick)};
           requestAnimationFrame(tick)
        """)
        app.wait("window.inputTiming.frames.length===61",8)
        idle=app.eval('window.inputTiming.frames')
        report['idle_frames_ms']=[round(b-a,3) for a,b in zip(idle,idle[1:])]
        for page in ('estimates','trace'):
            if page=='trace':
                hover(display,ui.switch(page))
                display.click()
                time.sleep(.9)
            targets=warm(display,ui,page,.85)
            page_result=report[page]={}
            app.js('window.inputTiming.record=true')
            for hold in (False,True):
                events=[]
                watch.opens()
                for row in ROWS*5:
                    hover(display,ui.rows()[row])
                    before,offset=clock(app)
                    if hold:
                        start=time.monotonic_ns()
                        display.button(True)
                        try:
                            timing,_=display.until(start,{'highlight_ms':targets[row]['highlight_ms']})
                            while time.monotonic_ns()-start<160_000_000:
                                time.sleep(.002)
                        finally:
                            display.button(False)
                        timing.update(display.until(start,{'result_ms':targets[row]['result_ms']})[0])
                    else:
                        start=display.click()
                        timing,_=display.until(start,targets[row])
                    after,shift=clock(app)
                    time.sleep(.055)
                    data=app.eval('window.inputTiming.last')
                    assert data['trusted'] and 'selected' in data and 'up' in data
                    start_ms=start*1e-6-(offset+shift)/2
                    # Coarse JS time can put differences slightly below zero.
                    record=dict(row=row,rtt_ms=max(before,after),clock_delta_ms=shift-offset,
                                dispatch_ms=data['down']-start_ms,
                                down_to_selected_ms=data['selected']-data['down'],
                                selected_to_screen_ms=timing['highlight_ms']-(data['selected']-start_ms),
                                down_to_first_frame_ms=data['firstFrame']-data['down'],
                                down_to_up_ms=data['up']-data['down'],**timing)
                    events.append({k:round(v,3) for k,v in record.items()})
                    ui.check(row,page)
                summary={k:describe([item[k] for item in events]) for k in events[0] if k.endswith('_ms')}
                kind='held' if hold else 'click'
                page_result[kind]=dict(samples=events,summary=summary,opens=watch.opens())
                print(page,kind,{k:v['median'] for k,v in summary.items()})
            app.js('window.inputTiming.record=false')
            def begin():
                app.js('window.inputTiming.motion={input:[],selected:[]}')
                watch.opens()
            gesture=drag_rate(display,ui.rows()[1:8],begin)
            gesture.pop('begin')
            gesture.pop('end')
            events=app.js("const m=window.inputTiming.motion;window.inputTiming.motion=null;return m")
            gesture['pointermoves']=len(events['input'])
            gesture['selection_updates']=len(events['selected'])
            for key,series in events.items():
                gesture[key+'_intervals_ms']=[round(b-a,3) for a,b in zip(series,series[1:])]
            page_result['drag']=gesture
            print(page,'motion',gesture['pointermoves'],gesture['selection_updates'],gesture['changes_s'])
            time.sleep(.8)


def main():
    parser=ArgumentParser(description=__doc__)
    parser.add_argument('--modes',nargs='+',choices=('x11','gtk','2d','auto','app'),required=True)
    for name in ('desktop','cli','out'):
        parser.add_argument('--'+name,type=Path,required=True)
    args=parser.parse_args()
    if not __debug__:
        raise RuntimeError('Assertions must be enabled')
    Path('scratch').mkdir(exist_ok=True)
    assert not os.environ.get('WEBKIT_FORCE_COMPOSITING_MODE')
    assert not os.environ.get('WEBKIT_DISABLE_COMPOSITING_MODE')
    assert args.out.resolve().is_relative_to(Path.cwd()) and not args.out.exists()
    report=dict(start=io_audit.now(),initial_load=os.getloadavg(),cpu_before_pct=background_sample(),
                screen=[1600,1000], window=[1440,900], benchmark_sha256=sha(Path('tools/ui_performance.py')),
                driver=sha(Path(__file__)), controls=sha(Path('tools/ui_performance_controls.py')),windows={})
    ticks=cpu_ticks()
    with tempfile.TemporaryDirectory(dir='scratch',prefix='input-') as name, Display() as display:
        for mode in args.modes:
            item=report['windows'][mode]={}
            item.update(start=io_audit.now())
            if mode=='app':
                application(args, display, Path(name), item)
            else:
                control(mode, display, Path(name), item)
            item['end']=io_audit.now()
    report.update(finished=io_audit.now(), final_load=os.getloadavg(),
                  cpu_during_pct=busy_percent(ticks,cpu_ticks()), cpu_after_pct=background_sample(),
                  memory_peak_bytes=int((cgroup()/'memory.peak').read_text()))
    args.out.parent.mkdir(exist_ok=True,parents=True)
    with args.out.open('x') as out:
        json.dump(report,out,allow_nan=False,indent=2)
        out.write('\n')


if __name__=='__main__':
    main()
