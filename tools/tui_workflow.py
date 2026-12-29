#!/usr/bin/env python3
"""Read terminal cells after real mouse, keyboard, resize and paste events."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import select
import signal
import struct
import subprocess as sp
import tempfile
import termios
import time

from pty_matrix import Terminal, sha, write
from ui_performance import prepare

UP=b'\x1b[A'
DOWN=b'\x1b[B'
LEFT=b'\x1b[D'
RIGHT=b'\x1b[C'
ESC=b'\x1b'
ENTER=b'\r'
SHIFT_DOWN=b'\x1b[1;2B'
SHIFT_UP=b'\x1b[1;2A'
F1,F2,F3,F4=[b'\x1bO'+bytes([s]) for s in range(80,84)]


def paste(s):return b'\x1b[200~'+s.encode()+b'\x1b[201~'


def mouse(x,y,button=0,release=False):
    return f'\x1b[<{button};{x+1};{y+1}{"m" if release else "M"}'.encode()


class Cells(Terminal):
    def step(self,keys,*tokens,omit=(),timeout=9,settle=.065):
        start=time.monotonic()
        if keys:os.write(self.master,keys)
        last=start
        got=False
        target=0
        while time.monotonic()-start<timeout:
            if select.select([self.master],[],[],.012)[0]:
                chunk=os.read(self.master,65536)
                self.raw.extend(chunk)
                self.parser.feed(chunk)
                got=True
                last=time.monotonic()
            now=time.monotonic()
            text='\n'.join(row.rstrip() for row in self.screen.display)
            if (got or not keys) and all(s in text for s in tokens) and all(s not in text for s in omit):
                if not target:target=(now-start)*1000
                if now-last>=settle:
                    frame=self.folder/f'cells-{len(self.events):03}.txt'
                    frame.write_text(text+'\n')
                    self.events.append(dict(keys=keys.decode(errors='replace'),visible=tokens,absent=omit,frame=frame.name,
                                            first_match_ms=target,sha256=sha(frame)))
                    return text
            if self.p.poll() is not None:break
        (self.folder/'unexpected.txt').write_text(text+'\n')
        raise AssertionError((keys,tokens,omit))
    def resize(self,w,h):
        fcntl.ioctl(self.slave,termios.TIOCSWINSZ,struct.pack("HHHH",h,w,0,0))
        self.screen.resize(lines=h,columns=w)
        os.kill(self.p.pid,signal.SIGWINCH)
    def __exit__(self,*args):
        self.exit_key=b'\x03'
        super().__exit__(*args)


def check(exe,out):
    report={}
    out.mkdir(parents=True,exist_ok=False)
    def session(case,args):
        folder=out/case
        folder.mkdir()
        record=report[case]={}
        return Cells([exe,'tui','--color','always',*args],folder,record)
    with tempfile.TemporaryDirectory(dir='scratch') as d:
        root=Path(d).resolve().relative_to(Path.cwd())
        paths,names,info=prepare(root,'raw',740)
        report['inputs']=info
        short=[str(path) for path in paths[:2]]
        monitor=root/'watch.json'
        replay=root/'watch-replay.json'
        with session('monitor',['--action','monitor','--save-config',replay,short[0]]) as t:
            t.step(b'','Watching','77 parameters','Single chain',names[0],names[1])
            t.step(b'v','Choose parameters','All columns','[*]',names[0])
            t.step(ENTER,'Watching','77 parameters',omit=['Choose parameters'])
            t.step(DOWN,names[1]+' · trace')
            t.step(b'\t','› inputs','Enter to choose')
            t.step(DOWN,'› column','All numeric columns')
            t.step(ENTER,'Choose parameters','All columns',names[1])
            t.step(b'/'+names[1].encode()+ENTER,names[1],omit=[names[0]])
            t.step(b' ','1 selected','[x]')
            t.step(ENTER,'Watching',names[1]+' · trace','1 parameter')
            t.step(b'A','77 parameters',names[0])
            t.step(b'\t','› column','All numeric columns')
            t.step(UP+ENTER,'Choose files','chain-1.log','chain-2.log','1 selected')
            t.step(DOWN+b' ','2 selected')
            t.step(b'i'+paste(str(paths[2]))+ENTER,'3 selected','Paths added')
            t.step(b'\x1b[3~','2 selected')
            lines=t.step(ENTER,'Watching','2 chains','77 parameters','first active chain','Matched')
            t.step(b'C','Parameters · 77 · chain 1')
            t.step(b'C','Parameters · 77 · chain 2')
            y=next(i for i,line in enumerate(lines.splitlines()) if 'ready' in line)
            x=lines.splitlines()[y].index('ready')
            t.step(mouse(x,y)+mouse(x,y,release=True),'Parameters · 77 · chain 1')
            t.step(mouse(x,y)+mouse(x,y,release=True),'first active chain')
            t.step(b'/'+names[1].encode()+ENTER,'Parameters · 1',names[1]+' · trace')
            t.step(ESC,'Watching','Parameters · 77',omit=['Cancelled'])
            t.step(b'p','View paused')
            t.step(b'!','sophy monitor','--cutoffs')
            t.step(b'!','View paused','77 parameters')
            t.step(b'e','--config')
            saved=json.loads(replay.read_text())
            assert saved['inputs']==short and not saved['columns']
            t.step(b'o'+str(monitor).encode()+ENTER,'Destination')
            t.step(b'x','Exported ·')
            live=json.loads(monitor.read_bytes())
            cli=json.loads(sp.check_output([exe,'monitor','--config',replay]))
            assert len(live['parameters'])==77
            assert live['cutoffs']==cli['cutoffs'] and live['parameters']==cli['parameters']
            t.step(b'x','Error ·','77 parameters')
            t.step(b'r','Watching','77 parameters')
            t.step(ESC,'Cancelled')
        arrays=root/'arrays.json'
        with session('paste',['--action','monitor','--save-config',arrays]) as t:
            t.step(b'','Sophy','Workspace')
            t.step(b'iabc'+LEFT+b'X','abXc')
            t.step(b'\x15'+paste('乙甲.log')+LEFT*5+paste('α'),'乙α甲.log')
            t.step(b'\x15'+paste('\r\n'.join(short)+'\r\n')+ENTER,'2 inputs','Changed ·')
            t.step(ENTER,'Watching','77 parameters','2 chains')
            t.step(b'\t'+ENTER+b'e','inputs ›')
            t.step(b'\x15'+paste(''.join(json.dumps([p]) for p in reversed(short)))+ENTER,
                   '2 inputs','chain-2.log',omit=['trailing characters','inputs ›'])
            t.step(b'e','--config')
            assert json.loads(arrays.read_bytes())['inputs']==short[::-1]
        raw=root/'raw.json'
        with session('rawpaths',['--action','monitor','--save-config',raw]) as t:
            t.step(b'','Workspace')
            t.step(b'i','add ›')
            t.step(short[0].encode()+b'\n','add +1 ›',omit=['Changed ·'])
            t.step(short[1].encode(),'add +1 ›','chain-2.log',omit=['Changed ·'])
            t.step(b'\x15','add ›',omit=['chain-2.log','Changed ·'])
            t.step('\r\n'.join(short).encode()+ENTER,'2 inputs','Changed ·',omit=['add ›','Error ·'])
            assert not raw.exists()
            t.step(ENTER,'Watching','2 chains','77 parameters')
            t.step(b'e','--config')
            req=json.loads(raw.read_bytes())
            assert req['inputs']==short and req['columns']==[]
            report['rawpaths']['ordered_inputs']=req['inputs']
            t.step(b'B\x15samples:740\rp','burn samples:740','View paused','77 parameters','1261')
            t.step(b'p','Watching','77 parameters')
        dest=root/'selected.json'
        svg=root/'figure.svg'
        with session('trace',['--action','trace','--save-config',dest,'--burnin-samples','740',*short]) as t:
            first=t.step(b'','Ready ·','Posterior density','Traces · 77','Statistic','Mean','ESS','Type',names[1])
            t.step(SHIFT_DOWN,'2 marked','2 selected')
            t.step(SHIFT_DOWN,'3 marked')
            t.step(SHIFT_UP,'2 marked')
            t.step(F2,'g density','2 marked','density · 1×')
            t.step(F3,'Joint','joint · 1×','2 marked')
            t.step(SHIFT_DOWN,'3 marked','Correlation','Chain 1/2')
            t.step(b'g','Chain 2/2')
            t.step(SHIFT_UP,'2 marked','joint · 1×')
            t.step(F4,'Burn-in shown','State','2 marked')
            t.step(F1,'2 selected','Posterior summary')
            t.step(ESC,'Posterior density',omit=['2 marked'])
            t.step(b'\x01','77 marked','marked on this page')
            text=t.step(ESC,'Posterior density')
            def point(label):
                y=next(i for i,line in enumerate(text.splitlines()) if label in line and 'Statistic' not in line and i>3)
                return text.splitlines()[y].index(label)+1,y
            a,b=point(names[1]),point(names[4])
            t.step(mouse(*a)+mouse(*b,32),'4 marked','Release to update')
            t.step(mouse(*a,32),'1 marked')
            t.step(mouse(*b,32)+mouse(*b,release=True),'4 marked',omit=['Release to update'])
            t.step(ESC,'Posterior density',omit=['4 marked'])
            t.step(b'/not-in-log'+ENTER,'No matches')
            t.step(ESC,'Posterior density')
            t.step(b'/'+names[1].encode()+ENTER,'Posterior density',names[1])
            t.step(b'3','TreeAnnotator','Workspace')
            t.step(b'2','Posterior density',names[1])
            t.step(F2,'density · 1×')
            t.step(b'g','histogram · 1×')
            t.step(b'g','violin · 1×')
            t.step(b'g','box · 1×','Box · IQR','Lower','Upper')
            t.step(F1,'Posterior density')
            t.resize(59,16)
            t.step(b'','task   Tab settings',names[1])
            t.resize(134,39)
            t.step(b'','Posterior density',names[1])
            t.step(b'X'+str(svg).encode()+ENTER,'Exported ·')
            assert svg.read_bytes().startswith(b'<svg')
            t.step(b'I'+DOWN+b'B','burn-in ›')
            t.step(b'\x15samples:500\r','1 overrides','500 samples','Ready ·')
            t.step(b'e','--config')
            saved=json.loads(dest.read_text())
            assert saved['chain_burnin']=={'2':{'samples':500}}
            assert saved['columns']==[]
        manual=root/'manual.json'
        with session('manual',['--action','trace','--panel','density','--column','x','--save-config',manual,
                                'tests/fixtures/inputs/stats10.log']) as t:
            t.step(b'','Ready ·','density · 1×')
            t.step(RIGHT,'TreeAnnotator')
            t.step(LEFT,'density · 1×')
            t.step(b'e','--config')
            req=json.loads(manual.read_text())
            assert req['columns']==['x'] and req['options']['panel']=='density'
    return report


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    ap.add_argument('--out',type=Path,required=True)
    opt=ap.parse_args()
    report=check(opt.exe,opt.out)
    report.update(status='PASS',exe=sha(opt.exe),driver=sha(Path(__file__)))
    write(opt.out/'summary.json',report)
    print('PASS',sum(len(r.get('events',[])) for r in report.values() if isinstance(r,dict)),'screen checks')


if __name__=='__main__': main()
