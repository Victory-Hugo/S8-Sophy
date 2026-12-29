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

from desktop_controls import trace_tab, verify_rail
from desktop_driver import Native, Rejected
from desktop_controls import select, shot
from desktop_ice import check_values
from measure import lock
from pty_matrix import sha,write

INTERVAL=.04
ROWS=1_000_000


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
        self.desktop=None
        self.desktop_samples=0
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
                    # A CLI child or another process with a similar comm must
                    # not qualify as the observed desktop. Check the inode
                    # while the process is live, then pin pid and start time.
                    if name==self.app.exe.name[:15] and size>0:
                        if self.desktop is None and (Path('/proc')/str(pid)/'exe').samefile(self.app.exe):
                            self.desktop=(pid,started)
                        if self.desktop==(pid,started):
                            self.desktop_samples+=1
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
        # Linux comm can be truncated to 15 bytes. Allow a frozen, renamed
        # desktop executable while still requiring it among driver descendants.
        assert self.app.exe.name[:15] in self.high
        assert self.desktop is not None and self.desktop_samples>1
        assert any('WebKit' in k for k in self.high)
        return dict(method='simultaneous /proc status VmRSS for driver descendants, including WebKit; shared pages may be counted multiple times',
            interval_s=INTERVAL,samples=len(self.rows),initial_kib=self.rows[0][1],
            desktop_comm=self.app.exe.name[:15],verified_desktop_samples=self.desktop_samples,
            peak_kib=max(x[1] for x in self.rows),per_process_hwm_kib=self.high,remaining=len(running))


def check_rejected(app,request,contains):
    try:
        app.rpc(request)
    except Rejected as err:
        assert contains in str(err),str(err)
    else: raise AssertionError('invalid request accepted')


def header_pages(app,task):
    names=[]
    old=None
    for offset in range(0,32,7):
        request=dict(task=task,offset=offset,limit=7)
        page=app.rpc(dict(op='columns',**request))
        assert len(page['names'])<=7 and page['total']==32 and page['offset']==offset
        assert page['indexes']==list(range(offset,min(offset+7,32)))
        job=app.rpc(dict(op='columns_start',**request))['id']
        if old is not None:
            check_rejected(app,dict(op='columns_poll',id=old),'stale')
            check_rejected(app,dict(op='columns_cancel',id=old),'stale')
        old=job
        end=time.monotonic()+12
        while time.monotonic()<end:
            reply=app.rpc(dict(op='columns_poll',id=job))
            if reply['status']!='running':break
            time.sleep(.02)
        assert reply['status']=='ready' and reply['result']==page
        assert reply['progress']==dict(stage='filter columns',done=32,total=32)
        names.extend(page['names'])
    for op in ('columns','columns_start'):
        check_rejected(app,dict(op=op,task=task,limit=1001),'limit')
    assert app.rpc(dict(op='columns_cancel',id=old))['cancelled']
    assert app.rpc(dict(op='columns_poll',id=old))['status']=='cancelled'
    return names


def rpc_checks(app,opt,d,rec):
    path=opt.input.resolve()
    task=dict(action='trace',inputs=[str(path)],threads=1,burnin={'percent':10},
              options={'panel':'trace','preview-width':'1200'})
    names=header_pages(app,task)
    with path.open() as f: assert names==f.readline().split()[1:]
    rec['headers']={'pages':5,'async_pages':5,'total':len(names),'names':names}
    rec['rpc_threads']=task['threads']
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
    assert [r["ess"] for r in result]==rec["ess_index"],'parameter ESS index differs from full results'
    rec['cli_output_sha256']=hashlib.sha256(raw.stdout).hexdigest()
    rec['all_fields_equal']=True


def ready(app,percent):
    retained=ROWS-ROWS*percent//100
    app.wait(f"""!document.querySelector('[role=dialog]') &&
        document.querySelectorAll('#rows tr').length===1 &&
        document.querySelector('#rows [data-field=retained]')?.dataset.value==='{retained}' &&
        document.querySelector('#traces svg') && document.querySelector('#mean') &&
        !document.querySelector('button[aria-label=Export]').disabled""",45)
    return retained


def pinned_workspace(app,opt,d,rec,parameter):
    target=d/'workspace.json'
    ready(app,10)
    app.click('button[aria-label=Export]')
    app.wait('document.querySelector("[role=dialog] input")')
    app.type('input[aria-label="Primary output"]',target.resolve())
    app.button('Write files')
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("Export complete")',45)
    app.button('Done')
    ready(app,10)
    data=target.read_bytes()
    rows=json.loads(data)
    assert len(rows)==1 and rows[0]['column']==parameter and rows[0]['count']==9*ROWS//10
    view=rows[0]['workspace']
    assert view['first_retained_state']==str(ROWS//10*1000)
    assert view['last_retained_state']==str((ROWS-1)*1000)
    width=view['width']
    cmd=[opt.cli,'trace','--workspace','--threads','1','--column',parameter,'--burnin-percent','10',
         '--panel','trace','--preview-width',str(width),opt.input.resolve()]
    raw=sp.run(cmd,capture_output=True,timeout=60,check=True)
    assert raw.stdout==data,'published workspace differs from the same CLI request'
    fields=check_values(app,rows)
    rec['workspace']=dict(column=parameter,width=width,cli_output_sha256=sha(target),bytes=len(data),
                          fields_checked=fields,retained=rows[0]['count'])


def safe_screen(app):
    text=app.eval("[document.body.innerText,...Array.from(document.querySelectorAll('input,textarea'),x=>x.value)].join('\\n')")
    return not any(marker in text for marker in ("/home/", "/Users/", str(Path.cwd())))


def interactions(app,opt,d,rec):
    rec['phase']='import'
    app.wait('document.body.textContent.includes("Ready")')
    app.do('/window/rect',{'width':1440,'height':900})
    app.wait("innerWidth===1440 && innerHeight===900")
    with opt.input.open() as f: names=f.readline().split()[1:]
    assert len(names)==32
    app.button('Enter paths')
    app.wait("document.querySelector('textarea')")
    app.type('textarea[aria-label="File paths"]',opt.input.resolve())
    start=time.perf_counter()
    app.button('Import')
    app.wait("document.querySelectorAll('.review-file').length===1")
    hint=app.eval("document.querySelector('.review-file .hint').textContent")
    assert app.eval("document.querySelector('.review-file select').value")=='logs'
    assert all(token in hint for token in ('32 parameters','4,096 records inspected','State 0 – 4095000'))
    notes=app.eval("Array.from(document.querySelectorAll('.review-file .inspection-note'),x=>x.textContent)")
    assert any("4096 records" in message for message in notes)
    byte_limit=any("byte limit" in message for message in notes)
    assert byte_limit==(opt.input.stat().st_size>(4<<20))
    rec['inspection']=dict(seconds=time.perf_counter()-start,parameters=32,records=4096,
                           limited=True,byte_limit=byte_limit)
    app.wait("[...document.querySelectorAll('button')].some(b=>b.textContent==='Import files'&&!b.disabled)")
    app.button('Import files')
    rec['phase']='selected trace'
    trace_tab(app)
    ready(app,10)
    rec['selected_ready_s']=time.perf_counter()-start
    assert app.eval("document.querySelector('#traceHeading').dataset.column")==names[0]
    rec['phase']='burn-in'
    measurements=[]
    for i in (20,30,40,10):
        t=time.perf_counter()
        if i in (30,40):
            # The non-preset percentages must traverse the actual inspector.
            if not app.eval("!!document.querySelector('[data-testid=inspector]')"):
                app.click('[aria-label="Toggle properties"]')
            app.wait("document.querySelector('[data-testid=burn-in]')")
            app.type('[data-testid=burn-in]',i)
            app.wait("document.querySelector('[data-testid=burn-in]').value==="+json.dumps(str(i)))
        else:
            if app.eval("!!document.querySelector('[data-testid=inspector]')"):
                app.click('[aria-label="Close properties"]')
                app.wait("!document.querySelector('[data-testid=inspector]')")
            select(app,'#burn',str(i))
        retained=ready(app,i)
        measurements.append({'percent':i,'ms':(time.perf_counter()-t)*1000,'retained':retained})
    rec['burnin']=measurements
    rec['phase']='parameter ESS'
    app.wait("document.querySelectorAll('#parameterList [data-ess]').length===32",45)
    entries=app.eval("Array.from(document.querySelectorAll('#parameterList [data-column]'), b=>[b.dataset.column,b.querySelector('[data-ess]').dataset.ess])")
    assert [k for k,v in entries]==names
    rec['ess_index']=[float(v) for k,v in entries]
    assert safe_screen(app)
    shot(app,'large')
    rec['screen_sha256']=sha(app.folder/'large.png')
    rec['phase']='pinned workspace'
    pinned_workspace(app,opt,d,rec,names[0])
    app.click('.sp-brand[data-screen=Dashboard]')
    app.wait("""document.querySelector('button[aria-label="Browse files"]') && !document.querySelector('#analysis')""")


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--input',type=Path,default=Path('benchmarks/raw/v1/log-1000000-0-1.log'))
    opt=p.parse_args()
    assert __debug__
    if Path(__file__).resolve().parents[1] not in opt.out.resolve().parents or '.sophy' in opt.out.resolve().parts:
        p.error('use a new output directory under this project')
    with lock():
        run(opt)


def run(opt):
    opt.out.mkdir(parents=True,exist_ok=False)
    report=dict(status='FAIL',input_sha256=sha(opt.input),input_bytes=opt.input.stat().st_size,
                desktop_sha256=sha(opt.desktop),cli_sha256=sha(opt.cli),driver_sha256=sha(Path(__file__)),
                phase='startup')
    try:
        with tempfile.TemporaryDirectory(dir='scratch') as d, Native(opt.desktop,opt.out) as app:
            report['startup_s']=app.startup_s
            monitor=Family(app)
            try:
                interactions(app,opt,Path(d),report)
                report['phase']='native RPC'
                rpc_checks(app,opt,Path(d),report)
            except BaseException:
                if safe_screen(app):app.shot('failure')
                raise
            finally:
                monitor.stop()
                write(opt.out/'rss.json',monitor.rows)
        report['phase']='cleanup and integrity'
        report['memory']=monitor.check()
        assert sha(opt.input)==report['input_sha256']
        assert sha(opt.desktop)==report['desktop_sha256'] and sha(opt.cli)==report['cli_sha256']
        report['status']='PASS'
        report['phase']='complete'
    finally:
        write(opt.out/'summary.json',report)
    print(report['status'],report['pages']['count'],'pages',report['memory']['peak_kib'],'KiB',
          'import',report['selected_ready_s'],'s','all',report['all_ready_s'],'s')


if __name__=='__main__': main()
