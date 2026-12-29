#!/usr/bin/env python3
"""Real WebKitGTK + Rust file followers. No simulated IPC or data sources."""
import argparse
import json
import os
from pathlib import Path
import tempfile
import time

from desktop_driver import Native,Rejected
from desktop_ice import add,wait_ready
from desktop_controls import select
from pty_matrix import sha,write


def append(path,data):
    with path.open("ab") as out:
        out.write(data.encode("ascii"))


def channel(n):
    return f'#tasks tr[data-channel="{n}"]'


def latest(app,n):
    app.wait(f'document.querySelector("#live [data-latest]")?.dataset.latest==="{n}"',18)


def dataset(app,n=0):
    return app.eval("({...document.querySelector(arguments[0])?.dataset})",channel(n))


def wait_for(app,n,field,value):
    app.wait('document.querySelector('+json.dumps(channel(n))+')?.dataset.'+field+'==='+json.dumps(str(value)),18)


def current(app,n):
    app.click(channel(n)+' .sp-link')
    wait_for(app,n,'selected','true')


def pin(app,path,label):
    app.button('Add task')
    select(app,'[aria-label="Task source"]','files')
    app.type('[aria-label="Task name"]',label)
    app.type('[aria-label="Task paths"]',path.resolve())
    app.type('[aria-label="Task parameter"]','x')
    app.button('Start monitoring')
    app.wait("!document.querySelector('[role=dialog]')")


def activities(app,n=0):
    recording=dataset(app,n)
    assert recording.get('id') and int(recording['generation'])>0,recording
    count=int(recording['transfer'])
    assert 0<count<1024*1024,count
    return {k:recording[k] for k in ['channel','generation','state','id','transfer']}


def exercise(app,d,record):
    app.wait('document.body.innerText.includes("Ready")')
    a,b=d/'record-a.log',d/'record-b.log'
    a.write_text('state\tx\n' + ''.join(f'{n*10}\t{n%13}\n' for n in range(250)))
    b.write_text('state\tx\n0\t3')
    add(app,[a])
    wait_ready(app,1)
    t=time.monotonic()
    app.click('nav [data-screen=Monitor]')
    latest(app,2490)
    record['first_result_s']=time.monotonic()-t
    record['small_frame']=activities(app)
    assert app.eval('document.querySelector("#live [data-complete]").dataset.complete')=="250"
    assert app.eval('document.querySelector("#live [data-cutoff]").dataset.cutoff')=="2490"
    assert app.eval('document.querySelector("#live [data-metric=rhat] .sp-large").dataset.value')=="Unavailable"
    app.wait('document.querySelector("#live [data-metric=rhat]").textContent.includes("at least two chains")')
    pin(app,b,'Second')
    wait_for(app,2,'state','Waiting for data')
    assert app.eval('document.querySelector("#live [data-complete]").dataset.complete')=="0"
    time.sleep(1.3)
    assert app.eval('document.querySelector("#live [data-complete]").dataset.complete')=="0"
    append(b,'\n')
    latest(app,0)
    assert app.eval('document.querySelector("#live [data-complete]").dataset.complete')=="1"
    record['second_first_row']=activities(app,2)
    wait_for(app,2,'state','No new samples')
    app.click('#live [aria-label="Pause updates"]')
    wait_for(app,2,'state','Paused view')
    append(a,'2500\t11\n')
    append(b,'10\t5\n20\t4\n')
    wait_for(app,0,'generation',2)
    time.sleep(1.2)
    latest(app,0)
    assert dataset(app,2)['generation']==record['second_first_row']['generation']
    current(app,0)
    latest(app,2500)
    current(app,2)
    latest(app,0)
    app.click('#live [aria-label="Resume updates"]')
    latest(app,20)
    record['second_resumed']=activities(app,2)
    assert app.eval('document.querySelector("#live [data-complete]").dataset.complete')=="3"
    assert all(k not in app.eval('document.querySelector("#live").textContent') for k in ['ETA','%'])
    print('Two independent watches, incomplete rows and pause/resume PASS',flush=True)
    # Open while state 20 is displayed. Later input must not advance the export.
    app.click('[aria-label="Export"]')
    app.wait('document.querySelector("[role=dialog] input")')
    append(b,'30\t7\n')
    dest=d/'pinned.json'
    app.type('[aria-label="Primary output"]',dest.resolve())
    time.sleep(1.2)
    app.button('Export snapshot')
    app.wait('!document.querySelector("[role=dialog]")')
    snap=json.loads(dest.read_bytes())
    assert snap['chains'][0]['latest']==20 and snap['chains'][0]['complete']==3
    assert snap['cutoffs'][0]['log']['bytes']==len('state\tx\n0\t3\n10\t5\n20\t4\n')
    record['saved_generation']=record['second_resumed']['generation']
    latest(app,30)
    record['second_after_export']=activities(app,2)
    assert record['second_after_export']['id']!=record['second_resumed']['id']
    # A stale channel ID must no longer be accepted after snapshot publication.
    try:
        app.rpc(dict(op='cancel',channel=2,id=int(record['second_resumed']['id'])))
    except Rejected as e:
        assert "stale job ID" in str(e)
    else:
        raise AssertionError('accepted a stale job ID')
    append(b,"40\t8\n")
    latest(app,40)
    current(app,0)
    app.click('[aria-label="Pause updates"]')
    append(b,'50\t9\n')
    append(a,'2510\t6\n')
    wait_for(app,2,'generation',3)
    latest(app,2500)
    app.click('[aria-label="Resume updates"]')
    latest(app,2510)
    current(app,2)
    current_data=activities(app,2)
    app.click('[aria-label="Stop Second"]')
    app.button('Keep watching')
    assert dataset(app,2)['id']==current_data['id']
    # Restart from replaced, truncated, inaccessible and missing files. Only
    # this watch restarts. Its partner remains in the same generation.
    cases=[]
    other=activities(app)
    for i,mode in enumerate(['truncate','replace','permissions','rotate']):
        old=activities(app,2)
        state=101+i
        new=f'state\tx\n{state}\t{i+1}\n'
        if mode=='truncate':
            b.write_text(new)
        elif mode=='replace':
            staged=d/'staged'
            staged.write_text(new)
            staged.replace(b)
        elif mode=='permissions':
            b.chmod(0)
        else:
            b.rename(d/'rotated')
        try:
            wait_for(app,2,'state','Failed')
            assert app.eval('document.querySelector("[aria-label=Export]").disabled')
            assert app.eval('!!document.querySelector(".live-warning")')
            assert not app.eval('document.querySelector(".sp-history svg")')
        finally:
            if mode=='permissions':
                b.chmod(0o600)
                b.write_text(new)
            elif mode=='rotate':
                b.write_text(new)
        app.button('Reconnect')
        latest(app,state)
        new_data=activities(app,2)
        assert old['id']!=new_data['id'] and new_data['generation']=='1'
        assert app.eval('document.querySelector("[data-complete]").dataset.complete')=='1'
        assert other['id']==dataset(app)['id'] and other['generation']==dataset(app)['generation']
        cases.append(dict(event=mode,new_job=int(new_data['id']),generation=1))
    record['reconnects']=cases
    print('Pinned export, delayed file changes, stale IDs and reconnects PASS',flush=True)
    app.click('[aria-label="Stop Second"]')
    app.button('Stop monitoring')
    app.wait('!document.querySelector("#tasks tr[data-channel=\\"2\\"]")')
    assert app.rpc(dict(op='poll',channel=2,id=int(new_data['id'])))['status']=='cancelled'
    assert b.read_text()==new
    current(app,0)
    append(a,'2520\t7\n')
    latest(app,2520)
    record['cancellations']=[]
    for i in range(20):
        job=activities(app)
        app.click('.sp-brand[data-screen=Dashboard]')
        app.wait("!document.querySelector('#live')")
        old=app.rpc(dict(op='poll',id=int(job['id'])))
        assert old['status']=='cancelled' and old['pages']==0,old['status']
        record['cancellations'].append(int(job['id']))
        app.click('nav [data-screen=Monitor]')
        latest(app,2520)
    assert len(set(record['cancellations']))==20
    assert app.eval('document.querySelectorAll("#tasks tr[data-channel]").length')==1
    print('Twenty returns, no remaining page or worker from previous route PASS',flush=True)
    pin(app,b,'Pinned')
    latest(app,state)
    pinned=activities(app,2)
    # Create a separate project using the keyboard, leave the pinned watch running.
    app.js('document.body.dispatchEvent(new KeyboardEvent("keydown",{key:"n",ctrlKey:true,bubbles:true}))')
    app.wait('document.querySelector("[aria-label=\\"Project name\\"]")')
    app.type('[aria-label="Project name"]','Other project')
    app.button('Create project')
    app.wait('!document.querySelector("[role=dialog]")')
    append(b,'150\t9\n')
    app.click('nav [data-screen=Monitor]')
    latest(app,150)
    assert activities(app,2)['id']==pinned['id']
    assert not dataset(app,0)
    assert app.eval('!document.querySelector("button[aria-label=Export]").disabled')
    pin(app,a,'First')
    latest(app,2520)
    assert activities(app,3)['channel']=='3'
    assert app.eval('document.querySelectorAll("#tasks tr[data-channel]").length')==2
    current(app,2)
    latest(app,150)
    record['project_switch']=True
    record['before_close']=[activities(app,n) for n in [2,3]]
    record['external_files']=[sha(a),sha(b)]


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    args=parser.parse_args()
    assert __debug__ and os.geteuid()!=0
    args.out.mkdir(parents=True,exist_ok=False)
    rec=dict(desktop_sha256=sha(args.desktop),driver_sha256=sha(Path(__file__)),status="FAIL")
    try:
        with tempfile.TemporaryDirectory(dir='scratch') as folder:
            d=Path(folder)
            with Native(args.desktop,args.out) as app:
                rec['startup_s']=app.startup_s
                try:
                    exercise(app,d,rec)
                except Exception:
                    print('tasks',app.eval('[...document.querySelectorAll("#tasks tr")].map(tr=>({...tr.dataset}))'))
                    app.shot('failure')
                    raise
            assert [sha(d/name) for name in ['record-a.log','record-b.log']]==rec['external_files']
            rec['closed_without_writes']=True
            rec['status']='PASS'
            print('Switch projects, two concurrent pinned tasks and close PASS',flush=True)
    finally:
        write(args.out/'summary.json',rec)

if __name__=='__main__':main()
