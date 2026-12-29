#!/usr/bin/env python3
"""Replay the terminal matrix in a live native WebView through its real Tauri RPC.

A separate control-by-control suite covers mouse, keyboard, charts and shell
dialogs. Here every numerical and file outcome must agree with all three hosts.
"""
import argparse
from collections import Counter
import json
from pathlib import Path
import time
import traceback

from desktop_driver import Native, Rejected
from pty_matrix import outputs, request_variant, sha, write


def invalid_task(source,catalog,dest):
    """Represent invalid flags as closely as possible without evaluating shell input."""
    args=source['source_arguments']
    if not args:
        return dict(action='annotate',inputs=[])
    action=args[0]
    specs={r['name']:r for r in catalog['actions'][action]}
    task=dict(action=action,inputs=[],options={},output=str(dest/'rejected.out'))
    burning={}
    cursor=iter(args[1:])
    for token in cursor:
        if token in ('-o','--output','--save-config','--progress'):
            next(cursor)
        elif token in ('--compat','--format'):
            task[token[2:]]=next(cursor)
        elif token.startswith('--burnin-'):
            burning[token.split('-',3)[-1]]=int(next(cursor))
        elif token.startswith('--'):
            key=token[2:]
            if key in catalog['outputs']:
                next(cursor)
                value=str(dest/(key+'.out'))
            elif key in specs and specs[key]['value']:
                value=next(cursor)
            else:
                value='true'
            task['options'][key]=value
        else:
            task['inputs'].append(token)
    if burning: task['burnin']=burning
    return task


def run_job(app,req,record):
    started=time.monotonic()
    try:
        job=app.rpc(req)
        record['job']=job['id']
        while time.monotonic()-started < 60:
            response=app.rpc({'op':'poll','id':job['id']})
            if response['status']!='running':
                record['poll']=response
                if response.get('error'):
                    response['error']=response['error'].replace(str(Path.cwd()),'.')
                return response['status']
            time.sleep(.01)
        app.rpc(dict(op='cancel',id=job['id']))
        raise TimeoutError('GUI task took over 60 s')
    except Rejected as exc:
        record['rejected']=str(exc).replace(str(Path.cwd()),'.')
        return 'rejected'
    finally:
        record['seconds']=time.monotonic()-started


def interface_case(app,record,target):
    """Verify non-analytical controls separately from equivalence of numerical products."""
    from desktop_x11 import xdo,find
    key=record['id']
    labels=app.eval("""[...document.querySelectorAll('nav.sp-rail button.sp-rail-item')].map(b=>b.getAttribute('aria-label'))""")
    assert app.eval('document.querySelectorAll("nav").length===1')
    assert labels==['Dashboard','Traces','Monitor','Combine','Trees','Estimates',
                    'Distributions','Diagnostics','Demography','Settings'],labels
    record['rail']=labels
    def go(ui,name):
        ui.click('nav [aria-label="'+name+'"]')
        ui.wait('document.querySelector("nav [aria-current=page]")?.getAttribute("aria-label")==='+json.dumps(name))
    if key.endswith(('-EXIT','-QUIT')):
        # Closing the test's own WebView through the window manager leaves the
        # numerical test session intact for all subsequent matrix rows.
        with Native(app.exe,target) as window:
            if key.endswith('-QUIT'):
                go(window,'Trees')
            window.do('',method='DELETE')
            window.sid=None
            assert window.http('/status')['ready']
        record['interaction']='separate native window closed through WebDriver'
    elif key.endswith('-PREFERENCES'):
        go(app,'Settings')
        app.wait("document.querySelector('select[aria-label=Appearance]')")
        go(app,'Dashboard')
        record['interaction']='settings and appearance'
    elif key.endswith('-NEW'):
        app.click('[aria-label="New project"]')
        app.wait("document.querySelector('[aria-label=\"Project name\"]')")
        app.type('[aria-label="Project name"]','Empty test')
        app.button('Create project')
        app.wait("!document.querySelector('[role=dialog]')")
        app.wait("document.querySelector('[aria-label=\"Project menu\"]')?.title==='Empty test'")
        assert not app.rpc(dict(op='recent_list'))
        record['interaction']='new unsaved empty project'
    elif key.endswith('-cancel'):
        go(app,'Combine')
        app.click('button[aria-label="Add files"]')
        dialog=find('Add posterior files')
        xdo('windowfocus','--sync',dialog)
        xdo('key','Escape')
        time.sleep(.3)
        assert not app.eval("document.querySelector('[role=dialog]')")
        go(app,'Dashboard')
        record['interaction']='cancel native input chooser and return without import'
    else:
        assert key.endswith(('-CUT','-PASTE','-DELETE','-SELECT-ALL','-FIND')),key
        app.click('[aria-label="Search projects"]')
        button='[aria-label="Filter recent projects"]'
        app.wait("document.querySelector('[aria-label=\"Filter recent projects\"]')")
        app.type(button,'Research')
        app.click(button)
        xdo('windowfocus','--sync',find('Sophy'))
        xdo('key','--clearmodifiers','ctrl+a')
        app.wait("document.activeElement.selectionStart===0&&document.activeElement.selectionEnd===8")
        if key.endswith(('-CUT','-PASTE','-DELETE')):
            xdo('key','--clearmodifiers','Delete' if key.endswith('-DELETE') else 'ctrl+x')
            app.wait("document.activeElement.value===''")
        if key.endswith('-PASTE'):
            xdo('key','--clearmodifiers','ctrl+v')
            app.wait("document.activeElement.value==='Research'")
        app.click('[aria-label="Search projects"]')
        record['interaction']='native text field editing in an isolated X display'
    app.wait("document.querySelector('#browse')")


def case(app,catalog,line,target,record):
    origin=Path(line['evidence'])
    assert sha(origin)==line['sha256'] and line['status']=='PASS'
    original=json.loads(origin.read_bytes())
    record.update(id=original['id'],source=str(origin),source_sha256=line['sha256'],
                  discovery_ids=line['discovery_ids'],kind=original['kind'])
    kind=original['kind']
    assert original['id']==line['id'] and original['status']=='PASS'
    cfg=origin.parent/'tui.json'
    dest=target/'files'
    dest.mkdir()
    if kind in ('help','quit','cancel'):
        # These don't carry a scientific request. Verify that the UI exposes
        # the corresponding descriptors and creates no output.
        name=original['source_arguments'][0] if original['source_arguments'] else 'tui'
        record['action']=name
        if name=='tui':
            interface_case(app,record,target)
        else:
            assert all(p['help'] and p['name'] for p in catalog['actions'][name])
        assert not outputs(dest)
        record['scope']='no scientific result, desktop navigation or option help exercised separately'
        return
    if cfg.exists():
        task=request_variant(json.loads(cfg.read_bytes()),dest)
        record['config_sha256']=sha(cfg)
    else:
        assert kind in ('reject','empty')
        task=invalid_task(original,catalog,dest)
    record['action']=task['action']
    req=dict(op='start',mode='export',task=task)
    write(target/'request.json',req)
    record['request_sha256']=sha(target/'request.json')
    result=run_job(app,req,record)
    actual=outputs(dest)
    record['output_sha256']=actual
    if kind in ('reject','empty'):
        assert result in ('failed','rejected') and not actual, (result,actual)
        record['scope']='refused in desktop host before publication'
    else:
        expect=original['outputs']
        assert result=='written' and actual,record.get('poll',record.get('rejected'))
        assert actual==expect['cli']==expect['tui']==expect['core'], sorted(
            k for k in set(actual)|set(expect['cli']) if actual.get(k)!=expect['cli'].get(k))
        record['scope']='byte-identical CLI, TUI, Rust core host and native Tauri bridge exports'


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--pty',type=Path,required=True)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--only',nargs='+')
    a=p.parse_args()
    if not __debug__:p.error('assertions required')
    a.out.mkdir(parents=True,exist_ok=False)
    rows=[json.loads(s) for s in (a.pty/'cases.jsonl').read_text().splitlines()]
    if a.only: rows=[row for row in rows if row['id'] in a.only]
    assert rows and len(rows)==len({r['id'] for r in rows})
    failures=[]
    counts=Counter()
    covered=set()
    with Native(a.desktop,a.out) as app, (a.out/'cases.jsonl').open('x') as index:
        catalog=app.rpc({'op':'catalog'})
        assert catalog['protocol']==1 and catalog['version']=='0.0.1'
        write(a.out/'catalog.json',catalog)
        metadata=dict(desktop=str(a.desktop),desktop_sha256=sha(a.desktop),startup_s=app.startup_s,
                     catalog_sha256=sha(a.out/'catalog.json'),source_sha256=sha(a.pty/'cases.jsonl'),
                     harness_sha256=sha(Path(__file__)))
        write(a.out/'environment.json',metadata)
        for i,row in enumerate(rows):
            folder=a.out/row['id']
            folder.mkdir()
            record=dict(status='FAIL',desktop_sha256=metadata['desktop_sha256'])
            try:
                case(app,catalog,row,folder,record)
                record['status']='PASS'
                counts[record['scope']]+=1
                covered.update(row['discovery_ids'])
            except Exception as exc:
                record['exception']=traceback.format_exc().replace(str(Path.cwd()),'.')
                failures.append(row['id'])
                print('FAIL',row['id'],str(exc).replace(str(Path.cwd()),'.')[:170],flush=True)
            file=folder/'case.json'
            write(file,record)
            print(json.dumps({**row,'status':record['status'],'evidence':str(file),'sha256':sha(file)}),file=index,flush=True)
            if (i+1)%50==0:print('checked',i+1,flush=True)
        summary=dict(checked=len(rows),failed=failures,passed=sum(counts.values()),scopes=counts,covered=sorted(covered))
        write(a.out/'summary.json',summary)
        print('total',len(rows),'matched',summary['passed'],counts,flush=True)
    return int(bool(failures))


if __name__=='__main__':
    raise SystemExit(main())
