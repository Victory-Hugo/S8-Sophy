#!/usr/bin/env python3
"""Exercise the real release TUI in xterm under tools/desktop-test.sh.

Capture only anonymous log aliases and the public fixtures. No terminal
emulation, prerecorded screen buffers or re-rendering of visual elements.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess as sp
import tempfile
import time

from desktop_x11 import xdo, find
from ui_performance import prepare, sha


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    args=parser.parse_args()
    exe=args.exe.resolve()
    out=args.out
    out.mkdir(parents=True,exist_ok=False)
    xterm=Path('.local/tty/usr/bin/xterm').resolve()
    if not xterm.is_file():
        from shutil import which
        xterm=Path(which("xterm"))
    env=dict(os.environ, LANG="C.UTF-8",LC_ALL="C.UTF-8",COLORTERM="truecolor",
             XAPPLRESDIR=str(Path('.local/tty/etc/X11/app-defaults').resolve()))
    env.pop("NO_COLOR",None)
    report=dict(terminal=sp.check_output([xterm,'-version'],text=True).strip(),terminal_sha256=sha(xterm),
                executable=sha(exe),driver=sha(Path(__file__)),screens={},keys=[])
    with tempfile.TemporaryDirectory(dir='scratch') as folder:
        folder=Path(folder)
        files,_,info=prepare(folder,'raw',740)
        report['inputs']=info
        for name in ('part1.trees','part2.trees'):
            (folder/name).write_bytes((Path('tests/fixtures/inputs')/name).read_bytes())
        def visit(label,task,inputs,steps,extra=()):
            title='Sophy-'+label
            args0=[xterm,'-u8','+sb','-fa','Maple Mono NF CN','-fs','11',
                   '-xrm','XTerm*allowTitleOps: false','-xrm','XTerm*directColor: true',
                   '-b','0','-geometry','145x42+0+0','-T',title,'-e',exe,'tui',
                   '--action',task,'--color','always',*extra,*inputs]
            p=sp.Popen(args0,env=env,cwd=folder)
            try:
                w=find(title)
                xdo('windowfocus','--sync',w)
                geom=dict(line.split('=',1) for line in xdo('getwindowgeometry','--shell',w).splitlines())
                size=f"{geom['WIDTH']}x{geom['HEIGHT']}"
                assert int(geom['WIDTH'])<=1600 and int(geom['HEIGHT'])<=1000,geom
                for name,keys,delay in steps:
                    if keys:
                        xdo('key','--window',w,'--delay','120',*keys.split())
                        report['keys'].append([name,keys])
                    time.sleep(delay)
                    assert p.poll() is None
                    if not name:continue
                    dest=out/(name+'.png')
                    sp.run(['ffmpeg','-nostdin','-loglevel','error','-f','x11grab',
                            '-video_size',size,'-i',os.environ['DISPLAY']+'+'+geom['X']+','+geom['Y'],
                            '-vframes','1','-threads','1',dest],check=True,timeout=10)
                    print('captured',name,size,flush=True)
                    report['screens'][name]=dict(size=size,task=task,sha256=sha(dest))
                xdo('key','ctrl+c')
                assert p.wait(timeout=5)==0
            finally:
                if p.poll() is None:
                    p.terminate()
                    p.wait(timeout=5)
        aliases=[file.name for file in files]
        visit('monitor','monitor',aliases[:1],[
             ('monitor-single','',1.3),('monitor-settings','Tab Down',.15),
             ('columns','Return',.35),('files','Escape Up Return',.25)],
             ['--burnin-samples','740'])
        visit('chains','monitor',aliases,[('monitor','',1.5),('monitor-next','Down',.3)],
              ['--burnin-samples','740'])
        visit('tracer','trace',aliases,[('estimates','',1.7),('marginal-discrete','F2',.55),
              ('joint-groups','shift+Down F3',.8),('joint','Escape Down shift+Down F3',.75),
              ('correlations','shift+Down',.7),('comparison','F1',.7),
              ('marginal','Escape Down F2',.65),('histogram','g',.6),
              ('violin','g',.6),('box','g',.6),
              ('trace','Escape F4',.7),('trace-light','L',.2)],
              ['--burnin-samples','740'])
        visit('analyze','analyse',aliases,[('analyzer','',1.8)],['--burnin-samples','740'])
        visit('combine','combine',aliases,[('combiner','',.9)],['--burnin-samples','740'])
        visit('trees','annotate',['part1.trees','part2.trees'],[('annotator','',.6)])
    (out/'screens.json').write_text(json.dumps(report,indent=2,ensure_ascii=False)+'\n')


if __name__=='__main__':
    main()
