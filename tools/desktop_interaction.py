#!/usr/bin/env python3
"""Native acceptance of the Tracer gestures and a recording of real WebKit.

Run with tools/guard.sh and tools/desktop-test.sh so XTest and x11grab are
confined to a new Xvfb display. All input copies are temporary. The seven
anonymous files preserve the original irregular Delphy state axis.
"""
import argparse
from contextlib import contextmanager
import json
import os
from pathlib import Path
import signal
import subprocess as sp
import tempfile
import time

from desktop_controls import select, navigate, verify_rail, review
from desktop_driver import Native
from desktop_ice import add, check_values, theme
from desktop_real import configure, launch, exact
from desktop_x11 import xdo, find, drop
from pty_matrix import sha, write
from ui_performance import prepare
from ui_performance_x11 import Display, FileWatch, verify_isolation


def wait_chart(app,tab,extra='true'):
    app.wait(f"""document.querySelector('#trace[data-tab={tab}][data-ready=true]') &&
        !document.querySelector('.alert') && ({extra})""",60)


def center(app,selector,fx=.5,fy=.5):
    return app.js("""const el=document.querySelector(arguments[0]);
        if(!el) throw Error("missing target");
        const r=el.getBoundingClientRect();
        const x=Math.floor(r.left+r.width*arguments[1]),y=Math.floor(r.top+r.height*arguments[2]);
        if(!el.contains(document.elementFromPoint(x,y)))throw Error("target obscured "+arguments[0]);
        return [x+screenX,y+screenY]""",selector,fx,fy)


def safe(app):
    assert app.eval(r"""![document.body.innerText,...[...document.querySelectorAll('input,textarea')]
        .filter(x=>x.offsetWidth>0).map(x=>x.value)].some(t=>/\/home\/|\/mnt\/|\/tmp\/|\\Users\\/i.test(t))
        && !document.querySelector('[role=dialog],.alert')"""),'unexpected path or dialog'


@contextmanager
def recording(app,folder,rec):
    verify_isolation()
    x,y,w,h=app.eval('[screenX,screenY,innerWidth,innerHeight]')
    assert w==1440 and h==900 and x>=0 and y>=0 and x+w<=1600 and y+h<=1000
    dest=folder/'tracer-interaction.mp4'
    safe(app)
    with (folder/'recording.log').open('xb') as log:
        cmd=['ffmpeg','-hide_banner','-nostdin','-loglevel','warning','-f','x11grab',
             '-framerate','30','-video_size',f'{w}x{h}','-draw_mouse','1','-i',
             f'{os.environ["DISPLAY"]}+{x},{y}','-an','-c:v','libx264','-threads','2',
             '-preset','veryfast','-crf','16','-pix_fmt','yuv420p','-movflags','+faststart','-n',dest]
        proc=sp.Popen(cmd,stdout=log,stderr=log)
        try:
            time.sleep(.9)
            assert proc.poll() is None,'recorder exited before first frame'
            yield
            time.sleep(.65)
        finally:
            if proc.poll() is None:
                proc.send_signal(signal.SIGINT)
            try:
                proc.wait(timeout=18)
            except sp.TimeoutExpired:
                proc.kill()
                proc.wait()
                raise
    check=json.loads(sp.check_output(['ffprobe','-v','error','-select_streams','v:0',
        '-show_entries','stream=codec_name,width,height,nb_frames,duration,r_frame_rate','-of','json',dest]))['streams'][0]
    assert check['width']==1440 and check['height']==900 and int(check['nb_frames'])>=240
    sp.run(['ffmpeg','-v','error','-xerror','-threads','2','-i',dest,'-f','null','-'],check=True)
    rec['recording']=dict(check,file=dest.name,bytes=dest.stat().st_size,sha256=sha(dest))


def exact_snapshot(app,files,cli,name,removed):
    width=app.eval("document.querySelector('#traces')?.dataset.previewWidth || '4'")
    cmd=[cli,'trace','--workspace','--panel','trace','--preview-width',str(width),
         '--column',name,'--burnin-samples',str(removed)]
    out=sp.run([*cmd,*files],capture_output=True,timeout=45)
    assert out.returncode==0,'CLI preview failed'
    rows=json.loads(out.stdout)
    assert len(rows)==len(files)
    summary=rows[0]['workspace']['summary']
    for key,element in [('mean','mean'),('hpd95','hpd'),('ess','essValue'),('rhat','rhatValue')]:
        exact(app.eval(f"document.querySelector('#{element}').dataset.value"),summary[key])
    if app.eval("!!document.querySelector('#rows td[data-field=retained]')"):
        return check_values(app,rows)
    return 4


def gesture_review(app,args,display,files,names,rec):
    launch(app)
    win=find('Sophy')
    xdo('windowfocus','--sync',win)
    rec['rail']=verify_rail(app)
    display.move(2,2)
    def shot(name):
        display.move(3,3)
        time.sleep(.47)
        safe(app)
        app.shot(name)
        rec['screens'][name]=sha(app.folder/(name+'.png'))
        print('captured',name,flush=True)
    theme(app,'light')
    shot('home')
    add(app,files)
    wait_chart(app,'estimates')
    assert not app.eval("!!document.querySelector('#chart-traces')")
    configure(app,'sophy','samples','740')
    app.wait("document.querySelectorAll('#parameterList .sp-param').length===77 && document.querySelectorAll('#parameterList [data-ess]').length>50",60)
    def row(i):
        return f'#parameterList .sp-param[data-index="{i}"]'
    def selection():
        return app.eval("""Array.from(document.querySelectorAll('#parameterList .sp-param[aria-selected=true]'),
            e=>Number(e.dataset.index))""")
    def chosen(indices):
        app.wait("""JSON.stringify([...document.querySelectorAll('#parameterList .sp-param[aria-selected=true]')]
            .map(e=>Number(e.dataset.index)))===JSON.stringify("""+json.dumps(list(indices))+")")
    def point(selector,fx=.5,fy=.5):
        return center(app,selector,fx,fy)
    def move_to(x,y,secs=.35):
        pos=dict(line.split('=',1) for line in xdo('getmouselocation','--shell').splitlines())
        x0,y0=int(pos['X']),int(pos['Y'])
        motion(x0,y0,x,y,secs)
    def motion(x0,y0,x,y,secs):
        n=max(1,round(secs*60))
        start=time.monotonic()
        for i in range(1,n+1):
            t=i/n
            display.move(round(x0+(x-x0)*t),round(y0+(y-y0)*t))
            time.sleep(max(0,start+t*secs-time.monotonic()))
    def hit(selector,mod=None):
        move_to(*point(selector,.27),secs=.18)
        if mod:xdo('keydown',mod)
        try:
            display.click()
        finally:
            if mod:xdo('keyup',mod)
        time.sleep(.24)
    def tab(name):
        hit('[data-tracer-tab='+name+']')
        wait_chart(app,name)
    def single(i):
        hit(row(i))
        chosen([i])
        app.wait("document.querySelector('#traceHeading').dataset.column==="+json.dumps(names[i]))
    def setfile(i):
        return f'tr[data-trace-file="{i}"] td:first-child button'
    def retained(exps):
        app.wait("""JSON.stringify([...document.querySelectorAll('#rows [data-field=retained]')]
           .map(e=>Number(e.dataset.value)))===JSON.stringify("""+json.dumps(exps)+")",60)
    single(1)
    wait_chart(app,'estimates')
    app.click('#detail')
    retained([1261]*7)
    rec['initial_fields']=exact_snapshot(app,files,args.cli,names[1],740)
    app.click('#detail')
    shot('estimates')
    assert selection()==[1]
    for key in ('statistic','mean','ess','kind'):
        assert app.eval(f"!!document.querySelector('#tracer-field-{key}')")
    with recording(app,app.folder,rec):
        time.sleep(.42)
        x,y=point(row(1),.25)
        _,dest=point(row(4),.25)
        move_to(x,y)
        display.button(True)
        try:
            motion(x,y,x,dest,.85)
            chosen(range(1,5))
            assert not app.eval("!!document.querySelector('#estimateComparison')")
            time.sleep(.25)
        finally:
            display.button(False)
        wait_chart(app,'estimates',"document.querySelectorAll('#estimateComparison tr[data-column]').length===4")
        shot('comparison')
        tab('marginal')
        chosen(range(1,5))
        shot('density')
        tab('joint')
        chosen(range(1,5))
        app.wait("document.querySelectorAll('.tracer-matrix td[data-r]').length===16")
        shot('correlations')
        tab('trace')
        chosen(range(1,5))
        shot('multi-trace')
        single(4)
        wait_chart(app,'trace')
        time.sleep(.75)
        x,y=point(row(4),.23)
        _,dest=point(row(2),.23)
        move_to(x,y)
        display.button(True)
        try:
            motion(x,y,x,dest,.62)
            chosen([2,3,4])
        finally:
            display.button(False)
        wait_chart(app,'trace')
        time.sleep(.5)
        tab('estimates')
        single(1)
        wait_chart(app,'estimates')
        time.sleep(.52)
        hit('nav [data-screen=Combine]')
        app.wait("document.querySelector('[data-tool=Combine]')")
        time.sleep(1.18)
        hit('nav [data-screen=Traces]')
        wait_chart(app,'estimates')
        chosen([1])
        time.sleep(.6)
    rec['drag']={'forward':[1,4],'reverse':[4,2],'deferred_until_release':True}
    print('recording verified',flush=True)
    # Modifier keys and pointer selection operate on the displayed order.
    hit(row(4),'Shift_L')
    chosen([1,2,3,4])
    hit(row(2),'Control_L')
    chosen([1,3,4])
    hit(row(2),'Control_L')
    chosen([1,2,3,4])
    single(1)
    xdo('key','Down')
    chosen([2])
    xdo('key','shift+Down')
    chosen([2,3])
    xdo('key','ctrl+a')
    chosen(range(77))
    wait_chart(app,'estimates',"document.querySelector('#estimateComparison')?.getAttribute('aria-rowcount')==='78'")
    shot('all-parameters')
    rec['keys']=['Shift+click','Control+click','ArrowDown','Shift+ArrowDown','Control+A']
    single(1)
    wait_chart(app,'estimates')
    time.sleep(.1)
    with FileWatch(files) as watch:
        start=point(row(1),.23)
        edge=point('#parameterList',.26,.993)
        move_to(*start,.2)
        watch.opens()
        before=app.eval("document.querySelector('footer').dataset.jobId")
        display.button(True)
        try:
            motion(*start,*edge,.5)
            app.wait("document.querySelector('#parameterList').scrollTop>300")
            assert len(selection())>=15
            rec['edge_scroll_px']=app.eval("document.querySelector('#parameterList').scrollTop")
            assert app.eval("document.querySelector('footer').dataset.jobId")==before
            rec['drag_file_opens']=watch.opens()
            assert rec['drag_file_opens']==0
        finally:
            display.button(False)
    app.wait("document.querySelector('#estimateComparison')")
    xdo('key','Home')
    chosen([0])
    app.wait("document.querySelector('#parameterList').scrollTop===0")
    # A group of adjacent skygrid coordinates exercises long numeric suffixes.
    app.type('#find','skygrid.logPopSize')
    app.wait("document.querySelectorAll('#parameterList .sp-param').length>6")
    assert app.eval("document.querySelectorAll('#parameterList .tracer-name > span:last-child').length>6")
    hit(row(0))
    hit(row(5),'Shift_L')
    chosen(range(6))
    wait_chart(app,'estimates',"document.querySelectorAll('#estimateComparison tr[data-column]').length===6")
    shot('skygrid')
    tab('marginal')
    shot('skygrid-kde')
    for kind in ('histogram','violin','box','density'):
        select(app,'[aria-label=Display]',kind)
        wait_chart(app,'marginal',"document.querySelector('.tracer-panel[data-panel="+('kde' if kind=='density' else kind)+"]')")
        shot('skygrid-'+kind)
    hit(row(0))
    hit(row(1),'Control_L')
    chosen([0,1])
    tab('joint')
    wait_chart(app,'joint',"document.querySelector('.tracer-panel canvas')")
    shot('joint')
    tab('estimates')
    hit(row(0))
    wait_chart(app,'estimates',"document.querySelector('#mean')")
    xdo('key','ctrl+a')
    count=app.eval("document.querySelectorAll('#parameterList .sp-param').length")
    assert count==len(selection()) and count<77
    rec['filtered_selection_count']=count
    hit(row(0))
    app.click('[aria-label="Clear search"]')
    app.wait("document.querySelectorAll('#parameterList .sp-param').length===77")
    app.click('#filter')
    app.type('[aria-label="ESS threshold"]','200')
    app.wait("""[...document.querySelectorAll('#parameterList .sp-param')].every(row=>
          !!row.querySelector('[data-ess]') && Number(row.querySelector('[data-ess]').dataset.ess)<200)""")
    rec['low_ess_count']=app.eval("document.querySelectorAll('#parameterList .sp-param').length")
    app.click('#filter')
    app.click('[aria-label="Sort by Mean"]')
    values=app.eval("Array.from(document.querySelectorAll('#parameterList [data-mean]'),el=>Number(el.dataset.mean))")
    assert sorted(values)==values and len(values)>=70
    app.click('[aria-label="Sort by Mean"]')
    assert app.eval("Array.from(document.querySelectorAll('#parameterList [data-mean]'),el=>Number(el.dataset.mean))")==values[::-1]
    app.click('[aria-label="Sort by Mean"]')
    assert app.eval("Array.from(document.querySelectorAll('#parameterList .sp-param'),el=>el.dataset.column)")==names
    app.js("document.querySelector('#parameterList').scrollTop=0")
    for split in ['files','params','statistic','mean','ess','kind']:
        selector=f'[data-tracer-split={split}]'
        before=app.eval("Number(document.querySelector(arguments[0]).getAttribute('aria-valuenow'))",selector)
        app.js("document.querySelector(arguments[0]).focus()",selector)
        xdo('key','Down' if split=='files' else 'Right')
        app.wait(f"Number(document.querySelector('{selector}').getAttribute('aria-valuenow'))>{before}")
        xdo('key','Return')
        app.wait(f"Number(document.querySelector('{selector}').getAttribute('aria-valuenow'))==={before}")
    rec['adjustable_columns']=4
    single(1)
    tab('trace')
    retained([1261]*7)
    rec['trace_fields']=exact_snapshot(app,files,args.cli,names[1],740)
    shot('trace')
    theme(app,'dark')
    shot('trace-dark')
    select(app,'select[aria-label="Chain layout"]','overlay')
    app.wait("document.querySelector('.ice-trace-row[data-overlay=true]')")
    start=point('.ice-trace-row',.27)
    end=point('.ice-trace-row',.78)
    display.move(*start)
    display.button(True)
    try: motion(*start,*end,.44)
    finally:display.button(False)
    wait_chart(app,'trace',"document.querySelector('[aria-label=\"Reset zoom\"]')")
    retained([1261]*7)
    rec['zoom_fields']=exact_snapshot(app,files,args.cli,names[1],740)
    shot('trace-overlay')
    app.click('[aria-label="Reset zoom"]')
    select(app,'select[aria-label="Chain layout"]','rows')
    wait_chart(app,'trace',"document.querySelector('.ice-trace-row[data-overlay=false]')")
    hit(setfile(1))
    retained([1261])
    hit(setfile(2),'Control_L')
    retained([1261]*2)
    app.click('.tracer-combined button')
    retained([1261]*7)
    app.click('button[aria-label="Edit burn-in for chain 2"]')
    select(app,'[aria-label="Chain 2 burn-in unit"]','samples')
    app.type('[aria-label="Chain 2 burn-in"]','560')
    app.click('[aria-label="Apply burn-in"]')
    retained([1261,1441]+[1261]*5)
    rec['overrides']=[1261,1441]+[1261]*5
    app.click('button[aria-label="Edit burn-in for chain 2"]')
    select(app,'[aria-label="Chain 2 burn-in unit"]','')
    app.click('[aria-label="Apply burn-in"]')
    retained([1261]*7)
    tab('estimates')
    shot('estimates-dark')
    theme(app,'light')
    app.js("document.querySelector('#parameterList').scrollTo(0,402)")
    app.wait("document.querySelector('#parameterList').scrollTop>390")
    pos=app.eval("document.querySelector('#parameterList').scrollTop")
    app.click('[data-tool-toggle=sidebar]')
    app.wait("document.querySelector('nav[data-expanded=true]')")
    shot('expanded-navigation')
    app.click('[data-tool-toggle=sidebar]')
    navigate(app,'Combine')
    app.wait("document.querySelector('table[aria-label=Selection]')",45)
    shot('logcombiner')
    navigate(app,'Traces')
    wait_chart(app,'estimates')
    chosen([1])
    app.wait(f"document.querySelector('#parameterList').scrollTop==={pos}")
    rec['scroll_restored']=pos
    navigate(app,'Estimates')
    app.wait("document.querySelector('td[data-field=column]')",60)
    shot('loganalyzer')
    navigate(app,'Monitor')
    app.wait("document.querySelector('#live strong[data-complete]')?.dataset.complete==='2001'",45)
    shot('monitor')
    navigate(app,'Settings')
    shot('settings')
    navigate(app,'Trees')
    trees=[Path('tests/fixtures/inputs')/n for n in ('part1.trees','part2.trees')]
    drop(*trees)
    review(app,['trees','trees'])
    app.wait("document.querySelector('td[data-field=support]')")
    rec['tree_fixtures']=[sha(p) for p in trees]
    shot('treeannotator')
    app.click('button[aria-label=Advanced]')
    shot('treeannotator-advanced')
    app.click('button[aria-label="Close properties"]')
    navigate(app,'Traces')
    wait_chart(app,'estimates')
    chosen([1])
    rec['restored_fields']=exact_snapshot(app,files,args.cli,names[1],740)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--out',type=Path,required=True)
    args=p.parse_args()
    if not __debug__: p.error('requires assertions')
    verify_isolation()
    args.out.mkdir(parents=True,exist_ok=False)
    rec=dict(status='FAIL',screens={},desktop_sha256=sha(args.desktop),cli_sha256=sha(args.cli),
             driver_sha256=sha(Path(__file__)))
    with tempfile.TemporaryDirectory(dir='scratch') as tmp,Display() as display,Native(args.desktop,args.out) as app:
        files,names,rec['inputs']=prepare(Path(tmp),'raw',740)
        try:
            gesture_review(app,args,display,files,names,rec)
            rec['status']='PASS'
        except BaseException:
            print('failed at',app.eval("[document.querySelector('.sp-app')?.dataset.screenActive,document.querySelector('#trace')?.dataset.tab,document.querySelectorAll('.sp-param[aria-selected=true]').length,!!document.querySelector('.alert')]"))
            try:
                safe(app)
                app.shot('failure')
            except AssertionError:
                pass
            raise
        finally: write(args.out/'summary.json',rec)
    print(rec['status'],len(rec['screens']),'screens and recording',flush=True)


if __name__=='__main__':main()
