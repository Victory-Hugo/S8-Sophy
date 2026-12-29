#!/usr/bin/env python3
"""Check native interaction, cancellation and on-demand pages for a million-row input."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import subprocess as sp
import tempfile
import threading
import time

from desktop_driver import Native, Rejected
from desktop_controls import field, shot
from pty_matrix import sha,write

INTERVAL=.04


def stat(pid):
    b=Path('/proc')/str(pid)
    try:
        v=dict(x.split(':',1) for x in (b/'status').read_text().splitlines())
        if v['State'].strip().startswith('Z'):return None
        return (int(v['PPid']),v['Name'].strip(),int(v.get('VmRSS','0').split()[0]),
                int(v.get('VmHWM','0').split()[0]),(b/'stat').read_text().rsplit(')',1)[-1].split()[19])
    except (OSError,ValueError,KeyError,IndexError):
        return None


class Family:
    """Sample simultaneous RSS for descendants of one driver's isolated app."""
    def __init__(self,app):
        self.app=app
        self.items={}
        self.high={}
        self.finished=threading.Event()
        self.rows=[]
        self.start=time.monotonic()
        self.failure=None
        self.t=threading.Thread(target=self.watch,daemon=True)
        self.t.start()

    def watch(self):
        try:
            while not self.finished.is_set():
                proc={p.name:stat(p.name) for p in Path('/proc').iterdir() if p.name.isdecimal()}
                known={self.app.process.pid}
                current={}
                while True:
                    others={int(pid):r for pid,r in proc.items() if r and r[0] in known and int(pid) not in known}
                    if not others:break
                    known.update(others)
                    current.update(others)
                sizes=Counter()
                for pid,(_,name,size,peak,started) in current.items():
                    self.items[pid]=started
                    sizes[name]+=size
                    self.high[name]=max(self.high.get(name,0),peak)
                self.rows.append([round(time.monotonic()-self.start,4),sum(sizes.values()),dict(sizes)])
                self.finished.wait(INTERVAL)
        except BaseException as e:
            self.failure=e

    def stop(self):
        self.finished.set()
        self.t.join()
        if self.failure:raise self.failure

    def check(self):
        running=[]
        for _ in range(150):
            running=[p for p,t in self.items.items() if (r:=stat(p)) and r[-1]==t]
            if not running:break
            time.sleep(.02)
        assert not running,'desktop children remained after close'
        assert any('sophy-desktop' in k for k in self.high)
        assert any('WebKit' in k for k in self.high)
        return dict(method='simultaneous /proc status VmRSS for driver descendants, including WebKit; shared pages may be counted multiple times',
            interval_s=INTERVAL,samples=len(self.rows),initial_kib=self.rows[0][1],
            peak_kib=max(x[1] for x in self.rows),per_process_hwm_kib=self.high,remaining=len(running))


def check_rejected(app,request,contains):
    try:
        app.rpc(request)
    except Rejected as err:
        assert contains in str(err),str(err)
    else: raise AssertionError('invalid request accepted')


def rpc_checks(app,opt,d,rec):
    path=opt.input.resolve()
    task=dict(action='trace',inputs=[str(path)],burnin={'percent':10},options={'panel':'trace','preview-width':'1200'})
    names=[]
    for offset in range(0,32,7):
        page=app.rpc(dict(op='columns',task=task,offset=offset,limit=7))
        assert len(page['names'])<=7 and page['total']==32 and page['offset']==offset
        names.extend(page['names'])
    with path.open() as f: assert names==f.readline().split()[1:]
    check_rejected(app,dict(op='columns',task=task,limit=1001),'limit')
    rec['headers']={'pages':5,'total':len(names),'names':names}
    start=time.perf_counter()
    old=app.rpc(dict(op='start',mode='preview',task=task))['id']
    stages=[]
    timeline=[]
    while time.perf_counter()-start<3:
        update=app.rpc(dict(op='poll',id=old))
        assert update['status']=='running',update
        if update.get('progress'):
            stages.append(update['progress'])
        if stages and time.perf_counter()-start>.11:break
        time.sleep(.012)
    assert stages,'expected a progress mark before cancellation'
    t=time.perf_counter()
    assert app.rpc(dict(op='cancel',id=old))['cancelled']
    assert app.rpc(dict(op='poll',id=old))['status']=='cancelled'
    rec['cancel_ack_ms']=(time.perf_counter()-t)*1000
    rec['cancelled_progress']=stages
    for i in range(15):
        new=app.rpc(dict(op='start',mode='preview',task=dict(task,columns=[names[i]])))['id']
        assert new>old
        check_rejected(app,dict(op='page',id=old,index=0),'stale')
        check_rejected(app,dict(op='cancel',id=old),'stale')
        timeline.append(new)
        old=new
    rec['superseded']=timeline
    after=time.perf_counter()
    new=app.rpc(dict(op='start',mode='preview',task=task))['id']
    rec['start_ms']=(time.perf_counter()-after)*1000
    polling=[]
    progress=[]
    while time.perf_counter()-after<45:
        t=time.perf_counter()
        reply=app.rpc(dict(op='poll',id=new))
        polling.append((time.perf_counter()-t)*1000)
        if reply.get('progress'): progress.append(reply['progress'])
        if reply['status']!='running':break
        time.sleep(.035)
    assert reply['status']=='ready',reply.get('error')
    rec['all_ready_s']=time.perf_counter()-after
    rec['poll_ms']=polling
    rec['stages']=progress
    assert reply['pages']>1 and reply['bytes']<path.stat().st_size//10
    check_rejected(app,dict(op='page',id=new,index=reply['pages']),'range')
    lengths=[]
    result=[]
    for i in range(reply['pages']):
        page=app.rpc(dict(op='page',id=new,index=i))
        assert page['pages']==reply['pages']
        n=len(json.dumps(page,separators=(',',':')).encode())
        assert n<8<<20
        lengths.append(n)
        assert isinstance(page['data'],list)
        result.extend(page['data'])
    rec['pages']={'count':len(lengths),'rust_bytes':reply['bytes'],'json_bytes':lengths}
    assert [r['column'] for r in result]==names
    for r in result:
        assert r['count']==900000 and r['first_state']==100000000 and r['last_state']==999999000
    f=d/'task.json'
    write(f,task)
    raw=sp.run([opt.cli,'trace','--config',f],capture_output=True,timeout=60,check=True)
    assert result==json.loads(raw.stdout),'paged preview does not reconstruct full CLI results'
    rec['cli_sha256']=hashlib.sha256(raw.stdout).hexdigest()
    rec['all_fields_equal']=True


def interactions(app,opt,rec):
    app.wait('document.body.textContent.includes("Ready")')
    app.button('Enter paths')
    app.wait("document.querySelector('textarea')")
    app.type('textarea[aria-label="File paths"]',opt.input.resolve())
    start=time.perf_counter()
    app.button('Import')
    field(app,'count',900000)
    app.wait("document.querySelector('[data-testid=plot] canvas')")
    rec['selected_ready_s']=time.perf_counter()-start
    measurements=[]
    for i in (20,30,40,10):
        t=time.perf_counter()
        app.type('[data-testid=burn-in]',i)
        field(app,'count',1000000-10000*i)
        measurements.append({'percent':i,'ms':(time.perf_counter()-t)*1000})
    rec['burnin']=measurements
    shot(app,'large')
    app.click('nav [aria-label="Dashboard"]')
    app.wait('document.querySelector("h1").textContent==="Dashboard"')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--input',type=Path,default=Path('benchmarks/raw/v1/log-1000000-0-1.log'))
    opt=p.parse_args()
    assert __debug__
    opt.out.mkdir(parents=True,exist_ok=False)
    report=dict(status='FAIL',input_sha256=sha(opt.input),input_bytes=opt.input.stat().st_size,
                desktop_sha256=sha(opt.desktop),cli_sha256=sha(opt.cli))
    try:
        with tempfile.TemporaryDirectory(dir='scratch') as d, Native(opt.desktop,opt.out) as app:
            report['startup_s']=app.startup_s
            monitor=Family(app)
            try:
                interactions(app,opt,report)
                rpc_checks(app,opt,Path(d),report)
            except BaseException:
                app.shot('failure')
                raise
            finally:
                monitor.stop()
                write(opt.out/'rss.json',monitor.rows)
        report['memory']=monitor.check()
        report['status']='PASS'
    finally:
        write(opt.out/'summary.json',report)
    print(report['status'],report['pages']['count'],'pages',report['memory']['peak_kib'],'KiB',
          'import',report['selected_ready_s'],'s','all',report['all_ready_s'],'s')


if __name__=='__main__': main()
