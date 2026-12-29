#!/usr/bin/env python3
"""Run offline upstream, independent and whole-terminal comparisons into a fresh directory."""
import argparse
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import sys
import time


def now():
    return dt.datetime.now(dt.timezone.utc).isoformat()


def sha(path):
    h = hashlib.sha256()
    with open(path,'rb') as f:
        for b in iter(lambda:f.read(1<<20), b''):
            h.update(b)
    return h.hexdigest()


class Suite:
    def __init__(self, out):
        self.out = out
        self.errors = []
        self.logs = out/'commands'
        self.logs.mkdir(parents=True, exist_ok=False)
        self.commit = sp.check_output(['git','rev-parse','HEAD'],text=True).strip()

    def run(self, label, *args, env=None, required=(0,)):
        target = self.logs/(label+'.log')
        cmd = list(map(str, args))
        start = time.monotonic()
        data = dict(start=now(), command=cmd, log=str(target), commit=self.commit)
        with target.open('xb') as dst:
            proc = sp.Popen(cmd, stdout=dst, stderr=sp.STDOUT, env=env)
            data['pid'] = proc.pid
            print(data['start'],label,'pid',proc.pid,flush=True)
            sp.run(['bash','tools/state.sh',f'{self.out} {label} PID {proc.pid}, log {target}'],check=True)
            code = proc.wait()
        data.update(exit=code, finished=now(), seconds=time.monotonic()-start, sha256=sha(target))
        (self.logs/(label+'.json')).write_text(json.dumps(data,indent=2)+'\n')
        if code not in required:
            self.errors.append(label)
        print(data['finished'],label,'exit',code,flush=True)
        sp.run(['bash','tools/state.sh',f'{self.out} {label} exit {code}'],check=True)
        return code

    def check(self):
        if self.errors:
            raise SystemExit('failed: '+', '.join(self.errors))


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--exe', type=Path, default=Path('target/release/sophy'))
    ap.add_argument('--core', type=Path, default=Path('target/release/examples/replay'))
    ap.add_argument('--out', type=Path, required=True)
    a = ap.parse_args()
    d = a.out
    d.mkdir(parents=True,exist_ok=False)
    (d/'build.json').write_text(json.dumps({str(p):sha(p) for p in [a.exe,a.core]},indent=2)+'\n')
    suite = Suite(d)
    run = suite.run
    run('sources','python3','tools/references.py','--offline','--out',d)
    run('trace','python3','tools/trace_check.py','--exe',a.exe,'--output',d/'trace-ref')
    run('history','python3','tools/trace_history.py','--exe',a.exe,'--output',d/'history','--plots')
    run('replay','python3','tools/trace_replay.py','--exe',a.exe,'--trace',d/'trace-ref',
        '--history',d/'history','--output',d/'trace-replay')
    run('tree','python3','tools/tree_validation.py','--sophy',a.exe,'--out',d/'tree-ref','--gui')
    run('ess','python3','tools/tree_ess_compare.py','--sophy',a.exe,'--out',d/'ess-ref')
    run('io','python3','tools/io_compare.py','--exe',a.exe,'--out',d/'io')
    run('inventory','python3','tools/io_inventory.py','--evidence',d/'io','--out',d/'inventory.json')
    run('decimal','python3','tools/io_decimal.py','--exe',a.exe,'--out',d/'decimal')
    run('reader','cargo','build','--release','--offline','--locked','-p','sophy-io','--example','audit_inputs')
    run('audit','python3','tools/io_audit.py','--reference','--exe',a.exe,'--out',d/'io-audit')
    run('real','python3','tools/real_check.py','--reference','--exe',a.exe,'--out',d/'real.json')
    run('additional','python3','tools/additional_outputs.py','--exe',a.exe,'--out',d/'additional.json')
    run('pty','/usr/bin/python3','-X','faulthandler','tools/pty_matrix.py','--fixtures',
        '--trace',d/'trace-replay','--tree',d/'tree-ref','--ess',d/'ess-ref','--io',d/'io',
        '--exe',a.exe,'--core',a.core,'--out',d/'pty')
    suite.check()


if __name__ == '__main__':
    main()
