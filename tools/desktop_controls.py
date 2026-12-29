#!/usr/bin/env python3
"""Linux end-to-end controls in the native application, using generated test inputs."""
import argparse
import hashlib
import json
import math
from pathlib import Path
import subprocess as sp
import tempfile
import time
import xml.etree.ElementTree as ET

from desktop_driver import Native, Rejected
from desktop_x11 import drop, pick, xdo, find
from pdf_check import fingerprint
from pty_matrix import sha,write


def log_file(path,n,shift):
    with path.open('x') as f:
        print('state','numMuts','likelihood_really_logG','rootHeight','populationSize','rate',sep='\t',file=f)
        for i in range(n):
            j=i+shift
            print(i*1000,67580+j%21,-300-math.sin(j/11),2.1+j/n,500+j%50,.01+j%17*.001,sep='\t',file=f)


def field(app,key,value):
    app.wait(f"""Array.from(document.querySelectorAll('[data-field="{key}"]')).some(
                    x=>x.textContent.trim()==={json.dumps(str(value))} || x.title==={json.dumps(str(value))})""")


def select(app,selector,value):
    app.wait(f"document.querySelector({json.dumps(selector)})")
    ok=app.js('''const el=document.querySelector(arguments[0]);
        el.value=arguments[1]; el.dispatchEvent(new Event('change',{bubbles:true}));
        return el.value===arguments[1]''',selector,value)
    assert ok,(selector,value)


def ready(app):
    app.wait("!document.querySelector('[role=dialog]') && !document.querySelector('.alert')")


def navigate(app,name):
    app.click(f'nav [aria-label="{name}"]')
    app.wait('document.querySelector("h1").textContent==='+json.dumps(name))


def shot(app,name):
    time.sleep(.35)
    app.shot(name)
    print('screen',name,flush=True)


def chart_input(app):
    app.wait('document.querySelector("[data-testid=plot] canvas")')
    time.sleep(.45)
    w=find('Sophy')
    x,y,width,height=app.js('''const b=document.querySelector("[data-testid=plot] canvas").getBoundingClientRect();
        return [b.x,b.y,b.width,b.height].map(Math.round)''')
    assert width>100 and height>90
    def chart():
        time.sleep(.24)
        data=app.eval("document.querySelector('[data-testid=plot] canvas').toDataURL()")
        return hashlib.sha256(data.encode()).hexdigest()
    def move(a,b):
        xdo('mousemove','--window',w,a,b)
        time.sleep(.16)
    move(20,20)
    before=chart()
    move(x+width//2,y+height//2)
    hover=chart()
    xdo('click','--repeat',3,'--delay',100,4)
    move(20,20)
    zoom=chart()
    move(x+30,y+15)
    xdo('click',1)
    move(20,20)
    legend=chart()
    assert len({before,hover,zoom,legend})==4,'native pointer rendering unchanged'
    return dict(canvas_size=[width,height],initial=before,hover=hover,zoom=zoom,legend=legend)


def project(app,d):
    path=d/'state.json'
    label='[aria-label="Project path"]'
    app.click('[aria-label="Save project as"]')
    app.wait('document.querySelector(\'[aria-label="Project path"]\')')
    app.type(label,path.resolve())
    app.button('Save project')
    ready(app)
    contents=json.loads(path.read_bytes())
    assert contents['format']=='sophy-project' and contents['version']==1
    assert 0<path.stat().st_size<16384 and '67580' not in path.read_text()
    app.type('[data-testid=burn-in]',30)
    field(app,'count',700)
    def restore(p):
        app.click('header [aria-label="Open project"]')
        app.wait('document.querySelector(\'[aria-label="Project path"]\')')
        app.type(label,p.resolve())
        app.button('Open project')
    broken=d/'new-version.json'
    write(broken,dict(contents,version=100))
    restore(broken)
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("expected a Sophy v1 project")')
    app.button('Cancel')
    ready(app)
    field(app,'count',700)
    restore(path)
    ready(app)
    field(app,'count',800)
    assert app.eval("document.querySelector('[data-testid=burn-in]').value")=='20'
    return dict(bytes=path.stat().st_size,sha256=sha(path),rejected_unknown=True,restored=True)


def export(app,targets):
    app.button('Export')
    app.wait('document.querySelector("[role=dialog] input")')
    for label,path in targets.items():
        app.type(f'input[aria-label="{label}"]',path.resolve())
    app.button('Write files')
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("Export complete")')
    app.button('Done')
    ready(app)
    return {p.name:sha(p) for p in targets.values()}


def controls(app,cli,d,rec):
    app.wait('document.body.textContent.includes("Ready")')
    nav=app.eval("Array.from(document.querySelectorAll('nav button'),x=>x.getAttribute('aria-label'))")
    assert len(nav)==10
    rec['navigation']=nav
    shot(app,'dashboard')
    first=d/'chain-one.log'
    second=d/'chain two.log'
    log_file(first,1000,0)
    log_file(second,910,15)
    rec['generated_inputs']=[sha(first),sha(second)]
    pick(app,first)
    field(app,'count',900)
    rec['picker']=True
    drop(second)
    field(app,'count',819)
    rec['xdnd']=True
    app.click('[aria-label="Remove chain two.log"]')
    app.wait("document.querySelectorAll('td[data-field=count]').length===1")
    broken=d/'malformed.log'
    broken.write_text('state\tx\n0\tz\n')
    drop(broken)
    app.wait("document.querySelector('.alert')")
    app.click('[aria-label="Remove malformed.log"]')
    ready(app)
    field(app,'count',900)
    rec['remove_and_recover']=True
    drop(second)
    field(app,'count',819)
    app.type('[data-testid=burn-in]',20)
    field(app,'count',800)
    field(app,'count',728)
    app.click('[aria-label="Override chain burn-in"]')
    select(app,'.sources select[aria-label="Burn-in unit"]','samples')
    app.type('[data-testid=chain-burn-in]',50)
    field(app,'count',950)
    field(app,'count',728)
    select(app,'.sources select[aria-label="Burn-in unit"]','')
    field(app,'count',800)
    rec['per_chain_removal']=[950,728]
    rec['project']=project(app,d)
    app.click('.inspector section:last-of-type input[type=checkbox]' if app.eval(
        "document.querySelector('.inspector section:last-of-type input[type=checkbox]')!==null") else
        '.inspector section:not(:first-of-type) input[type=checkbox]')
    app.wait("Number(document.querySelector('[data-field=rhat]')?.title)>0")
    rec['rhat']=app.eval("document.querySelector('[data-field=rhat]').title")
    app.type('[aria-label="Filter parameters"]','rootHeight')
    app.wait("document.querySelectorAll('.param-name').length===1")
    app.click('.param-name')
    field(app,'column','rootHeight')
    app.click('[aria-label="Clear filter"]')
    app.wait('document.querySelector(\'[aria-label="Include rate"]\')')
    app.click('[aria-label="Include rate"]')
    field(app,'column','rate')
    shot(app,'traces')
    rec['chart']=chart_input(app)
    app.click('[aria-label="Dark theme"]')
    app.click('[aria-label="Publication preview"]')
    app.wait("document.querySelector('.figure img')?.naturalWidth>0")
    shot(app,'vector')
    app.click('[aria-label="Interactive result"]')
    field(app,'count',800)
    svg,pdf,out=d/'test.svg',d/'test.pdf',d/'results.json'
    rec['exports']=export(app,{'Primary output':out,'SVG':svg,'PDF':pdf})
    assert ET.parse(svg).getroot().tag.endswith('svg')
    rec['pdf']=fingerprint(pdf)
    results=json.loads(out.read_bytes())
    assert len(results)==4 and {r['column'] for r in results}=={'rootHeight','rate'}
    assert sorted(r['count'] for r in results)==[728,728,800,800]
    for r in results:
        assert len(r['hpd95'])==2 and r['ess']>0
    rec['export_rows']=len(results)
    navigate(app,'Estimates')
    field(app,'column','populationSize')
    shot(app,'estimates')
    navigate(app,'Distributions')
    field(app,'column','rootHeight')
    select(app,'select[aria-label="Distribution"]','scatter')
    field(app,'column','rate')
    shot(app,'distribution')
    navigate(app,'Diagnostics')
    select(app,'select[aria-label="Detail table"]','acf')
    field(app,'lag',0)
    shot(app,'diagnostics')
    navigate(app,'Demography')
    app.wait("document.querySelector('table[aria-label=History]')")
    shot(app,'history')
    select(app,'select[aria-label="History table"]','0')
    app.wait("document.querySelector('table[aria-label=Grid]')")
    navigate(app,'Combine')
    app.wait("document.querySelector('table[aria-label=Selection]')")
    app.button('Mappings')
    app.wait("document.querySelector('table[aria-label=Mapping]')")
    shot(app,'combine')
    merged=d/'merged.log'
    rec['merged']=export(app,{'Primary output':merged})
    merged_result=sp.run([cli,'analyse','--burnin-samples','0',merged],capture_output=True,check=True)
    assert {r['count'] for r in json.loads(merged_result.stdout)}=={1528}
    navigate(app,'Trees')
    trees=[Path('tests/fixtures/inputs')/n for n in ('part1.trees','part2.trees')]
    drop(*trees)
    field(app,'support','0.6')
    shot(app,'trees')
    select(app,'select[aria-label="Tree analysis"]','treetrace')
    app.wait("document.querySelector('table[aria-label=\"Tree chain\"]')")
    field(app,'pairs',10)
    shot(app,'treetrace')
    rec['treetrace']={'support':.6,'pairs':10}
    navigate(app,'Monitor')
    field(app,'complete',1000)
    app.button('Pause')
    def append(i):
        with first.open('a') as f:
            print(i*1000,67580,-300,3.0,504,.03,sep='\t',file=f,flush=True)
    append(1000)
    time.sleep(1.25)
    field(app,'complete',1000)
    app.button('Resume')
    field(app,'complete',1001)
    app.button('Pause')
    shot(app,'monitor')
    append(1001)
    time.sleep(1.25)
    field(app,'complete',1001)
    target=d/'snapshot.json'
    rec['snapshot']=export(app,{'Primary output':target})
    assert json.loads(target.read_bytes())['chains'][0]['complete']==1001
    field(app,'complete',1002)
    navigate(app,'Settings')
    shot(app,'settings')
    navigate(app,'Traces')
    field(app,'column','rate')
    app.do('/window/rect',{'width':800,'height':550})
    app.wait('innerWidth<850')
    app.click('[aria-label="Toggle properties"]')
    shot(app,'minimum')
    rec['minimum']=app.eval('[innerWidth,innerHeight,document.documentElement.scrollWidth]')
    assert rec['minimum'][0]==rec['minimum'][2]
    rec['screenshots']={f.name:sha(f) for f in sorted(app.folder.glob('*.png'))}


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--desktop',type=Path,default=Path('apps/desktop/src-tauri/target/release/sophy-desktop'))
    p.add_argument('--cli',type=Path,default=Path('target/release/sophy'))
    o=p.parse_args()
    assert __debug__
    o.out.mkdir(parents=True,exist_ok=False)
    with tempfile.TemporaryDirectory(dir='scratch') as tmp, Native(o.desktop,o.out) as app:
        rec=dict(status='FAIL',desktop_sha256=sha(o.desktop),cli_sha256=sha(o.cli),startup_s=app.startup_s)
        try:
            controls(app,o.cli,Path(tmp),rec)
            rec['status']='PASS'
        except BaseException:
            print('at',app.eval("document.querySelector('h1')?.textContent"),
                  'labels',app.eval("Array.from(document.querySelectorAll('[role=dialog] input'),x=>x.ariaLabel)"))
            app.shot('failure')
            raise
        finally:
            write(o.out/'summary.json',rec)
    print('native desktop controls',rec['status'])


if __name__=='__main__': main()
