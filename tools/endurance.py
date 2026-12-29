#!/usr/bin/env python3
"""Linux monitor exercise, private data never used. Compare verified live prefixes to static snapshots."""
import argparse, ctypes, hashlib, json, math, os, queue, random, signal, subprocess, tempfile, threading, time
from pathlib import Path

class AccessWatch:
    """Linux IN_ACCESS verifies no input re-read between independent checks.

    The WSL kernel can omit /proc/PID/io. Watch only the six private inputs.
    Count kernel event batches, not bytes: inotify may coalesce adjacent reads.
    """
    def __init__(self, paths):
        libc = ctypes.CDLL(None, use_errno=True)
        self.fd = libc.inotify_init1(os.O_CLOEXEC | os.O_NONBLOCK)
        if self.fd < 0: raise OSError(ctypes.get_errno(), 'inotify initialization')
        self.ids = {libc.inotify_add_watch(self.fd, os.fsencode(p), 1) for p in paths}
        assert -1 not in self.ids and len(self.ids)==len(paths)
        self.intervals = 0
        self.seconds = 0.
        self.start = None

    def drain(self):
        events = 0
        while True:
            try: batch = os.read(self.fd, 65536)
            except BlockingIOError: return events
            assert len(batch)%16==0 and batch
            for offset in range(0,len(batch),16):
                wd=int.from_bytes(batch[offset:offset+4], 'little', signed=True)
                mask=int.from_bytes(batch[offset+4:offset+8], 'little')
                assert wd in self.ids and mask==1, 'lost access watch or queue overflow'
                events += 1

    def begin(self):
        self.drain()
        self.start=time.monotonic()

    def finish(self):
        seconds=time.monotonic()-self.start
        assert self.drain()==0, 'unexpected file access while idle'
        self.seconds+=seconds
        self.intervals+=1

    def close(self):
        os.close(self.fd)


def measure(pid):
    path=Path('/proc')/str(pid)
    fields=(path/'stat').read_text().split()
    return dict(rss_kib=int(fields[23])*os.sysconf('SC_PAGE_SIZE')//1024,fd=len(list((path/'fd').iterdir())),
        cpu_s=(int(fields[13])+int(fields[14]))/os.sysconf('SC_CLK_TCK'),
        read_chars=int((path/'io').read_text().splitlines()[0].split()[1]) if (path/'io').exists() else None)

def execute(exe,duration,root):
    rand=random.Random(20261229)
    logs=[root/f'{i}.log' for i in range(3)]
    trees=[root/f'{i}.trees' for i in range(3)]
    cols='Sample\tx\tlabel\n'
    for p in logs:p.write_text(cols)
    for p in trees:p.write_text('#NEXUS\nBegin trees;\nTranslate 1 A, 2 B;\n')
    cmd=[exe,'monitor',*logs,'--trees',','.join(map(str,trees)),'--column','x','--common-prefix','--burnin-percent','10','--preview-points','12']
    temp=root/'temp'
    temp.mkdir()
    interval=25 if duration<100 else 250
    q=queue.Queue(16)
    proc=subprocess.Popen([*cmd,'--temp-dir',temp,'--follow','--interval-ms',str(interval)],stdout=subprocess.PIPE)
    def receive():
        for line in proc.stdout: q.put(json.loads(line))
    threading.Thread(target=receive,daemon=True).start()
    t0=time.monotonic()
    def emit(**d):
        print(json.dumps(dict(t=round(time.monotonic()-t0,4),**d),separators=(',',':')),flush=True)
    emit(pid=proc.pid,duration=duration,sha256=hashlib.sha256(Path(exe).read_bytes()).hexdigest(),commit=subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip())
    pending=[b'']*3
    data=[[],[],[]]
    nchecks=0
    last=None
    peak=0
    def drain():
        nonlocal last,peak
        assert proc.poll() is None,'monitor exited early'
        peak=max(peak,q.qsize())
        while not q.empty():
            f=q.get_nowait()
            assert f['generation']==(1 if last is None else last['generation']+1)
            for c in f['chains']:
                idx=c['chain']-1
                if c['status']=='restarted':
                    assert idx==2 and restarted
                    continue
                assert not c['error'],c
                n=c['complete']
                assert n<=len(data[idx]) and c['retained']==n-n//10
                if n:
                    assert c['latest']==(n-1)*1000
                    assert c['first']==n//10*1000
                    assert c['pairing']['matched']==min(c['tree_count'],1+(n-1)//6)
            for rec in next((a['chains'] for a in f['parameters'] if a['column']=='x'),[]):
                i=rec['chain']-1
                n=f['chains'][i]['complete']
                x=data[i][n//10:n]
                assert rec['summary']['count']==len(x)
                assert math.isclose(rec['summary']['mean'],math.fsum(x)/len(x),rel_tol=1e-10,abs_tol=1e-10)
            last=f
    restarted=False
    silence=(.25,.37)
    step=min(4.,duration/100)
    next_check=0
    idle_base=None
    access=None
    try:
        tick=0
        while True:
            now=time.monotonic()-t0
            fraction=now/duration
            drain()
            if last and now>=next_check:
                quiet=.28<fraction<.36 and duration>100
                if quiet:
                    if access is None: access=AccessWatch(logs+trees)
                    elif access.start is not None:access.finish()
                if not restarted:
                    offline=json.loads(subprocess.check_output([*cmd,'--cutoffs',json.dumps(last['cutoffs'])]))
                    assert offline['cutoffs']==last['cutoffs']
                    assert offline['parameters']==last['parameters']
                    nchecks+=1
                stats=measure(proc.pid)
                if quiet:
                    assert access.drain()>0, 'offline control did not read the watched files'
                    access.begin()
                    if idle_base is None:idle_base=(stats,last["generation"])
                    assert stats['read_chars']==idle_base[0]["read_chars"],'rescanned idle file'
                    assert stats['fd']==idle_base[0]["fd"] and last["generation"]==idle_base[1]
                emit(**stats,frames=last['generation'],queue_high=peak,temporary_bytes=sum(x.stat().st_size for x in temp.iterdir()),offline_checks=nchecks,phase='idle' if silence[0]<fraction<silence[1] else 'append')
                next_check=now+min(60,duration/20)
            if fraction>=1:break
            if fraction>=.8 and not restarted:
                restarted=True
                tmp=root/'new'
                tmp.write_text(cols+'0\t0\tR\n')
                tmp.replace(logs[2])
            if not silence[0]<fraction<silence[1]:
                for i,p in enumerate(logs):
                    if (i==2 and restarted) or (i==1 and tick%3==0):continue
                    with p.open('ab') as fp:
                        fp.write(pending[i])
                        pending[i]=b''
                        for _ in range(rand.randint(1,4) if fraction<.5 else 1):
                            j=len(data[i])
                            x=rand.uniform(-10,10)
                            data[i].append(x)
                            line=f'{j*1000}\t{x}\t温度\n'.encode()
                            fp.write(pending[i])
                            k=rand.randint(1,len(line))
                            fp.write(line[:k])
                            pending[i]=line[k:]
                            if j%6==0:
                                tag='x'*140000 if j==6 else str(j)
                                with trees[i].open('ab') as tree:
                                    tree.write(f'tree STATE_{j*1000} = [&R] (1:[&mutations={{"{tag}"}}]1,2:1);\n'.encode())
            tick+=1
            time.sleep(step)
        for i in range(2):
            with logs[i].open('ab') as f:f.write(pending[i]+b'99999999\t1.2e')
            with trees[i].open('ab') as f:f.write(b'tree STATE_99999999 = [&R] (1:1,')
        time.sleep(max(.2,interval*.004))
        drain()
        assert last['chains'][2]['status']=='restarted'
        assert all(last['chains'][i]['complete']==len(data[i]) for i in range(2))
        assert nchecks>=5
        if duration>=7200:
            assert access and access.intervals>=6 and access.seconds>=350
        if access:
            emit(idle_intervals=access.intervals,verified_idle_seconds=access.seconds,unexpected_access=0)
        emit(**measure(proc.pid),frames=last['generation'],offline_checks=nchecks,tail_excluded=True,restart_isolated=True)
    finally:
        if access:access.close()
        if proc.poll() is None:proc.send_signal(signal.SIGINT)
        proc.wait(timeout=10)
    assert proc.returncode==130
    emit(cancel=proc.returncode,completed=True)
if __name__=='__main__':
    ap=argparse.ArgumentParser()
    ap.add_argument('--seconds',type=int,default=7201)
    ap.add_argument('--exe',default='target/release/sophy')
    a=ap.parse_args()
    with tempfile.TemporaryDirectory(dir='scratch') as d: execute(a.exe,a.seconds,Path(d))
