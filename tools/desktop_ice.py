#!/usr/bin/env python3
"""Run the installed content in WebKitGTK at 1440 × 900. Never load the design preview."""
import argparse
import json
import math
from pathlib import Path
import random
import subprocess as sp
import tempfile
import time

from desktop_controls import select,export
from desktop_driver import Native
from pty_matrix import sha,write


def chains(root,n=1400):
    labels=['rootHeight','clockRate','posterior','prior','likelihood','treeLength','ePopSize','growthRate',
        'kappa','gammaShape','numMuts','likelihood_really_logG']
    paths=[]
    for i in range(4):
        rng=random.Random(20261229+i)
        file=root/f'chain-{i+1}.log'
        with file.open('x') as out:
            print('state',*labels,sep='\t',file=out)
            x=1
            for j in range(n):
                x=x*.69+rng.gauss(0,1)
                trend=math.exp(-j/12)
                prior=-11+rng.gauss(0,1)
                ll=-7800+rng.gauss(0,15)-65*trend
                fields=[11930+x*630-4220*trend,2.2e-5*(1+rng.gauss(0,.03)),ll+prior,prior,ll,
                        46000+rng.gauss(0,250),math.exp(8.8+rng.gauss(0,.07)),.003+rng.gauss(0,.0002),
                        4+rng.gauss(0,.1),1.53+rng.gauss(0,.03),rng.randint(2850,3020),ll+rng.gauss(0,.22)]
                print(j*10000,*fields,sep='\t',file=out)
        paths.append(file)
    return paths


def theme(app,mode):
    select(app,'select[aria-label="Appearance"]',mode)
    app.wait("document.querySelector('.sp-app').dataset.theme==="+json.dumps(mode))
    time.sleep(.38)


def geometry(app,detail):
    """Wait for the panel animation and the SVG ResizeObserver to agree."""
    expr="""(()=>{
      const $=s=>document.querySelector(s), rect=e=>e.getBoundingClientRect(),
        page=$('#trace'), lanes=$('.ice-trace-scroll'), visible=[...document.querySelectorAll('.ice-trace-row')],
        bottom=rect(page).bottom, inView=n=>n && rect(n).height>0 && rect(n).width>0 &&
          rect(n).top>=rect(page).top-1 && rect(n).bottom<=bottom+1 && rect(n).right<=innerWidth+1,
        painted=n=>[...n.querySelectorAll('path[d]')].some(p=>p.getAttribute('d').length>250 &&
          rect(p).width>20 && rect(p).height>3),
        shown=$('#analysis').dataset.detail==='open';
      if(shown!==DETAIL || page.scrollHeight>page.clientHeight+1 || page.scrollTop ||
         !lanes || lanes.scrollHeight>lanes.clientHeight+1 || lanes.scrollTop ||
         visible.length!==4 || !visible.every(row=>inView(row) && painted(row)) ||
         Math.abs(rect(visible[3]).bottom-rect(lanes).bottom)>1 ||
         !['#analysis','#rhatValue','#traces .ice-axis','#density svg'].every(s=>inView($(s))) ||
         !painted($('#density svg')) ||
         (shown && (!inView($('#rows')) || rect($('#rows')).top<rect($('#traces .ice-axis')).bottom))
      )return null;
      return {height:page.clientHeight,scrollHeight:page.scrollHeight,lanes:visible.map(n=>rect(n).height),
        rhatBottom:rect($('#rhatValue')).bottom,axisBottom:rect($('#traces .ice-axis')).bottom,
        tableBottom:shown?rect($('#rows')).bottom:null,viewportBottom:bottom};
    })()""".replace('DETAIL',json.dumps(detail))
    try:
        app.wait(expr)
    except TimeoutError:
        print('unsettled layout',app.js("""return [...document.querySelectorAll(
          '#trace,#analysis,#density svg,#rhatValue,.ice-trace-scroll,.ice-trace-row,.ice-axis,#rows')]
          .map(n=>[n.id||n.getAttribute('class'),n.clientHeight,n.scrollHeight,n.getBoundingClientRect().bottom,
            n.querySelectorAll('path[d]').length])"""))
        raise
    result=app.eval(expr)
    assert result
    return result


def frame(app,name,report):
    time.sleep(.35)
    size=app.eval("[innerWidth,innerHeight,devicePixelRatio,document.documentElement.scrollWidth,document.documentElement.scrollHeight]")
    print(name,size,flush=True)
    assert size[:3]==[1440,900,1] and size[3:]==[1440,900],size
    assert app.eval("document.querySelectorAll('nav').length===1 && document.querySelectorAll('nav button').length===10")
    assert app.eval("document.fonts.check('700 19px \"Sophy Inter\"')")
    bounds=geometry(app,name.endswith('-Detail')) if name.endswith(('-Trace','-Detail')) else None
    app.shot(name)
    report['screens'][name]=dict(size=size,sha256=sha(app.folder/(name+'.png')),bounds=bounds)


def inspect(app,count):
    app.wait("document.querySelectorAll('.review-file').length==="+str(count))
    app.wait("[...document.querySelectorAll('button')].some(b=>b.textContent==='Import files' && !b.disabled)")
    app.button("Import files")
    app.wait("!document.querySelector('[role=dialog]')")


def add(app,items):
    app.button("Enter paths")
    app.wait('document.querySelector("textarea")')
    selector='textarea[aria-label="File paths"]'
    paths=[str(Path(p).absolute()) for p in items]
    app.type(selector,'\ue007'.join(paths))
    assert app.eval("document.querySelector('textarea').value")=="\n".join(paths)
    app.button("Import")
    inspect(app,len(items))


def wait_ready(app,n=4):
    app.wait(f"""!document.querySelector('[role=dialog]') &&
        document.querySelectorAll('#rows tr').length==={n} &&
        document.querySelector('#traces svg') &&
        document.querySelector('#mean') && !document.querySelector('button[aria-label=Export]').disabled""",30)


def ui_values(app):
    return app.js("""return [...document.querySelectorAll('#rows tr')].map(row=>
      Object.fromEntries([...row.querySelectorAll('td[data-value]')].map(td=>[td.dataset.field,td.dataset.value])))""")


def check_values(app,rows):
    ui=ui_values(app)
    assert len(ui)==len(rows)
    fields=0
    def exact(text,expected):
        if expected is None:assert text=='Unavailable',text
        elif isinstance(expected,list):assert list(map(float,text.split(' – ')))==expected
        else:assert float(text)==expected,(text,expected)
    for values,record in zip(ui,rows):
        for key in ['retained','mean','median','mcse','sd','ess','hpd95']:
            exact(values[key],record[key])
            fields+=1
    s=rows[0]['workspace']['summary']
    for key,element in [('mean','mean'),('hpd95','hpd'),('ess','essValue'),('rhat','rhatValue')]:
        exact(app.eval(f"document.querySelector('#{element}').dataset.value"),s[key])
        fields+=1
    return fields


def exercise(app,args,d,rec):
    app.wait('document.body.innerText.includes("Ready")')
    app.do('/window/rect',{'width':1440,'height':900})
    app.wait("innerWidth===1440 && innerHeight===900")
    for mode in ['dark','light']:
        theme(app,mode)
        frame(app,mode.title()+'-Home',rec)
    files=chains(d)
    rec['inputs']=[dict(id=i+1,bytes=p.stat().st_size,sha256=sha(p))for i,p in enumerate(files)]
    start=time.monotonic()
    add(app,files)
    wait_ready(app)
    rec['import_and_review_s']=time.monotonic()-start
    app.wait("document.querySelectorAll('#parameterList [data-ess]').length===12")
    for mode in ['light','dark']:
        theme(app,mode)
        frame(app,mode.title()+'-Trace',rec)
        app.click('#detail')
        app.wait("document.querySelector('#detail').getAttribute('aria-expanded')==='true'")
        time.sleep(.5)
        frame(app,mode.title()+'-Detail',rec)
        app.click('#detail')
        time.sleep(.52)
    rec['resizes']=[]
    for w,h in [(1366,768),(1280,800),(1024,768),(1440,900)]:
        app.do('/window/rect',dict(width=w,height=h))
        app.wait(f'innerWidth==={w} && innerHeight==={h}')
        for opened in (False,True):
            if opened:app.click('#detail')
            time.sleep(.45)
            rec['resizes'].append(dict(width=w,height=h,detail=opened,bounds=geometry(app,opened)))
        app.click('#detail')
        time.sleep(.5)
    app.click('#detail')
    app.wait("document.querySelector('#analysis').dataset.detail==='open'")
    for chain,percent,column in [('all',10,'rootHeight'),('c2',20,'clockRate'),('all',0,'rootHeight')]:
        t=time.monotonic()
        app.click('[data-column="'+column+'"]')
        select(app,'#chain',chain)
        select(app,'#burn',str(percent))
        wanted=files if chain=='all' else [files[1]]
        wait_ready(app,len(wanted))
        elapsed=time.monotonic()-t
        dest=d/f'{chain}-{percent}.json'
        export(app,{'Primary output':dest})
        rows=json.loads(dest.read_bytes())
        width=rows[0]['workspace']['width']
        args0=['trace','--workspace','--column',column,'--burnin-percent',str(percent),'--panel','trace','--preview-width',str(width),*wanted]
        out=sp.run([args.cli,*args0],capture_output=True,check=True,timeout=30)
        assert out.stdout==dest.read_bytes(),'pinned JSON differs from CLI'
        wait_ready(app,len(wanted))
        count=check_values(app,rows)
        if len(wanted)==1:
            assert rows[0]['workspace']['summary']['rhat'] is None
            assert rows[0]['workspace']['summary']['rhat_reason']
            assert app.eval("document.querySelector('#rows tr').dataset.chain")=='2'
        rec['comparisons'].append(dict(chain=chain,percent=percent,column=column,latency_s=elapsed,fields=count,
                                export_sha256=sha(dest),identical_bytes=True,retained=[r['retained'] for r in rows],
                                width=width,summary=rows[0]['workspace']['summary']))
        print('match',column,chain,percent,elapsed,count,flush=True)
    # Keep the pinned result alive beyond both chart and request debounce
    # intervals. A real resize formerly evicted it before Write files.
    wait_ready(app)
    app.button('Export')
    app.wait('document.querySelector("[role=dialog] input")')
    width_expr="Number(document.querySelector('#traces')?.dataset.previewWidth)"
    pinned=app.eval(width_expr)
    assert pinned>0
    dest=d/'resized.json'
    app.type('input[aria-label="Primary output"]',dest.resolve())
    app.do('/window/rect',dict(width=1100,height=768))
    app.wait('innerWidth===1100 && innerHeight===768')
    time.sleep(1.15)
    assert app.eval(width_expr)==pinned
    app.button('Write files')
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("Export complete")')
    expected=sp.run([args.cli,'trace','--workspace','--column','rootHeight','--burnin-percent','0',
                     '--panel','trace','--preview-width',str(pinned),*files],capture_output=True,check=True,timeout=30)
    assert expected.stdout==dest.read_bytes()
    app.button('Done')
    app.wait(f'{width_expr}>0 && {width_expr}!=={pinned}',25)
    wait_ready(app)
    rec['export_resize']=dict(identical_bytes=True,pinned_width=pinned,resumed_width=app.eval(width_expr),
                              sha256=sha(dest),fields=check_values(app,json.loads(expected.stdout)))
    app.do('/window/rect',dict(width=1440,height=900))
    app.wait('innerWidth===1440 && innerHeight===900')
    if not args.trace_only:
        app.click('nav [aria-label="Monitor"]')
        app.wait("document.querySelector('#live .sp-history svg') && document.querySelector('#live [data-generation]')",20)
        for mode in ['dark','light']:
            theme(app,mode)
            frame(app,mode.title()+'-Live',rec)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--trace-only',action='store_true')
    opt=p.parse_args()
    assert __debug__
    opt.out.mkdir(parents=True,exist_ok=False)
    info=dict(screens={},comparisons=[],status='FAIL',cli_sha256=sha(opt.cli),desktop_sha256=sha(opt.desktop),
          driver_sha256=sha(Path(__file__)),source='generated, four independent streams, seed 20261229 + chain (0..3), Delphy header dialect',
          trace_only=opt.trace_only)
    with tempfile.TemporaryDirectory(dir='scratch') as root, Native(opt.desktop,opt.out) as app:
        try:
            info['startup_s']=app.startup_s
            exercise(app,opt,Path(root),info)
            info['status']='PASS'
        except BaseException:
            app.shot('failure')
            print('window',app.eval('[innerWidth,innerHeight,document.querySelectorAll("svg").length]'))
            raise
        finally:write(opt.out/'summary.json',info)

if __name__=='__main__':main()
