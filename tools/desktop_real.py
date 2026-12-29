#!/usr/bin/env python3
"""Use real read-only Delphy log snapshots in the native desktop and all other hosts."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess as sp
import tempfile
import time

from desktop_driver import Native
import io_audit
from pty_matrix import Terminal, sha, write


def snapshot_sources(root, group):
    selected = [p for p, _ in io_audit.pairs(io_audit.SOURCE) if group in str(p).lower()]
    assert len(selected)>=2
    paths = []
    inputs = []
    for i,path in enumerate(selected[:2]):
        dest = root/f'chain-{i+1}.log'
        meta=io_audit.snapshot(path,dest)
        assert dest.read_bytes().endswith(b'\n')
        inputs.append(dict(bytes=meta['bytes'],sha256=meta['sha256'],id=i+1))
        paths.append(str(dest.resolve()))
    return inputs,paths


def replay(args,d,inputs,column,percent):
    folder=d/str(percent)
    folder.mkdir()
    cfg=folder/'task.json'
    cmd=[str(args.cli),'trace','--burnin-percent',str(percent),'--panel','trace',
         '--preview-width','1200','--column',column,'--save-config',str(cfg),*inputs]
    actual=sp.run(cmd,capture_output=True,timeout=30)
    assert actual.returncode==0,'corresponding CLI trace failed'
    core=sp.run([args.core,cfg],capture_output=True,timeout=30)
    assert core.returncode==0 and core.stdout==actual.stdout
    r=json.loads(cfg.read_text())
    dest=folder/'export.json'
    r['output']=str(dest)
    config=folder/'tui.json'
    write(config,r)
    tty={}
    with Terminal([args.cli,'tui','--config',config],folder,tty) as t:
        t.until('Sophy')
        assert t.until('Ready ·','Error ·')=='Ready ·'
        assert t.until('Exported ·','Error ·',keys=b'x')=='Exported ·'
    assert dest.read_bytes()==actual.stdout
    return json.loads(actual.stdout),sha(dest)


def table(app):
    return app.js('''return [...document.querySelectorAll("[data-testid=results] tbody tr")].map(row=>
    Object.fromEntries([...row.querySelectorAll("[data-field]")].map(td=>[td.dataset.field,td.title])))''')


def measure(args,app,d,group):
    inputs,paths=snapshot_sources(d,group)
    report={'input':inputs,'series':[]}
    start=time.monotonic()
    app.button('Enter paths')
    app.wait('document.querySelector("textarea")')
    selector='textarea[aria-label="File paths"]'
    app.type(selector,'\ue007'.join(paths))
    assert app.eval("document.querySelector('textarea').value")==('\n'.join(paths)), "multiline keystrokes did not enter both paths"
    app.button('Import')
    app.wait("document.querySelectorAll('td[data-field=ess]').length===2 && document.querySelector('[data-testid=plot] canvas')")
    report['load_s']=time.monotonic()-start
    header=next(line.split() for line in Path(paths[0]).read_text().splitlines() if line and not line.startswith(('#','[')))
    columns=app.eval("Array.from(document.querySelectorAll('.param-name'),b=>b.textContent)")
    assert len(columns)>1 and columns==header[1:len(columns)+1]
    report['columns']=len(header)-1
    print(group,'columns',report['columns'],'loaded',report['load_s'],flush=True)
    for percent in (10,20,0):
        changed=time.monotonic()
        if percent!=10:
            before=int(table(app)[0]['count'])
            app.type('[data-testid=burn-in]',percent)
            app.wait(f'''document.querySelectorAll('td[data-field=ess]').length===2 &&
                 Number(document.querySelector('td[data-field=count]').title)!=={before} &&
                 document.querySelector('[data-testid=burn-in]').value==='{percent}' ''')
        ms=(time.monotonic()-changed)*1000
        time.sleep(.32)
        rows=table(app)
        assert len(rows)==2
        column=rows[0]['column']
        assert column==columns[0]
        ref,digest=replay(args,d,paths,column,percent)
        assert len(ref)==2
        for got,expected in zip(rows,ref):
            assert got['column']==expected['column']
            for key in ('count','ess','act','mcse','mean','median','sd','first_state','last_state','removed','retained'):
                if expected[key] is not None:
                    assert float(got[key])==expected[key],(key,'display precision mismatch')
            assert list(map(float,got['hpd95'].split(' – ')))==expected['hpd95']
        app.click('[aria-label="Inspect original result"]')
        app.wait("document.querySelector('pre.source-code')")
        full=json.loads(app.eval("document.querySelector('pre.source-code').textContent"))
        assert full==ref,'raw values or preview points differ'
        app.click('[aria-label="Inspect original result"]')
        app.wait("document.querySelector('[data-testid=plot] canvas')")
        report['series'].append(dict(percent=percent,refresh_ms=ms if percent!=10 else None,core_cli_tui_sha256=digest,
             gui_all_fields_equal=True,parameter_index=1,counts=[x['count'] for x in ref],
             ess=[x['ess'] for x in ref],hpd95=[x['hpd95'] for x in ref],
             plot_points=[len(x['points']) for x in ref[0]['preview']],diagnostics=ref[0]['diagnostics']))
        print(percent,'counts',report['series'][-1]['counts'],'all fields identical',flush=True)
        if percent==10:
            time.sleep(.5)
            app.shot('traces')
    app.click('[aria-label="Dark theme"]')
    app.click('[aria-label="Toggle properties"]')
    time.sleep(.55)
    app.shot('dark')
    assert not app.eval("document.querySelector('[data-testid=inspector]')!=null")
    app.click('[aria-label="Toggle properties"]')
    app.click('[aria-label="Light theme"]')
    return report


def main():
    ap=argparse.ArgumentParser()
    ap.add_argument('--out',type=Path,required=True)
    ap.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    ap.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    ap.add_argument('--core',type=Path,default=Path('target/release/examples/replay'))
    ap.add_argument('--groups',nargs='+',default=['chry','mtdna'])
    args=ap.parse_args()
    args.out.mkdir(parents=True,exist_ok=False)
    for group in args.groups:
        folder=args.out/group
        folder.mkdir()
        with tempfile.TemporaryDirectory(dir='scratch') as tmp, Native(args.desktop,folder) as app:
            try:
                app.wait('!document.body.textContent.includes("Connecting")')
                app.shot('dashboard')
                report=measure(args,app,Path(tmp),group)
                report.update(startup_s=app.startup_s,group=group,desktop_sha256=sha(args.desktop),
                          cli_sha256=sha(args.cli),core_sha256=sha(args.core),status='PASS')
                write(folder/'result.json',report)
            except BaseException:
                app.shot('failure')
                raise
if __name__=='__main__':main()
