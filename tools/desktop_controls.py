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
import traceback
import xml.etree.ElementTree as ET

from desktop_driver import Native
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


TOOLS = {
    'Combine':'LogCombiner', 'Traces':'Tracer', 'Trees':'TreeAnnotator',
    'Estimates':'LogAnalyzer', 'Monitor':'Live Monitor', 'Demography':'Demography',
    'Settings':'Settings',
}


def verify_rail(app):
    assert app.eval("document.querySelectorAll('nav').length===1 && !!document.querySelector('.sp-brand[data-screen=Dashboard]')")
    pairs=app.eval("Array.from(document.querySelectorAll('nav [data-screen]'),x=>[x.dataset.screen,x.getAttribute('aria-label')])")
    assert pairs==[list(item) for item in TOOLS.items()],pairs
    return list(TOOLS.values())


def navigate(app,name):
    if name in ('Distributions','Diagnostics'):
        navigate(app,'Traces')
        app.wait("document.querySelector('.tracer-advanced select')")
        app.js("""const select=document.querySelector('.tracer-advanced select');
                select.value=arguments[0]; select.dispatchEvent(new Event('change',{bubbles:true}))""",name)
    elif name=='Dashboard':
        app.click('.sp-brand[data-screen=Dashboard]')
    else:
        assert name in TOOLS
        app.click(f'nav [data-screen={name}]')
        app.wait(f"document.querySelector('nav [data-screen={name}][aria-current=page]')")
    app.wait(f"document.querySelector('.sp-app[data-screen-active={name}]')")


def trace_tab(app,tab='trace'):
    assert tab in ('trace','marginal','joint','estimates')
    app.wait("!document.querySelector('[role=dialog]') && document.querySelector('#trace[data-tab]')")
    if app.eval("document.querySelector('#trace').dataset.tab")!=tab:
        app.click(f'[role=tab][data-tracer-tab={tab}]')
    app.wait(f"document.querySelector('#trace[data-tab={tab}]')")


def shot(app,name):
    # Titles with absolute paths are never opened or captured. Desktop inputs are synthetic.
    xdo('mousemove','--window',find('Sophy'),9,9)
    time.sleep(.35)
    assert not app.eval("document.body.innerText.includes('/home/') || !!document.querySelector('[role=dialog]')")
    app.shot(name)
    print('screen',name,flush=True)


def review(app, expected, *, malformed=False):
    app.wait("document.querySelectorAll('.review-file').length==="+str(len(expected)))
    if malformed:
        app.wait("document.querySelector('.review-file [role=alert]')")
        select(app, '.review-file select','logs')
    assert app.eval("Array.from(document.querySelectorAll('.review-file select'),x=>x.value)") == expected
    app.wait("[...document.querySelectorAll('button')].some(b=>b.textContent==='Import files' && !b.disabled)")
    app.button('Import files')
    app.wait("!document.querySelector('[role=dialog]')")


def inspector(app,opened=True):
    if app.eval("!!document.querySelector('[data-testid=inspector]')") != opened:
        app.click('[aria-label="Toggle properties"]')
    app.wait("!!document.querySelector('[data-testid=inspector]')==="+json.dumps(opened))


def visible_click(app,selector):
    app.wait(f"""(()=>{{const el=document.querySelector({json.dumps(selector)});
        if(!el || el.disabled) return false;
        const r=el.getBoundingClientRect();
        return r.height>0 && el.contains(document.elementFromPoint(r.left+r.width/2,r.top+r.height/2))}})()""")
    app.click(selector)


def counts(app,*expected):
    trace_tab(app)
    def check(field,values):
        app.wait(f"""JSON.stringify(Array.from(document.querySelectorAll('#rows td[data-field={field}]'),
                    x=>Number(x.dataset.value)))===JSON.stringify({json.dumps(values)})""")
    check('retained',expected)
    app.wait("!document.querySelector('button[aria-label=Export]').disabled")
    if not app.eval("document.querySelector('#analysis').dataset.detail==='open'"):
        app.click('#detail')
    app.wait("document.querySelector('#analysis').dataset.detail==='open'")
    visible_click(app,'#more button[aria-pressed=false]')
    check('count',expected)
    check('missing',[0]*len(expected))
    visible_click(app,'#more button[aria-pressed=true]')
    check('retained',expected)


def svg_input(app):
    target='#traces .ice-trace-row'
    x,y,width,height=app.js("""const rect=document.querySelector(arguments[0]+' svg').getBoundingClientRect();
        return [rect.x,rect.y,rect.width,rect.height].map(Math.round)""",target)
    assert width>100 and height>60
    w=find('Sophy')
    xdo('mousemove','--window',w,x+width//2,y+height//2)
    app.wait("document.querySelector('#traces .ice-point')?.textContent.includes('State ')")
    probe=app.eval("document.querySelector('#traces .ice-point').textContent")
    state,value=probe.rsplit('State ',1)[1].split(' · ')
    assert int(state)%1000==0 and 0<=int(state)<1000000
    assert float(value)==2.1+int(state)//1000/1000
    xdo('mousemove','--window',w,10,10)
    app.wait("!document.querySelector('#traces .ice-point')")
    app.click('[aria-label="Expand traces"]')
    app.wait("document.querySelectorAll('dialog .ice-trace-row svg').length===2")
    app.wait("document.querySelector('dialog .ice-trace-row svg').getBoundingClientRect().width>"+str(width))
    app.click('dialog [aria-label=Close]')
    ready(app)
    return dict(size=[width,height],probe=probe,expanded=True)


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
    app.click('[aria-label="Project menu"]')
    app.click('section.file-menu button:nth-of-type(3)')
    app.wait('document.querySelector(\'[aria-label="Project path"]\')')
    app.type(label,path.resolve())
    app.button('Save project')
    ready(app)
    contents=json.loads(path.read_bytes())
    assert contents['format']=='sophy-project' and contents['version']==1
    assert 0<path.stat().st_size<16384 and '67580' not in path.read_text()
    app.type('[data-testid=burn-in]',30)
    counts(app,700,637)
    def restore(p):
        app.click('[aria-label="Project menu"]')
        app.click('section.file-menu button:nth-of-type(2)')
        app.wait('document.querySelector(\'[aria-label="Project path"]\')')
        app.type(label,p.resolve())
        app.button('Open project')
    broken=d/'new-version.json'
    write(broken,dict(contents,version=100))
    restore(broken)
    app.wait('document.querySelector("[role=dialog]")?.textContent.includes("expected a Sophy v1 project")')
    app.button('Cancel')
    ready(app)
    counts(app,700,637)
    restore(path)
    ready(app)
    counts(app,800,728)
    inspector(app)
    assert app.eval("document.querySelector('[data-testid=burn-in]').value")=='20'
    return dict(bytes=path.stat().st_size,sha256=sha(path),rejected_unknown=True,restored=True)


def export(app,targets):
    app.wait("!document.querySelector('button[aria-label=Export]').disabled")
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
    app.do('/window/rect',{'width':1440,'height':900})
    app.wait('innerWidth===1440')
    rec['tools']=verify_rail(app)
    rec['navigation']=['Dashboard']
    def visit(app,name):
        navigate(app,name)
        if name not in rec['navigation']:rec['navigation'].append(name)
    shot(app,'dashboard')
    first=d/'chain-one.log'
    second=d/'chain two.log'
    log_file(first,1000,0)
    log_file(second,910,15)
    rec['generated_inputs']=[sha(first),sha(second)]
    pick(app,first)
    review(app,['logs'])
    counts(app,900)
    rec['navigation'].append('Traces')
    rec['picker']=True
    drop(second)
    review(app,['logs'])
    counts(app,900,819)
    rec['xdnd']=True
    inspector(app)
    app.click('[aria-label="Remove chain two.log"]')
    counts(app,900)
    broken=d/'malformed.log'
    broken.write_text('state\tnumMuts\nBAD\t1\n')
    drop(broken)
    review(app,['logs'],malformed=True)
    app.wait("document.querySelector('#traces .ice-empty button')?.textContent==='Retry'")
    assert app.eval("document.querySelector('#traces .ice-empty span').textContent.toLowerCase().includes('state')")
    inspector(app)
    app.click('[aria-label="Remove malformed.log"]')
    ready(app)
    counts(app,900)
    rec['remove_and_recover']=True
    drop(second)
    review(app,['logs'])
    counts(app,900,819)
    inspector(app)
    app.type('[data-testid=burn-in]',20)
    counts(app,800,728)
    app.click('[aria-label="Override chain burn-in"]')
    select(app,'.sources select[aria-label="Burn-in unit"]','samples')
    app.type('[data-testid=chain-burn-in]',50)
    counts(app,950,728)
    select(app,'.sources select[aria-label="Burn-in unit"]','')
    counts(app,800,728)
    rec['per_chain_removal']=[950,728]
    rec['project']=project(app,d)
    box=app.js("""return [...document.querySelectorAll('.inspector label')].find(
      e=>e.textContent.includes('Use equal chain prefixes')).querySelector('input')""")
    app.do('/element/'+next(iter(box.values()))+'/click',{})
    app.wait("Number(document.querySelector('#rhatValue')?.dataset.value)>0")
    rec['rhat']=app.eval("document.querySelector('#rhatValue').dataset.value")
    inspector(app,False)
    app.type('[aria-label="Find parameter"]','rootHeight')
    app.wait("document.querySelectorAll('#parameterList [data-column]').length===1")
    app.click('#parameterList [data-column=rootHeight]')
    app.wait("document.querySelector('#traceHeading')?.title==='rootHeight'")
    app.click('[aria-label="Clear search"]')
    counts(app,800,728)
    shot(app,'traces')
    rec['svg_input']=svg_input(app)
    select(app,'select[aria-label=Appearance]','dark')
    app.wait("document.querySelector('.sp-app').dataset.theme==='dark'")
    app.click('button[aria-label="View settings"]')
    app.button('Publication figure')
    app.wait("document.querySelector('.figure img')?.naturalWidth>0")
    app.type('[aria-label="Filter parameters"]','rootHeight')
    app.wait("document.querySelectorAll('.param-name').length===1")
    app.click('.param-name')
    app.click('[aria-label="Clear filter"]')
    app.wait('document.querySelector(\'[aria-label="Include rate"]\')')
    app.click('[aria-label="Include rate"]')
    for name in ['rootHeight','rate']:
        app.wait(f"""document.querySelector('[aria-label="Include {name}"][aria-checked=true]')""")
    app.wait("document.querySelector('.figure img')?.naturalWidth>0")
    shot(app,'vector')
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
    app.click('[aria-label="Interactive result"]')
    app.wait("document.querySelector('#parameterList [data-column=rootHeight]')")
    app.click('#parameterList [data-column=rootHeight]')
    counts(app,800,728)
    # Rebuild the pair through the native modifier gesture. Multi-parameter
    # Trace has several tracks and no single-parameter Detail table.
    x,y=app.js("""const e=document.querySelector('#parameterList [data-column=rate]');
                    const r=e.getBoundingClientRect(); return [Math.round(screenX+r.left+20),
                      Math.round(screenY+r.top+r.height/2)]""")
    xdo('mousemove',x,y,'keydown','Control_L')
    try:xdo('click','1')
    finally:xdo('keyup','Control_L')
    app.wait("document.querySelectorAll('#parameterList [aria-selected=true]').length===2")
    visit(app,'Estimates')
    field(app,'column','populationSize')
    shot(app,'estimates')
    visit(app,'Distributions')
    field(app,'column','rootHeight')
    rec['chart']=chart_input(app)
    select(app,'select[aria-label="Distribution"]','scatter')
    field(app,'column','rate')
    shot(app,'distribution')
    visit(app,'Diagnostics')
    select(app,'select[aria-label="Detail table"]','acf')
    field(app,'lag',0)
    shot(app,'diagnostics')
    visit(app,'Demography')
    app.wait("document.querySelector('table[aria-label=History]')")
    shot(app,'history')
    select(app,'select[aria-label="History table"]','0')
    app.wait("document.querySelector('table[aria-label=Grid]')")
    visit(app,'Combine')
    app.wait("document.querySelector('table[aria-label=Selection]')")
    app.button('Mappings')
    app.wait("document.querySelector('table[aria-label=Mapping]')")
    shot(app,'combine')
    merged=d/'merged.log'
    rec['merged']=export(app,{'Primary output':merged})
    merged_result=sp.run([cli,'analyse','--burnin-samples','0',merged],capture_output=True,check=True)
    assert {r['count'] for r in json.loads(merged_result.stdout)}=={1528}
    visit(app,'Trees')
    trees=[Path('tests/fixtures/inputs')/n for n in ('part1.trees','part2.trees')]
    drop(*trees)
    review(app,['trees','trees'])
    field(app,'support','0.6')
    shot(app,'trees')
    select(app,'select[aria-label="Tree analysis"]','treetrace')
    app.wait("document.querySelector('table[aria-label=\"Tree chain\"]')")
    field(app,'pairs',10)
    shot(app,'treetrace')
    rec['treetrace']={'support':.6,'pairs':10}
    visit(app,'Monitor')
    def complete(n):
        app.wait(f"document.querySelector('#live strong[data-complete]')?.dataset.complete==='{n}'")
        assert app.eval("document.querySelector('#live strong[data-complete]').title")==str(n)
    def updates(action):
        selector='button[aria-label="'+action+' updates"]'
        app.wait(f"document.querySelector('{selector}:enabled')")
        app.click(selector)
        app.wait(f"!document.querySelector('{selector}')")
    complete(1000)
    updates('Pause')
    def append(i):
        with first.open('a') as f:
            print(i*1000,67580,-300,3.0,504,.03,sep='\t',file=f,flush=True)
    append(1000)
    time.sleep(1.25)
    complete(1000)
    updates('Resume')
    complete(1001)
    updates('Pause')
    shot(app,'monitor')
    append(1001)
    time.sleep(1.25)
    complete(1001)
    target=d/'snapshot.json'
    rec['snapshot']=export(app,{'Primary output':target})
    assert json.loads(target.read_bytes())['chains'][0]['complete']==1001
    complete(1002)
    app.button('Details')
    field(app,'complete',1002)
    app.button('Live overview')
    complete(1002)
    rec['live_counts']=[1000,1000,1001,1001,1002]
    visit(app,'Settings')
    shot(app,'settings')
    visit(app,'Traces')
    app.wait("document.querySelector('#parameterList [data-column=rate]')")
    app.click('#parameterList [data-column=rate]')
    app.wait("document.querySelector('#traceHeading')?.title==='rate'")
    counts(app,802,728)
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
    with tempfile.TemporaryDirectory(dir='scratch') as tmp, Native(o.desktop,Path(tmp)) as app:
        rec=dict(status='FAIL',desktop_sha256=sha(o.desktop),cli_sha256=sha(o.cli),startup_s=app.startup_s)
        try:
            controls(app,o.cli,Path(tmp),rec)
            rec['status']='PASS'
        except BaseException as error:
            frames=traceback.extract_tb(error.__traceback__)
            rec['error']=dict(type=type(error).__name__,frames=[[f.name,f.lineno] for f in frames],
                              condition=next((f.line for f in reversed(frames)
                                              if Path(f.filename).name=='desktop_controls.py'), ''))
            classes=['intercepted','not interactable','no such element','stale element','invalid state','not found']
            rec['error']['detail']=next((c for c in classes if c in str(error)),'')
            if not app.eval("document.body.innerText.includes('/home/') || !!document.querySelector('[role=dialog]')"):
                shot(app,'failure')
            print('FAIL',rec['error'])
            raise SystemExit(1) from None
        finally:
            for image in app.folder.glob('*.png'):
                (o.out/image.name).write_bytes(image.read_bytes())
            write(o.out/'summary.json',rec)
    print('native desktop controls',rec['status'])


if __name__=='__main__': main()
