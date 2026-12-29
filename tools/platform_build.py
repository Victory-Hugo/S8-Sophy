#!/usr/bin/env python3
"""Native builds and regressions on Linux, Windows and macOS.

No network commands are issued in offline mode. Headless mode never opens
the desktop lockfile or invokes the Node toolchain.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess as sp
import sys
import time


ROOT=Path(__file__).resolve().parents[1]
DESKTOP=ROOT/'apps'/'desktop'
TAURI=DESKTOP/'src-tauri'


def digest(path):
    h=hashlib.sha256()
    with path.open('rb') as src:
        for b in iter(lambda:src.read(1<<20),b''):
            h.update(b)
    return h.hexdigest()


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--desktop',action='store_true',help='include React and Tauri after the headless build')
    parser.add_argument('--offline',action='store_true',help='use only existing Cargo and npm archives')
    parser.add_argument('--reuse-node',action='store_true',help='build using an existing node_modules')
    parser.add_argument('--out',type=Path,help='write a machine-readable build record (new file)')
    parser.add_argument('--jobs',type=int,default=int(os.environ.get('CARGO_BUILD_JOBS','3')))
    a=parser.parse_args()
    if a.jobs<1 or not __debug__:
        parser.error('positive job count and enabled Python assertions required')
    os.chdir(ROOT)
    if a.out and (a.out.exists() or a.out.is_symlink()):
        parser.error('choose a new output')
    info=dict(status='RUNNING',os=platform.system(),arch=platform.machine(),jobs=a.jobs,artifacts={},steps=[],
              offline=a.offline,desktop=a.desktop,locks={})
    for path in [ROOT/'Cargo.lock']+([DESKTOP/'package-lock.json',TAURI/'Cargo.lock'] if a.desktop else []):
        info['locks'][path.relative_to(ROOT).as_posix()]=digest(path)
    env=dict(os.environ,CARGO_BUILD_JOBS=str(a.jobs),RUST_TEST_THREADS=str(min(a.jobs,3)),
             CARGO_TERM_COLOR='never',CARGO_INCREMENTAL='0',CARGO_TERM_PROGRESS_WHEN='never')
    if a.offline:
        env.update(CARGO_NET_OFFLINE='true',npm_config_offline='true',npm_config_update_notifier='false')
    flags=['--locked']+(['--offline'] if a.offline else [])
    if a.out:a.out.parent.mkdir(exist_ok=True,parents=True)
    def run(*argv,base=ROOT):
        tag=base.relative_to(ROOT).as_posix()
        cmd=list(argv)
        print('+',tag,*cmd,flush=True)
        executable=shutil.which(cmd[0])
        if executable is None:
            raise RuntimeError('missing '+cmd[0])
        start=time.monotonic()
        code=sp.call([executable,*cmd[1:]],cwd=base,env=env)
        info['steps'].append(dict(cwd=tag,argv=cmd,seconds=time.monotonic()-start,exit=code))
        if code:raise RuntimeError('failed in '+tag+' | '+' '.join(cmd))
    def check(crate):
        run('cargo','fmt','--all','--','--check',base=crate)
        run('cargo','test','--workspace',*flags,base=crate)
        run('cargo','clippy','--workspace','--all-targets',*flags,'--','-D','warnings',base=crate)
        run('cargo','build','--release','--workspace',*flags,base=crate)
    def record(crate,name):
        folder=Path(env.get('CARGO_TARGET_DIR',crate/'target'))
        if not folder.is_absolute():folder=crate/folder
        file=folder/'release'/(name+('.exe' if os.name=='nt' else ''))
        info['artifacts'][file.name]=dict(sha256=digest(file),size=file.stat().st_size)
        return file
    try:
        for prog,args in [('rustc',['-vV']),('cargo',['--version'])]:
            info[prog]=sp.check_output([prog,*args],text=True,env=env).strip()
        check(ROOT)
        run('cargo','build','--release','--examples','-p','sophy-service','-p','sophy-io',*flags)
        exe=record(ROOT,'sophy')
        for action in ['analyse','combine','trace','demography','annotate','treetrace','monitor']:
            case='docs/examples/'+action+'.json'
            product=sp.run([exe,action,'--config',case],env=env,check=True,capture_output=True)
            assert json.loads(product.stdout)
            info.setdefault('examples',{})[action]=dict(input=digest(Path(case)),
                sha256=hashlib.sha256(product.stdout).hexdigest())
        if a.desktop:
            if not a.reuse_node:
                run('npm','ci','--no-fund','--no-audit',*(['--offline'] if a.offline else []),base=DESKTOP)
            run('npm','run','format:check',base=DESKTOP)
            run('npm','test','--','--maxWorkers=1',base=DESKTOP)
            run('npm','run','build',base=DESKTOP)
            check(TAURI)
            record(TAURI,'sophy-desktop')
        for name,h in info['locks'].items():
            assert digest(Path(name))==h,name
        info['status']='PASS'
    except BaseException:
        info['status']='FAIL'
        raise
    finally:
        if a.out:
            with a.out.open('x',encoding='utf-8') as dst:
                json.dump(info,dst,indent=2)
                dst.write('\n')
    print('Native build and tests',info['os'],info['arch'],info['status'])


if __name__=='__main__':main()
