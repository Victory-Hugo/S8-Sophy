#!/usr/bin/env python3
"""Use a real PTY and parse terminal cells. A write or escape sequence alone is not success."""
import sys, os, select, json, time, tempfile, math, tty, termios, pty, subprocess, threading, struct, fcntl, statistics, signal, re
from pathlib import Path
sys.path.insert(0,'.local/python')
import pyte

exe=sys.argv[1] if len(sys.argv)>1 else "target/release/sophy"
cols,rows=118,32
def resize(fd,w,h):
    fcntl.ioctl(fd,termios.TIOCSWINSZ,struct.pack("HHHH",h,w,0,0))
def add(stream,i,chain):
    stream.write(f'{i*1000}\t{math.sin(i*.01+chain):.12f}\n')
def run(root):
    m,s=pty.openpty()
    resize(s,cols,rows)
    saved=termios.tcgetattr(s)
    screen=pyte.Screen(cols,rows)
    parser=pyte.ByteStream(screen)
    logs=[root/f'{i}.log' for i in range(3)]
    count=4096
    snap=root/'replay.json'
    for j,p in enumerate(logs):
        with p.open('w') as h:
            h.write('Sample\tx\n')
            for i in range(count):add(h,i,j)
    cmd=[exe,'tui','--action','monitor','--color','always','--column','x','--save-config',snap,*logs]
    p=subprocess.Popen(cmd,stdin=s,stdout=s,stderr=s,env=dict(os.environ,TERM="xterm-256color"))
    def text():return '\n'.join(screen.display)
    def until(needle,timeout=5):
        deadline=time.perf_counter()+timeout
        while time.perf_counter()<deadline:
            if needle in text():return
            if select.select([m],[],[],.05)[0]:
                parser.feed(os.read(m,65536))
        raise AssertionError((needle,text()))
    def key(k,needle):
        start=time.perf_counter()
        os.write(m,k)
        until(needle)
        return (time.perf_counter()-start)*1000
    end=threading.Event()
    written=[count]
    def writer():
        while not end.wait(.01):
            for j,path in enumerate(logs):
                with path.open('a') as f:add(f,written[0],j)
            written[0]+=1
    t=threading.Thread(target=writer)
    try:
        until('Watching')
        until('4096')
        times=[]
        t.start()
        key(b'\t','› inputs')
        for i in range(120):
            forward=i%2==0
            times.append(key(b'\x1b[B' if forward else b'\x1b[A','› column' if forward else '› inputs'))
            time.sleep(.02)
        assert 'frame 1 ·' not in text(),text()
        live=re.search(r'frame (\d+) · (\d+\.\d+) ms',text())
        assert live and int(live[1])>=2,text()
        resize(s,48,16)
        screen.resize(lines=16,columns=48)
        os.kill(p.pid,signal.SIGWINCH)
        until('task   Tab settings')
        until('› inputs')
        resize(s,cols,rows)
        screen.resize(lines=rows,columns=cols)
        os.kill(p.pid,signal.SIGWINCH)
        until('› inputs')
        key(b'\t','Results')
        key(b'p','View paused')
        key(b'+','trace · 2×')
        key(b'+','trace · 4×')
        key(b'-','trace · 2×')
        key(b'-','trace · 1×')
        key(b'?','WORKSPACE')
        until('Find in results')
        key(b'!','Replay · POSIX shell')
        until('sophy monitor')
        key(b'!','Results ·')
        key(b't','Output · byte')
        key(b't','Results ·')
        key(b'p','Watching')
        key(b'B','burnin ›')
        key(b'\x15samples:7\r','burn samples:7')
        key(b'\r','Watching')
        until('7000')
        key(b'p','View paused')
        key(b'e','--config')
        saved_request=json.loads(snap.read_text())
        assert saved_request['burnin']=={'samples':7}
        assert len(saved_request['options']['cutoffs'])>10
        end.set()
        t.join()
        offline=json.loads(subprocess.check_output([exe,'monitor','--config',snap]))
        for j,c in enumerate(offline['chains']):
            prefix=logs[j].read_bytes()[:offline['cutoffs'][j]['log']['bytes']]
            assert len(prefix.splitlines())-1==c['complete']
            assert c['retained']==c['complete']-7 and c['first']==7000
        # Force every file past the displayed boundary. Editing just a destination
        # cannot invalidate a paused selection or implicitly jump to a newer frame.
        for j,file in enumerate(logs):
            with file.open('a') as f:
                add(f,written[0],j)
        selected=root/'displayed.jsonl'
        key(b'o','output ›')
        key(str(selected).encode()+b'\r','Destination')
        key(b'x','Exported ·')
        exported=json.loads(selected.read_text())
        assert exported['parameters']==offline['parameters']
        assert exported['cutoffs']==offline['cutoffs']
        assert all(logs[j].stat().st_size>v['log']['bytes'] for j,v in enumerate(exported['cutoffs']))
        key(b'r','Watching')
        key(b'\x1b','Cancelled')
        os.write(m,b'q')
        p.wait(timeout=5)
        assert p.returncode==0
        assert termios.tcgetattr(s)==saved,'terminal attributes not restored'
        result=dict(terminal=[cols,rows],n=len(times),initial_rows_per_chain=count,chains=len(logs),appended=written[0]-count,
           median_ms=statistics.median(times),p95_ms=sorted(times)[math.ceil(len(times)*.95)-1],worst_ms=max(times),
           frames=int(live[1]),last_compute_ms=float(live[2]),ssh_overhead=None,samples_ms=times,
           resize=True,zoom=[2,4,2,1],help=True,command=True,raw_toggle=True,restored=True,cutoff_replay=True,paused_file_export=True)
        print(json.dumps(result),flush=True)
        assert result['p95_ms']<=100
    finally:
        end.set()
        if t.is_alive():t.join()
        if p.poll() is None:
            p.terminate()
            p.wait()
        os.close(m)
        os.close(s)
if __name__=='__main__':
    with tempfile.TemporaryDirectory(dir="scratch") as d:run(Path(d))
