#!/usr/bin/env python3
"""Validate the Windows build in a real ConPTY from WSL, using anonymized log copies."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import select
import subprocess as sp
import tempfile
import time

from pty_matrix import pyte, write, sha
from ui_performance import prepare


def win(path):
    # Keep all logged paths relative. Both sides start in the same project.
    assert not Path(path).is_absolute()
    return str(path).replace('/', '\\')


class Console:
    def __init__(self, args, dest, out):
        self.parser = pyte.ByteStream(pyte.Screen(134,39))
        self.raw = hashlib.sha256()
        self.out = out
        self.out['events'] = []
        self.view = dest
        self.p = sp.Popen(args, stdin=sp.PIPE, stdout=sp.PIPE, stderr=sp.PIPE)
    def step(self,keys,*expected,absent=()):
        if keys:
            os.write(self.p.stdin.fileno(),keys)
        end=time.monotonic()+12
        changed=False
        frame=''
        while time.monotonic()<end:
            if select.select([self.p.stdout],[],[],.05)[0]:
                data=os.read(self.p.stdout.fileno(),65536)
                if not data:
                    break
                self.raw.update(data)
                self.parser.feed(data)
                changed=True
                continue
            frame='\n'.join(line.rstrip() for line in self.parser.listener.display)
            if changed and all(x in frame for x in expected) and all(x not in frame for x in absent):
                name=f'{len(self.out["events"]):02}.txt'
                (self.view/name).write_text(frame+'\n')
                self.out['events'].append(dict(screen=name,sha256=sha(self.view/name),
                                              keys=keys.hex(),expected=expected,absent=absent))
                return
        (self.view/'unexpected.txt').write_text(frame+'\n')
        raise AssertionError((keys,expected,absent))
    def __enter__(self):return self
    def __exit__(self,ty,*_):
        try:
            data,err=self.p.communicate(b'q' if ty is None else b'\x03',timeout=6)
        except sp.TimeoutExpired:
            self.p.terminate()
            data,err=self.p.communicate(timeout=5)
            raise
        self.raw.update(data)
        self.out.update(exit=self.p.returncode,terminal=self.raw.hexdigest(),
                        stderr=hashlib.sha256(err).hexdigest(),restored=b'\x1b[?1049l' in data)
        if ty is None:
            assert self.p.returncode==0 and not err and self.out['restored']


def test(o,report):
    def run(task,inputs,*extra,case=None):
        key=case or task
        dest=o.out/key
        dest.mkdir()
        entry=report[key]={}
        return Console([o.host,win(o.exe),'tui','--action',task,'--color','always',
                        '--burnin-samples','740',*extra,*map(win,inputs)], dest, entry)
    with tempfile.TemporaryDirectory(dir='scratch') as d:
        base=Path(d).resolve().relative_to(Path.cwd())
        paths,names,report['data']=prepare(base,'raw',740)
        cfg=base/'monitor.json'
        export=base/'result.json'
        with run('monitor',paths[:1],'--save-config',win(cfg)) as w:
            w.step(b'','Watching','77 parameters','Single chain',names[0])
            w.step(b'\t','› inputs','Enter to choose')
            w.step(b'\r','Choose files','1 selected','chain-2.log')
            w.step(b'\x1b[B ','2 selected')
            w.step(b'\r','Watching','2 chains','77 parameters')
            w.step(b'C','Parameters · 77 · chain 1')
            w.step(b'C','Parameters · 77 · chain 2')
            w.step(b'v','Choose parameters','All columns',names[1])
            w.step(b'/'+names[1].encode()+b'\r',names[1],absent=[names[0]])
            w.step(b' ','1 selected')
            w.step(b'\r','Watching','1 parameter',names[1]+' · trace')
            w.step(b'A','Watching','77 parameters',names[0])
            w.step(b'p','View paused')
            w.step(b'e','--config')
            w.step(b'o'+win(export).encode()+b'\r','Destination')
            w.step(b'x','Exported ·')
        req=json.loads(cfg.read_bytes())
        assert req['inputs']==list(map(win,paths[:2])) and req['columns']==[]
        captured=json.loads(export.read_bytes())
        replay=json.loads(sp.check_output([o.exe,'monitor','--config',win(cfg)],timeout=25))
        assert captured['cutoffs']==replay['cutoffs']
        assert captured['parameters']==replay['parameters']
        assert [r['column'] for r in captured['parameters']]==names
        report['replayed_parameters']=len(captured['parameters'])
        # ConPTY may strip the bracketed-paste markers and send one key at
        # a time, with a separate Ctrl+Enter for the LF in CRLF.
        expected=list(map(win,paths[:2]))
        lines='\r\n'.join(expected)
        for case,entry in (
                ('raw',lines),
                ('lf','\n'.join(expected)),
                ('bracket','\x1b[200~'+lines+'\x1b[201~'),
                ('quoted',' '.join('"'+p+'"' for p in expected)),
                ('arrays',''.join(json.dumps([p]) for p in expected))):
            saved=base/(case+'.json')
            with run('monitor',[],'--save-config',win(saved),case=case) as w:
                w.step(b'','Workspace')
                w.step(b'i','add ›')
                w.step(entry.encode()+b'\r','2 inputs','Changed ·',absent=['add ›','Error ·'])
                assert not saved.exists()
                w.step(b'\r','Watching','2 chains','77 parameters')
                w.step(b'e','--config')
            req=json.loads(saved.read_bytes())
            assert req['inputs']==expected and req['columns']==[]
            report[case]['ordered_inputs']=req['inputs']
        with run('trace',paths[:2]) as w:
            w.step(b'','Ready ·','Traces · 77','Posterior density',names[1])
            w.step(b'\x1b[1;2B','2 marked','2 selected')
            w.step(b'\x1bOQ','density · 1×','2 marked')
            w.step(b'\x1bOR','joint · 1×','2 marked')
            w.step(b'\x1bOS','State','Burn-in shown','2 marked')
            w.step(b'\x1bOP','Posterior summary','2 selected')
            w.step(b'L','Dark','2 selected')
    report['status']='PASS'


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--exe',type=Path,required=True)
    p.add_argument('--host',type=Path,required=True)
    p.add_argument('--out',type=Path,required=True)
    o=p.parse_args()
    o.out.mkdir(parents=True,exist_ok=False)
    report=dict(status='FAIL',exe=sha(o.exe),host=sha(o.host),driver=sha(Path(__file__)),
                source=sha(Path(__file__).with_suffix('.c')))
    try:
        test(o,report)
    finally:
        write(o.out/'summary.json',report)
    print('Windows ConPTY PASS',report['replayed_parameters'],'parameters',
          sum(len(value.get('events',[])) for value in report.values() if isinstance(value,dict)),
          'screen checks')


if __name__=='__main__': main()
