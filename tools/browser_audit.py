#!/usr/bin/env python3
"""Copy only the measured browser record and verified screenshots. Never copy a browser profile."""
from pathlib import Path
import argparse
import json
import os
import shutil
import subprocess as sp
from measure import sha, save

ROOT=Path(__file__).resolve().parents[1]
APP=ROOT/'apps/desktop'


def publication(out,base,report,identity):
    """Keep both export paths. Inputs, browser state and extra page scrolls stay private."""
    metrics=report['summary']
    assert not report['errors'] and report['hashes']['engine']==identity['engine']
    assert report['hashes']['bundle']['index.html']==identity['frontend']
    assert metrics['cases']==len(report['cases'])>=28 and metrics['maxPdfEdgeDifference']==0
    for case in report['cases']:
        stem=case['theme']+'-'+case['name']
        assert stem==Path(stem).name and case['preview']==case['svg']
        for suffix,record in [('',case),('-interactive',case['interactive'])]:
            for ext,key in [('svg','svg'),('pdf','pdf'),('png','screen')]:
                path=base/(stem+suffix+'.'+ext)
                assert path.parent==base and not path.is_symlink() and sha(path)==record[key]
                shutil.copyfile(path,out/path.name)
    save(out/'summary.json',dict(**identity,**metrics))


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('suite', choices=('trace','browser','publication'))
    p.add_argument('--out',required=True,type=Path)
    p.add_argument('--exe',default=Path('target/release/sophy'),type=Path)
    opt=p.parse_args()
    assert __debug__ and Path.cwd()==ROOT and opt.exe.is_file()
    opt.out.mkdir(parents=True,exist_ok=False)
    trace=opt.suite=='trace'
    script=Path('tests')/('browser.mjs' if opt.suite=='browser' else opt.suite+'-browser.mjs')
    browser=os.environ.get("CHROMIUM")
    if not browser:
        builds=list((Path.home()/'.cache/ms-playwright').glob("**/chrome-headless-shell"))
        browser=str(max((b for b in builds if b.is_file()),key=lambda v:v.stat().st_mtime))
    existing=set((APP/'.local').glob(opt.suite+'-*'))
    env=dict(os.environ,CHROMIUM=browser,SOPHY=str(opt.exe.resolve()))
    env.pop('SOPHY_DIST',None)
    result=sp.run(['node',script],env=env,cwd=APP)
    actual=set((APP/'.local').glob(opt.suite+'-*'))-existing
    assert len(actual)==1
    base=actual.pop()
    report=json.loads((base/'report.json').read_bytes())
    save(opt.out/'report.json',report)
    result.check_returncode()
    identity=dict(status='PASS',driver=sha(APP/script),sha256=sha(opt.out/'report.json'),
                  frontend=sha(APP/'dist/index.html'),engine=sha(opt.exe),browser=sha(Path(browser)))
    if opt.suite=='publication':
        return publication(opt.out,base,report,identity)
    assert report['status']=='PASS' and len(report['tests'])>=(19 if trace else 23)
    screens=report['screens' if trace else 'screenshots']
    assert len(screens)>=(26 if trace else 35)
    for s in screens:
        source=base/(s['name']+'.png')
        assert source.parent==base and not source.is_symlink() and sha(source)==s['sha256']
        shutil.copyfile(source,opt.out/source.name)
    save(opt.out/'summary.json',dict(**identity,tests=report['tests'],count=len(screens),
                                     max_reply_bytes=report['maxReplyBytes']))


if __name__=='__main__':main()
