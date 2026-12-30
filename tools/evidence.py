#!/usr/bin/env python3
"""Join observed artefacts to the immutable baseline and validate every release binding.

No inferred passes from command counts. Check binaries, original receipts and exported
files before writing a per-requirement record. Run check_release.py independently next.
"""
import argparse
import csv
import json
import math
from pathlib import Path
import re
import statistics
from collections import Counter,defaultdict
from types import SimpleNamespace

from acceptance import CLI,DESK,CORE,E,LOGS,ORACLE,REPORT,GUI_WORKLOADS,check_candidate,read,require,stage_list
from check_release import snapshot
from measure import save,sha
from entry_evidence import LIMITS
from platform_output import COMMANDS, check_output, guard_comparison

S=Path('specs')
COLUMNS='id status commit evidence sha256'.split()
BENCH=E/'bench'


def table(path):
    with path.open(encoding='utf8',newline='') as stream:
        return list(csv.DictReader(stream,delimiter='\t'))


def by_id(rows):
    d={r['id']:r for r in rows}
    require(d and len(d)==len(rows) and all(d),'duplicate or missing IDs')
    return d


def write_table(path,rows,fields=COLUMNS):
    with path.open('x',encoding='utf8',newline='') as stream:
        out=csv.DictWriter(stream,delimiter='\t',lineterminator='\n',fieldnames=fields)
        out.writeheader()
        out.writerows(rows)


def ref(path,expected=None):
    p=Path(path)
    require(not p.is_absolute() and '..' not in p.parts and p.resolve()==Path.cwd()/p and p.is_file()
            and p.stat().st_size>0,'missing or non-local evidence '+str(p))
    digest=sha(p)
    require(expected is None or expected==digest,'evidence changed '+str(p))
    return dict(path=str(p),sha256=digest)


def passed(path):
    doc=read(path)
    require(doc['status']=='PASS','failed report '+str(path))
    return doc


def verify_row(r):
    require(r['status']=='PASS',r['id'])
    evidence=ref(r['evidence'],r['sha256'])
    doc=passed(Path(evidence['path']))
    require(doc['id']==r['id'],'record identity changed')
    return doc


def index(path):
    return by_id([json.loads(s) for s in path.read_text().splitlines()])


def positive(value):
    return type(value) in (int,float) and math.isfinite(value) and value>0


def json_lines(path):
    return [json.loads(line) for line in path.read_text().splitlines() if line.startswith('{')]


def read_stage(name,head):
    path=LOGS/(name+'.json')
    s=passed(path)
    require(s['stage']==name and s['commit']==head and s['exit']==s['expected']
            and not any(s['memory_events'].values()) and positive(s['peak_bytes']),name)
    ref(s['log'],s['sha256'])
    return dict(stage=name,receipt=ref(path),argv=s['command'],elapsed_s=s['seconds'],
                stdout_and_stderr=dict(path=s['log'],sha256=s['sha256']),exit=s['exit'])


def check_platform(head):
    native=passed(E/'platform.json')
    require(native['offline'] and native['desktop'] and native['os']=='Linux','need offline Linux native build')
    for p,h in native['locks'].items():ref(p,h)
    require(all(s['exit']==0 for s in native['steps']) and len(native['examples'])==7,'build sequence incomplete')
    for binary in (CLI,DESK):
        ref(binary,native['artifacts'][binary.name]['sha256'])
    log=(LOGS/'platform.log').read_text()
    tests=defaultdict(list)
    for i,line in enumerate(log.splitlines(),1):
        match=re.fullmatch(r'test (\S+) \.\.\. ok',line)
        if match:
            name=match[1]
            tests[name.split('::')[-1]].append(dict(test=name,line=i))
    totals=re.findall(r'test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored;',log)
    require(sum(int(n) for n,_,_ in totals)==sum(map(len,tests.values()))>=216
            and all(int(f)==int(m)==0 for _,f,m in totals),'Rust test totals or ignored tests')
    frontend=re.search(r'Tests\s+(\d+) passed \((\d+)\)',log)
    require(frontend and int(frontend[1])==int(frontend[2])>=39,'desktop tests')
    result=dict(commit=head,os=native['os'],arch=native['arch'],rust_tests=sum(map(len,tests.values())),
                ui_tests=int(frontend[1]),examples=len(native['examples']),profile='release',
                build=ref(E/'platform.json'),log=ref(LOGS/'platform.log'),
                cli=ref(CLI),desktop=ref(DESK),core=ref(CORE),runtime=ref(ORACLE/'upstream-runtime.json'))
    return tests,result


def upstream(head):
    d=passed(REPORT/'entry-summary.json')
    ref(REPORT/'entries.tsv',d['entries_sha256'])
    ref(REPORT/'discovery.tsv',d['discovery_sha256'])
    ref(REPORT/'entry-negative.json',d['negative_controls']['sha256'])
    negative=passed(REPORT/'entry-negative.json')
    require(len(negative['cases'])>=8 and all(x['original_unchanged'] for x in negative['cases']),'negative controls')
    entries=by_id(table(REPORT/'entries.tsv'))
    discovered=by_id(table(REPORT/'discovery.tsv'))
    require(set(entries)==set(discovered) and len(entries)==d['passed']==d['total']>=379 and not d['failed']
            and d['commit']==head and len(d['groups'])==7,'entry totals')
    for r in entries.values():
        doc=verify_row(r)
        require(doc['commit']==r['commit']==head and doc['discovery_sha256']==d['discovery_sha256'],r['id'])
    src=read(ORACLE/'upstream-runtime.json')
    require(src['git']==head and src['upstream_lock']==sha(REPORT/'upstream.lock.tsv'),'upstream build')
    for stage in ('sources','trace','history','replay','tree','ess','io','inventory','decimal','reader','audit','real','additional','pty'):
        process=read(ORACLE/'commands'/(stage+'.json'))
        require(process['commit']==head and process['exit']==0,'oracle stage '+stage)
        ref(process['log'],process['sha256'])
    for p,h in read(ORACLE/'build.json').items():ref(p,h)
    trace=read(ORACLE/'trace-ref/summary.json')
    history=read(ORACLE/'history/summary.json')
    io=read(ORACLE/'io/summary.json')
    decimal=read(ORACLE/'decimal/summary.json')
    tree=read(ORACLE/'tree-ref/totals.json')
    trees=read(ORACLE/'tree-ref/cases.json')
    ess=read(ORACLE/'ess-ref/cases.json')
    require(not trace['failed'] and not history['failed'] and trace['compared']>=40873
            and history['comparisons']>=13019,'statistical references')
    require(len(io['verified'])>=118 and not io['mismatches'] and decimal['verified'],'IO comparisons')
    require(tree['PASS']==len(trees)>=127 and all(x['comparison']['status']=='PASS' for x in trees),'tree comparisons')
    require(len(ess)>=7 and all(x['comparison']['status']=='PASS' for x in ess),'Delphy tree ESS')
    return entries,dict(groups=d['groups'],discovery_sha256=d['discovery_sha256'],
            observations=trace['observations'],trace_values=trace['compared'],trace_abs=trace['worst_absolute_error'],
            history_values=history['comparisons'],history_checks=history['checks'],io=len(io['verified']),
            decimal_inputs=decimal['input_rows'],decimal_modes=len(decimal['trials']),tree=tree,
            ess_cases=len(ess),tree_scaled=max(t['comparison'].get('max_scaled',0) for t in trees),
            negative_controls=len(negative['cases']),reachability=d['unavailable_annotations'])


def parity(folder,desktop,env):
    pty=index(folder/'cases.jsonl')
    gui=index(desktop/'cases.jsonl')
    require(set(pty)==set(gui) and len(pty)>=501,'unmatched terminal and native matrix')
    for group in (folder,desktop):
        counts=read(group/'summary.json')
        require(counts['checked']==counts['passed']==len(pty) and not counts['failed'],str(group))
    result={}
    scopes=Counter()
    for key,r in pty.items():
        source=verify_row(r)
        g=gui[key]
        view=verify_row(g)
        require(view['source_sha256']==r['sha256'] and view['desktop_sha256']==env['desktop']['sha256'],key)
        require(source['tui_exit']==0 and source['terminal_restored'] and source['events'],key)
        require(source['build']['exe']==env['cli']['sha256'] and source['build']['core']==env['core']['sha256'],key)
        home=Path(r['evidence']).parent
        for event in source['events']:
            ref(home/event['frame'],event['sha256'])
        observed=source.get('outputs',{})
        if observed:
            require(observed['cli']==observed['core']==observed['tui']==view['output_sha256'],key)
            for member,digest in observed['cli'].items():
                for chan in ('cli','core','tui'):
                    ref(home/chan/member,digest)
                ref(Path(g['evidence']).parent/'files'/member,digest)
        elif 'output_sha256' in view:
            require(not view['output_sha256'],key)
        if source['kind']=='trace-extra':
            ref('tools/trace_extra.py',source['independent']['driver_sha256'])
        if source['kind']=='io-extra':
            ref('tools/io_extra.py',source['oracle_sha256'])
        scopes[view['scope']]+=1
        result[key]=dict(case=key,scope=view['scope'],argv=source.get('source_arguments'),
            inputs=source.get('input_sha256'),outputs=observed.get('cli'),terminal_and_core=ref(r['evidence'],r['sha256']),
            desktop=ref(g['evidence'],g['sha256']))
    require(sum(bool(x['outputs']) for x in result.values())>=428,'missing numerical exports')
    return result,dict(scopes)


def real_inputs(head,env):
    pairs=read(ORACLE/'io-audit/summary.json')
    require(pairs['source_pairs']==len(pairs['files'])>0 and not pairs['failed'],'missing real pairs')
    for dataset,digest in pairs['files'].items():ref(ORACLE/'io-audit'/(dataset+'.json'),digest)
    groups={s['group']:s for s in read(ORACLE/'real.json')}
    require(set(groups)=={'MT','Y'},'missing real group')
    for d in groups.values():
        require(d['verified'] and d['readback'] and d['chains'] and d['commit']==head
                and d['binary']==env['cli']['sha256'],'invalid real comparison')
        require(sum(x['log_count'] for x in d['chains'])==d['merged_rows'] and
                sum(x['tree_count'] for x in d['chains'])==d['merged_trees'],'real merge')
        require(all(0<=x['max_scaled_error']<=1e-10 for x in d['chains']),'real statistics')
    additional=read(ORACLE/'additional.json')
    require(additional['verified'] and not additional['failures']
            and additional['reference_pairs']==pairs['source_pairs']==11
            and additional['tools'][CLI.name]==env['cli']['sha256']
            and additional['additional_pairs']==len(additional['sources'])
            and all(x['verified'] and x['monitor']['pairing_verified'] for x in additional['sources'].values())
            and sorted(k for g in additional['groups'] for k in g['sources'])==sorted(additional['sources'])
            and all(g['verified'] and g['readback'] and g['commit']==head and
                    g['binary']==env['cli']['sha256'] for g in additional['groups']), 'additional real outputs')
    return dict(pairs=pairs['source_pairs'],totals=pairs['totals'],groups=groups,
                extra_pairs=additional['additional_pairs'],extra_totals=additional['totals'],
                additional=ref(ORACLE/'additional.json'))


def terminal():
    data,=json_lines(LOGS/'pty-live.log')
    lat=sorted(data['samples_ms'])
    p95=lat[math.ceil(.95*len(lat))-1]
    require(len(lat)==data['n']>=100 and data['appended']>0 and data['chains']>=2
            and all(positive(v) for v in lat) and p95==data['p95_ms']<=100,'interactive latency')
    require(data['zoom']==[2,4,2,1] and all(data[k] for k in
        'resize help command raw_toggle restored cutoff_replay paused_file_export'.split()),'terminal controls')
    smoke=(LOGS/'pty-smoke.log').read_text()
    require(all(action+' PTY replay OK' in smoke for action in ('analyse','annotate')),'terminal smoke test')
    root=E/'pty-workflow'
    report=read(root/'summary.json')
    require(report['status']=='PASS' and report['exe']==sha(CLI)
            and report['driver']==sha(Path('tools/tui_workflow.py')), 'terminal workflow identity')
    events=0
    for scenario in ('monitor','paste','rawpaths','trace','manual'):
        session=report[scenario]
        require(session['terminal_restored'] and session['tui_exit']==0 and session['events'], 'terminal restoration')
        for event in session['events']:
            frame=root/scenario/event['frame']
            ref(frame,event['sha256'])
            text=frame.read_text()
            require(all(s in text for s in event['visible']) and all(s not in text for s in event['absent']),
                    'terminal screen contents')
            events+=1
    require(events>=88 and [Path(p).name for p in report['rawpaths']['ordered_inputs']]
            ==['chain-1.log','chain-2.log'],'terminal workflow coverage')
    data['workflow']=dict(events=events,summary=ref(root/'summary.json'))
    gallery=E/'terminal-gallery'
    capture=read(gallery/'screens.json')
    require(capture['executable']==report['exe'] and capture['driver']==sha(Path('tools/tui_screens.py'))
            and capture['inputs']['retained']==8827 and capture['inputs']['parameters']==77
            and len(capture['screens'])>=27 and int(capture['recording']['nb_frames'])>=192,
            'terminal gallery')
    for key,item in capture['screens'].items(): ref(gallery/(key+'.png'),item['sha256'])
    data['workflow'].update(gallery=ref(gallery/'screens.json'),
                            video=ref(gallery/'live-monitor.mp4',capture['recording']['sha256']))
    return {k:v for k,v in data.items() if k!='samples_ms'}


def windows_terminal(exe):
    root=E/'windows-terminal'
    report=passed(root/'summary.json')
    require(report['exe']==exe and report['replayed_parameters']==77 and
            report['source']==sha(Path('tools/windows_terminal.c')) and
            report['driver']==sha(Path('tools/windows_terminal.py')),'Windows terminal identity')
    events=0
    for scenario in ('monitor','trace','raw','lf','bracket','quoted','arrays'):
        session=report[scenario]
        require(session['restored'] and session['exit']==0 and session['events'],'ConPTY restoration')
        if scenario not in ('monitor','trace'):
            require([p.rsplit('\\',1)[-1] for p in session['ordered_inputs']]==['chain-1.log','chain-2.log'],
                    'Windows path order')
        for event in session['events']:
            frame=root/scenario/event['screen']
            ref(frame,event['sha256'])
            text=frame.read_text()
            require(all(s in text for s in event['expected']) and all(s not in text for s in event['absent']),
                    'ConPTY screen contents')
            events+=1
    require(events>=48,'Windows terminal workflow coverage')
    return dict(events=events,summary=ref(root/'summary.json'))


def endurance():
    frames=json_lines(LOGS/'endurance.log')
    last=frames[-1]
    require(last['t']>=7200 and last['completed'] and last['cancel']==130,'two-hour cancellation')
    cut=frames[-2]
    require(cut['tail_excluded'] and cut['restart_isolated'] and cut['offline_checks']>=90,'offline monitor replay')
    quiet=frames[-3]
    require(quiet['idle_intervals']>=6 and quiet['verified_idle_seconds']>=350 and quiet['unexpected_access']==0,
            'idle inotify checks')
    samples=[r for r in frames if 'phase' in r]
    require(len(samples)>=110 and {r['phase'] for r in samples}=={'append','idle'},'monitor sampling')
    # Consecutive events can round to the same 0.1 ms timestamp.
    require(all(a['t']<=b['t'] for a,b in zip(frames,frames[1:])),'monitor sample order')
    return dict(completion=last,cutoffs=cut,idle=quiet,samples=len(samples),
                peak={k:max(d[k] for d in samples) for k in ['rss_kib','fd','cpu_s','queue_high','temporary_bytes']})


def fuzz(head):
    result={}
    for name in ('log','tree'):
        folder,=(REPORT/'fuzz').glob(name+'-*')
        require((folder/'commit').read_text().strip()==head,'fuzz candidate changed')
        log=(folder/'run.log').read_text(errors='replace')
        done=re.search(r'^#(\d+)\s+DONE\s+cov: (\d+) ft: (\d+) corp: (\d+)/',log,re.M)
        secs=re.search(r'^Done (\d+) runs in (\d+) second',log,re.M)
        stat=re.search(r'^stat::number_of_executed_units:\s+(\d+)',log,re.M)
        require(done and secs and stat and done[1]==secs[1]==stat[1] and int(secs[2])>=1800
                and all(int(value)>0 for value in done.groups()),'short or incomplete fuzzer '+name)
        result[name]=dict(executions=int(done[1]),coverage=int(done[2]),features=int(done[3]),inputs=int(done[4]),
                   seconds=int(secs[2]),log=ref(folder/'run.log'),corpus=ref(folder/'corpus.tar.gz'))
    return result


def engineering(head,env):
    cases=passed(E/'host/summary.json')
    require(cases['commit']==head and cases['exe_sha256']==env['cli']['sha256'] and not cases['failed']
            and cases['total']==cases['passed']==len(cases['cases'])>=89,'host tests')
    ref(cases['driver'],cases['driver_sha256'])
    mapping=defaultdict(list)
    known=by_id(table(S/'requirements.tsv'))
    for key,r in by_id(cases['cases']).items():
        d=verify_row(r)
        require(d['commit']==head and not d['differences'] and d['exe_sha256']==cases['exe_sha256']
                and r['checks']==len(d['checks'])>0,'host '+key)
        for req in d['requirements']:
            require(req in known,'unknown host requirement '+req)
            mapping[req].append(r)
    schema=passed(E/'schemas/summary.json')
    validator=schema['runtime']
    require(validator['isolated'] and validator['packages']['jsonschema']
            and validator['draft']=='https://json-schema.org/draft/2020-12/schema'
            and schema['checks']['meta_schema']==4,'schema validator and draft')
    require(schema['executable_sha256']==env['cli']['sha256'] and len(schema['examples'])==7
            and len(schema['commands'])>=122,'schemas')
    for p,h in schema['input_sha256'].items():ref(p,h)
    fig=passed(E/'figures/summary.json')
    require(fig['executable_sha256']==env['cli']['sha256'] and fig['cases']==len(fig['results'])>=39
            and fig['coordinates']>=5906 and fig['numeric_checks']>=9357 and fig['negative_controls']>=3
            and fig['detected_faults']>=8 and not fig['failed'],'figures')
    return mapping,dict(host_cases=cases['total'],checks=cases['checks'],schemas=schema['checks'],
        figures={k:fig[k] for k in 'cases coordinates numeric_checks negative_controls detected_faults'.split()})


def publication_checks(engine):
    base=E/'publication'
    summary=passed(base/'summary.json')
    report=read(base/'report.json')
    ref(base/'report.json',summary['sha256'])
    ref('apps/desktop/tests/publication-browser.mjs',summary['driver'])
    hashes=report['hashes']
    require(summary['engine']==engine==hashes['engine'] and not report['errors']
            and hashes['bundle']['index.html']==summary['frontend'],'publication build')
    ref('crates/trace/assets/figure-style.json',hashes['style'])
    for name,h in hashes['bundle'].items():
        ref(Path('apps/desktop/dist')/name,h)
    seen=set()
    panels=operations=0
    for case in report['cases']:
        name=case['theme']+'-'+case['name']
        require(name==Path(name).name and name not in seen and case['preview']==case['svg']
                and set(case['angles'])<={-90,0,90},'publication preview '+name)
        seen.add(name)
        for suffix,record in [('',case),('-interactive',case['interactive'])]:
            for ext,key in [('png','screen'),('svg','svg'),('pdf','pdf')]:
                ref(base/(name+suffix+'.'+ext),record[key])
            require(record['panels'],'no exported panel '+name)
            for pane in record['panels']:
                require(pane['rect'][2:]==pane['pdfRect'][2:] and
                        pane['rect'][2]==pane['rect'][3]>0 and pane['operations']>0,'non-square panel '+name)
                operations+=pane['operations']
                panels+=1
    expected='trace trace-overlay trace-no-burn trace-chain2 estimates-chain2 density density-paged '
    expected+='histogram violin box scatter frequencies conditional correlation'
    require({t+'-'+name for t in ['light','dark'] for name in expected.split()}<=seen,'missing export view')
    metrics=dict(cases=len(seen),svgPdfPairs=2*len(seen),panels=panels,operations=operations,maxPdfEdgeDifference=0)
    require(metrics==report['summary'] and all(summary[k]==v for k,v in metrics.items())
            and panels>=64 and operations>=2812,'incomplete comparison of rendered layers and PDFs')
    return dict(summary=ref(base/'summary.json'),**metrics)


def interface_timings(desktop,cli):
    from ui_performance_report import summarise
    from ui_performance_compare import pooled,selection
    base=E/'ui-timing'
    paths=sorted(base.glob('ui-*.json'))
    series=summarise(paths)
    names=[f'ui-after-{axis}-{burn}' for axis,burn in GUI_WORKLOADS]
    controls=[name.replace('ui-after-','ui-tracer-') for name in names if 'segments' not in name]
    require({p.stem for p in paths}==set(names+controls),'missing native input comparison')
    for p in paths:
        doc=read(p)
        source=doc['input']
        key='-'.join([source['axis'],str(source['retained']),doc['app']])
        require(p.stem=='ui-'+doc['app']+'-'+source['axis']+'-'+str(source['removed_per_file']),
                'wrong timing record')
        for tool,digest in doc['drivers_sha256'].items():
            ref(Path('tools')/tool,digest)
        if doc['app']=='after':
            require(doc['client']['desktop_sha256']==desktop and doc['client']['cli_sha256']==cli
                    and doc['drag']['during_drag_commands']==[] and doc['drag']['before_release_opens']==0
                    and all(series[key][phase]['opens']==0 for phase in ('trace','estimates')),
                    'cached parameter selection or drag reopened a log')
        else:
            ref('references/releases/lib/tracer.jar',doc['client']['tracer_sha256'])
        if doc['status']=='measured':
            for phase in ('estimates','trace'):
                series[key][phase]['ready']=selection(doc[phase]['events'])
    return dict(records=[ref(p) for p in paths],summary=pooled(base,names),series=series)


def gui_checks(env):
    from interface_gallery import build
    gallery=REPORT/'INTERFACES.html'
    require(gallery.read_text(encoding='utf8')==build(E.resolve(),read(E/'candidate.json')['settings']['windows']),
            'interface gallery or media changed')
    linux=env['cli']['sha256']
    desk=env['desktop']['sha256']
    native={}
    for name in ['ice','recovery','live','real','scroll','cases','controls','scale','ssh','interaction']:
        base=E/('desktop-'+name)
        d=passed(base/'summary.json')
        require(d['desktop_sha256']==desk and d.get('cli_sha256',linux)==linux and
                d.get('core_sha256',env['core']['sha256'])==env['core']['sha256'],'desktop build '+name)
        if 'driver_sha256' in d:
            driver='trace_cases' if name=='cases' else name
            ref('tools/desktop_'+driver+'.py',d['driver_sha256'])
        native[name]=d
    scroll=native['scroll']
    require(scroll['input']['retained']==8827 and scroll['input']['parameters']==77
            and scroll['input']['files']==7 and scroll['input']['axis']=='raw'
            and set(scroll['checks'])=={m+'-'+n for m in ('light','dark') for n in ('statistics','traces')},
            'native chain scrolling coverage')
    for case,check in scroll['checks'].items():
        layout=check['layout']
        require(6<=layout['rail']<=16 and layout['focus']==layout['top']==0 and layout['extra']>25
                and check['trips']==[[layout['extra'],0]]*8
                and all(abs(check[key]-layout['extra'])<=1 for key in ('drag','end')),
                'native chain scrolling '+case)
    require(set(scroll['probes'])=={'light','dark'} and
            all(0<=first<last for first,last in scroll['probes'].values()),'nested sample inspection')
    wheel=scroll['wheel']
    require(wheel['opens']==0 and wheel['parameters']['target']=='.sp-param'
            and wheel['curves']['target']=='canvas' and all(
                item['up']==0<item['down']<=item['extra']
                for item in (wheel['parameters'],wheel['curves'])),'native wheel input')
    interaction=native['interaction']
    require(len(interaction['screens'])>=25 and interaction['drag']['deferred_until_release']
            and interaction['inputs']['retained']==8827 and interaction['inputs']['parameters']==77
            and int(interaction['recording']['nb_frames'])>=240,'desktop interaction coverage')
    for key,h in interaction['screens'].items(): ref(E/'desktop-interaction'/(key+'.png'),h)
    movie=ref(E/'desktop-interaction/tracer-interaction.mp4',interaction['recording']['sha256'])
    ice=native['ice']
    for theme in ('Dark','Light'):
        for panel in ('Home','Trace','Detail','Live'):
            name=theme+'-'+panel
            frame=ice['screens'][name]
            require(frame['size']==[1440,900,1,1440,900],name)
            ref(E/'desktop-ice'/(name+'.png'),frame['sha256'])
            if panel in ('Trace','Detail'):
                require(len(frame['bounds']['lanes'])==4 and frame['bounds']['axisBottom']<=876,name+' height')
    require(len(ice['inputs'])==4 and len(ice['resizes'])==8 and all(len(x['bounds']['lanes'])==4
            for x in ice['resizes']) and len(ice['comparisons'])>=3 and
            all(c['identical_bytes'] and c['fields']>=11 for c in ice['comparisons']),'four-chain checks')
    kit=passed(E/'ui-kit.json')
    require(kit['inputOnly'] and kit['members']==30 and kit['sha256']==sha(S/'ui-kit.sha256')
            and kit['preview']['passed'] and len(kit['preview']['checks'])>=17 and
            '600 renders' in kit['staticChecks'][1],'original kit and runtime assets')
    browser={}
    require(ice['export_resize']['identical_bytes'] and ice['export_resize']['pinned_width']!=
            ice['export_resize']['resumed_width'],'resize replaced an export')
    for name,n,screens in [('browser',24,40),('trace-browser',20,27)]:
        d=passed(E/name/'summary.json')
        require(d['engine']==linux and len(d['tests'])>=n and d['count']>=screens,name)
        ref(E/name/'report.json',d['sha256'])
        require(len(list((E/name).glob('*.png')))==d['count'],name+' frames')
        browser[name]=dict(tests=d['tests'],screens=d['count'],max_reply_bytes=d['max_reply_bytes'])
    lanes=passed(E/'trace-browser/report.json')['laneSizing']
    require([v['viewport'] for v in lanes]==[1440,1250,1440] and lanes[0]==lanes[2] and
            lanes[0]['svg']>lanes[1]['svg']>68 and lanes[0]['preview']>lanes[1]['preview']>0 and
            all(v['focused'] and v['preview']==64*math.ceil((v['svg']-68)*v['dpr']/64)
                for v in lanes),'32-chain resize resolution and keyboard focus')
    recovery=native['recovery']
    require(recovery['cancel_then_retry'] and recovery['keyboard_import_and_detail'] and
            recovery['keyboard_chain'] and recovery['relocation']['forgotten'] and
            recovery['relocation']['file_intact'],'keyboard project recovery')
    actions=native['controls']
    require(len(set(actions['navigation']))==10 and actions['picker'] and actions['xdnd'] and
            actions['remove_and_recover'] and actions['project']['rejected_unknown'] and
            actions['project']['restored'] and actions['pdf']['pages'] and actions['treetrace'],'desktop controls')
    for f,h in actions['screenshots'].items():ref(E/'desktop-controls'/f,h)
    cases=native['cases']
    require(cases['verified_cases']>=20 and cases['verified_publications']>=6,'interaction cases')
    live=native['live']
    require(len(live['cancellations'])>=20 and len(live['reconnects'])>=4 and live['closed_without_writes']
            and live['project_switch'] and live['second_resumed'] and live['saved_generation'],'live monitor')
    data={grp['group']:grp for grp in native['real']['groups']}
    require(set(data)=={'chry','mtdna'},'missing GUI real chains')
    for item in data.values():
        require(item['status']=='PASS' and len(item['series'])>=3,'burn-in sequence')
        for row in item['series']:
            require(row['identical_bytes'] and len({row[k+'_sha256'] for k in ('core','cli','tui','gui')})==1
                    and row['terminal_restored'] and row['tui_exit']==0 and row['gui_all_fields_equal']
                    and row['trace_points'] and row['ui_fields'],'real desktop fields')
    scale=native['scale']
    memory=scale['memory']
    require(memory['desktop_comm']=='sophy-desktop' and
            1<memory['verified_desktop_samples']<=memory['samples'] and
            memory['per_process_hwm_kib']['sophy-desktop']>0 and memory['remaining']==0,
            'native desktop identity, memory sampling and shutdown')
    require(scale['input_bytes']>=500000000 and scale['phase']=='complete' and scale['all_fields_equal'] and
            len(scale['ess_index'])==32 and len(scale['burnin'])>=4 and scale['pages']['count']>1 and
            scale['inspection']['limited'] and scale['workspace']['retained']==900000 and
            scale['cancelled_progress'] and scale['superseded'],'large GUI query')
    transport=read(E/'ssh.json')
    peer=native['ssh']
    require(transport['mock'] and len(transport['loopback'])>=6 and transport['worker_sha256']==linux
            and peer['worker_sha256']==linux and peer['unknown_rejected'] and peer['local_recovered']
            and peer['cancelled'] and peer['server']['unchanged'] and int(peer['first_state'])==9007199254741993
            and peer['retained']==19,'SSH interoperability')
    return dict(kit_files=kit['members'],kit_interactions=len(kit['preview']['checks']),browser=browser,
        publication=publication_checks(linux),gallery=ref(gallery),timings=interface_timings(desk,linux),
        interaction=ref(E/'desktop-interaction/summary.json'),recording=movie,
        navigation=actions['navigation'],screens=ice['screens'],resizes=len(ice['resizes']),
        trace_fields=sum(d['fields'] for d in ice['comparisons']),case_checks=cases['verified_cases'],
        real_comparisons={k:len(item['series']) for k,item in data.items()},live_cancellations=len(live['cancellations']),
        ssh_first_state=peer['first_state'],scale={k:scale[k] for k in
            'input_bytes input_sha256 startup_s selected_ready_s burnin workspace all_ready_s memory cancel_ack_ms pages'.split()})


def verify_native_files(folder,win,verify):
    require(set(verify['commands'])==set(win['commands'])==COMMANDS and
            verify['negative_controls']==guard_comparison()==10,'Windows command coverage')
    for key,record in verify['commands'].items():
        source=win['commands'][key]
        require(record['status']=='PASS' and record['config']==source['config']
                and record['sha256']==source['sha256'],'Windows CLI receipt '+key)
        native=folder/(key+'.json')
        linux=folder/'linux'/(key+'.json')
        ref(native,record['sha256'])
        ref(linux,record['linux_sha256'])
        comparison=check_output(key,native.read_bytes(),linux.read_bytes())
        require(record==dict(source,**comparison,status='PASS'),'Windows raw command evidence '+key)
        a,b=read(native),read(linux)
        if key=='monitor':
            require(a.pop('observed_seconds')==record['windows_observed_seconds'] and
                    b.pop('observed_seconds')==record['linux_observed_seconds'],'monitor observation times')
        require(a==b,'Windows CLI interoperability '+key)


def license_locks(locks):
    """The lock inventory stores records, including counts for dependency manifests."""
    expected={'Cargo.lock','apps/desktop/src-tauri/Cargo.lock','fuzz/Cargo.lock',
              'apps/desktop/package-lock.json','apps/desktop/shadcn-sources.tsv','specs/ui-kit.sha256'}
    require(isinstance(locks,dict) and locks.keys()==expected,'incomplete license lock inventory')
    for path,record in locks.items():
        require(isinstance(record,dict) and isinstance(record.get('sha256'),str)
                and re.fullmatch('[0-9a-f]{64}',record['sha256']),'invalid license digest '+path)
        if path.endswith(('Cargo.lock','package-lock.json')):
            require(type(record.get('entries')) is int and type(record.get('external')) is int
                    and 0<record['external']<=record['entries'],'invalid lock counts '+path)
        ref(path,record['sha256'])


def check_license_inventory(base,platform):
    audit=passed(base/'summary.json')
    inventory=read(base/'inventory.json')
    target={'linux':'x86_64-unknown-linux-gnu','windows':'x86_64-pc-windows-gnu'}[platform]
    require(not audit['issues'] and audit['target']==inventory['target']==target and
            audit['locks']==inventory['locks'] and audit['entries']==len(inventory['dependencies']) and
            audit['selected']==sum(row['selected'] is True for row in inventory['dependencies'])>0
            and audit['packaged_texts']>0,'license inventory mismatch '+platform)
    ref(base/'package/THIRD-PARTY-NOTICES.txt',audit['notice_sha256'])
    ref('tools/dependency_licenses.py',audit['driver_sha256'])
    locks=audit['locks']
    license_locks(locks)
    # Exercise the same reader on deliberately corrupted in-memory metadata.
    # Preserve both on-disk inventories and all lock files for independent review.
    item=locks['Cargo.lock']
    altered=dict(item,sha256=('1' if item['sha256'][0]=='0' else '0')+item['sha256'][1:])
    for bad in [altered,item['sha256'],dict(item,external=-1),dict(item,sha256=None),{}]:
        try:
            license_locks({**locks,'Cargo.lock':bad})
        except RuntimeError:
            continue
        raise RuntimeError('undetected lock mutation '+platform)


def windows_feedback(win,inputs):
    base=E/'windows-motion'
    report=passed(base/'motion.json')
    session=passed(base/'session.json')
    require(report['session']==session and not report['failures'] and session['exit']==0
            and not session.get('forced_close') and not session.get('cleanup')
            and all(session[key]==win[key] for key in ('platform','arch','desktop_sha256','cli_sha256','engine'))
            and session['checks']['retained']==8827 and read(base/'inputs.json')==inputs,
            'Windows interaction identity')
    ref(base/'inputs.json',report['inputs_sha256'])
    for name in ('windows_motion.cjs','windows_motion.py'):
        ref(Path('tools')/name,report['tools_sha256'][name])
    targets=('logcombiner tracer quick-logcombiner quick-tracer trace estimates detail '
             'quick-detail quick-trace quick-estimates picker picker-close').split()
    result=dict(report=ref(base/'motion.json'),modes={})
    for mode in ('on','off','system'):
        record=report['modes'][mode]
        viewport=record['viewport']
        manifest=base/(mode+'.json')
        ref(manifest,record['manifest_sha256'])
        raw=read(manifest)
        frames={x['file']:x['sha256'] for x in raw['frames']}
        require(raw['mode']==mode and raw['viewport']==viewport and
                viewport['setting']==('off' if mode=='off' else 'on') and viewport['reduce']==(mode=='system')
                and [a['name'] for a in raw['actions']]==targets
                and len(frames)==len(raw['frames'])==session['checks'][mode]['frames']
                and set(record['controls'])==set(targets+['picker-trigger']),'incomplete capture '+mode)
        if mode!='on':
            require(all(a.get('heldOpacity')=='1' for a in raw['actions']
                        if a['name'] in ('logcombiner','tracer','trace','estimates','detail')),
                    'unexpected held opacity '+mode)
        video=record['video']
        require(video['file']==mode+'.mp4' and video['pts_identical'] and
                0<video['frames']<=len(frames) and video['elapsed_ms']>2000,'frame timestamps '+mode)
        result['modes'][mode]=dict(video=ref(base/video['file'],video['sha256']),frames=len(frames))
        for name,control in record['controls'].items():
            require(control['stable_delta']<control['min_changed_pixels'],'unstable control '+name)
            if mode!='on':
                require(control['after_24_ms']==0 and control['max_animation_ms']<=1,
                        'reduced motion ignored '+mode+'/'+name)
                continue
            held=not name.startswith('quick-') and name!='picker-close'
            require(control['middle_frames']>0 and (not held or control['press_frames']>0),
                    'missing visible response '+name)
            expected={k for k in ('before','pressed','intermediate','stable') if control[k]}
            require({'before','intermediate','stable'}<=expected==set(control['keyframes']),
                    'missing stills '+name)
            for phase,png in control['keyframes'].items():
                require(png['file']==name+'-'+phase+'.png' and png['sha256']==frames[control[phase]],
                        'wrong source frame '+name)
                ref(base/'selected'/png['file'],png['sha256'])
    return result


def delivery(head,settings,env):
    doc=passed(E/'delivery.json')
    require(doc['commit']==head,'package commit')
    archives={item['name']:item for item in doc['archives']}
    expected={'sophy-source.tar.gz','sophy-linux-x86_64.tar.gz'}
    platforms=['linux']
    windows=None
    if settings['windows']:
        expected.add('sophy-windows-x86_64.zip')
        platforms.append('windows')
        path=E/'windows'
        verify=passed(path/'verification.json')
        ref(path/'summary.json',verify['windows_sha256'])
        win=passed(path/'summary.json')
        require(win['platform']=='win32' and win['arch']=='x64' and win['exit']==0
                and win['pinned']['preview']==win['checks']['0']['width']!=win['pinned']['resumed']
                and verify['linux_worker_sha256']==env['cli']['sha256'] and verify['server_only']
                and verify['source_unchanged'] and win['remote']['local_workspace_restored'] and
                win['remote']['disconnected'] and int(win['remote']['first_state'])==9007199254741993,
                'Windows WebView2 validation')
        verify_native_files(path,win,verify)
        for k,h in win['screens'].items():ref(path/(k+'.png'),h)
        for k,exe in [('desktop','sophy-desktop.exe'),('cli','sophy.exe')]:
            require(win[k+'_sha256']==doc['artifacts'][exe]['sha256'],'Windows package '+k)
            ref(Path('scratch/ship-windows')/exe,win[k+'_sha256'])
        windows={k:win[k] for k in 'platform release arch engine open_ms remote pinned'.split()}
        windows['terminal']=windows_terminal(win['cli_sha256'])
        real=E/'windows-real'
        ui=passed(real/'summary.json')
        picker=ui['checks']['export_picker']
        require(picker['selected']=='tsv' and ui['checks']['escape'] and
                max(abs(picker[k]) for k in ('left','top'))<=6 and
                max(abs(picker[k]) for k in ('center_x','center_y'))<=1,
                'export picker placement, pointer selection and Escape')
        require(ui['desktop_sha256']==win['desktop_sha256'] and ui['cli_sha256']==win['cli_sha256']
                and ui['checks']['matches_cli'] and ui['checks']['retained']==8827
                and len(ui['screens'])>=9 and set(ui['commands'])==COMMANDS and
                read(real/'inputs.json')==read(E/'desktop-interaction/summary.json')['inputs'],
                'Windows real input and interaction coverage')
        for key,h in ui['screens'].items():ref(real/(key+'.png'),h)
        for key,record in ui['commands'].items():ref(real/(key+'.json'),record['sha256'])
        windows['interaction']=ref(real/'summary.json')
        windows['motion']=windows_feedback(win,read(real/'inputs.json'))
    require(set(archives)==expected,'expected release archives')
    for name,arc in archives.items():
        ref(Path('dist')/name,arc['sha256'])
    for platform in platforms:
        check_license_inventory(E/('licenses-'+platform),platform)
    unpack=passed(E/'unpacked/summary.json')
    require(unpack['archive_sha256']==archives['sophy-linux-x86_64.tar.gz']['sha256'] and
            unpack['phase']=='complete' and unpack['runtime']=='PASS' and not unpack['private_path_members']
            and unpack['passed']==len(unpack['cases'])>=40 and all(c['status']=='PASS' for c in unpack['cases'])
            and any(c['id']=='readme-tui-monitor' and c['actual']['restored'] for c in unpack['cases']),
            'unpacked Linux runtime')
    view=passed(E/'desktop-unpacked/summary.json')
    ref('tools/desktop_unpacked.py',view['driver_sha256'])
    require(view['archive_sha256']==unpack['archive_sha256'] and view['phase']=='complete'
            and view['desktop_sha256']==env['desktop']['sha256'] and view['cli_sha256']==env['cli']['sha256']
            and view['unchanged'] and view['fields']==18 and view['retained']==[8,16]
            and view['identical_bytes'],'unpacked Linux desktop')
    return dict(archives=archives,linux_cases=unpack['passed'],desktop_fields=view['fields'],
                windows=windows,apple_cross_checks=settings['apple'])


def stream_file(obj):
    p=Path(obj['path'])
    require(not p.is_absolute() and p.resolve()==Path.cwd()/p and p.is_file()
        and p.stat().st_size==obj['bytes'] and sha(p)==obj['sha256'],'raw stream '+str(p))


def pair_detail(case,trial,doc,head,machine,workload,batch):
    from benchmark import validate_info
    phase='ambient' if trial=='ambient' else 'warm'
    c=doc['comparison']
    require(doc['case']==case and doc['trial']==trial and doc['commit']==head and
            doc['cache']==phase and doc['input']==batch and doc['machine']==str(BENCH/'machine.json')
            and doc['machine_sha256']==sha(BENCH/'machine.json') and c['status']=='PASS',f'{case}/{trial}')
    order=['reference','sophy'] if isinstance(trial,int) and trial%2 else ['sophy','reference']
    require(doc['order']==order,'pair order')
    for side in order:
        info=doc[side]
        validate_info(info)
        require(info['cpu_ids']==machine['cpu_ids'] and info['input_bytes']==doc['sophy']['input_bytes'] and
                read(BENCH/case/str(trial)/(side+'.json'))==info,case+' resources')
        for stream in ('out','err'):stream_file(info[stream])
        if not workload.startswith('combine'):stream_file(info['result'])
    if workload in ('trace','analyse'):
        require(c['columns']==32 and c['rows']==900000 and c['state_range']==[100000000,999999000]
                and c['failures']==0 and c['max_error']['summary_scaled']<=1e-10 and
                c['max_error']['diagnostics_relative']<=1e-6,'bench statistics')
        if workload=='analyse':
            require(c['serialization']['status']=='PASS','bench native precision')
            ref(c['oracle_path'],c['oracle_sha256'])
        else:
            require(doc['sophy']['marks']['statistics_ready']>doc['sophy']['marks']['input_parsed']
                    and int(doc['reference']['TRACER_RESULT']['ready_ns'])>0,'trace timing')
    elif workload.startswith('combine'):
        retained=900000 if workload=='combine-log' else 2250
        require(c['retained_each']==retained and c['removed_each']==retained//9 and c['total']==4*retained
                and c['byte_identical'] and c['verified_source_bodies'] and
                doc['reference']['result']['sha256']==doc['sophy']['result']['sha256'],'bench merged stream')
    else:
        require(workload=='annotate' and c['reference_nodes']==c['candidate_nodes']==1999
                and c['reference_tips']==c['candidate_tips']==1000 and c['total']==10000 and c['retained']==9000
                and not any(c[k] for k in ('missing_clades','extra_clades','mismatches'))
                and c['numeric_fields']>=24972 and c['max_scaled']<=1e-10,'bench annotation')


def timings(head):
    from check_release import benchmarks
    # Independently recompute the nine medians as exact rationals before using the summaries.
    benchmarks(head,set())
    machine=read(BENCH/'machine.json')
    require(machine['git']==head and machine['threads']==len(machine['cpu_ids'])
            and machine['heap_bytes']==8<<30 and machine['sha256'][str(CLI)]==sha(CLI),'benchmark host')
    sources=read(REPORT/'workload-v1.json')
    ref('tools/workload.rs',sources['freeze'])
    inputs=sources['batches'].copy()
    layout=read(S/'benchmark-nexus-layout.json')
    require(inputs['annotate']==layout['frozen'] and machine['annotation_layout']==layout,'changed frozen input')
    inputs['annotate']=layout['shared']
    specs={s['case']:s for s in table(S/'benchmarks.tsv')}
    totals=read(BENCH/'summary.json')
    rows=table(REPORT/'benchmarks.tsv')
    require(sha(REPORT/'benchmarks.tsv')==sha(BENCH/'benchmarks.tsv') and set(specs)==set(totals),'pair lists')
    pairs=defaultdict(list)
    for r in rows:pairs[r['case']].append(r)
    errors=defaultdict(float)
    for case,spec in specs.items():
        d=totals[case]
        require(d['status']==d['ambient']==d['warmup']=='PASS' and d['correct'] and
                d['trials']==len(pairs[case]),'pair status '+case)
        workload=spec['workload']
        for trial in ('ambient','warmup',*range(1,d['trials']+1)):
            path=BENCH/case/str(trial)/'pair.json'
            doc=read(path)
            pair_detail(case,trial,doc,head,machine,workload,inputs[workload])
            require(doc['spec']==spec,'workload identity '+case)
            c=doc['comparison']
            for key,value in c.get('max_error',{}).items():errors[key]=max(errors[key],value)
            if 'max_scaled' in c:errors['tree_scaled']=max(errors['tree_scaled'],c['max_scaled'])
            if not isinstance(trial,int):continue
            r=pairs[case][trial-1]
            ref(path,r['sha256'])
            require(int(r['trial'])==trial and r['evidence']==str(path) and
                    r['input_sha256']==doc['input']['sha256'],'formal row mismatch')
            for side in ('reference','sophy'):
                require(doc[side]['seconds']==float(r[side+'_s']) and doc[side]['rss_kib']==int(r[side+'_rss_kib']),
                        'invalid performance receipt')
        for metric in ('reference_s','sophy_s','reference_rss_kib','sophy_rss_kib'):
            values=[float(r[metric]) for r in pairs[case]]
            require(statistics.median(values)==d[metric]['median'] and max(values)==d[metric]['max']
                    and min(values)==d[metric]['min'],'performance summary')
        require(d['speedup']==d['reference_s']['median']/d['sophy_s']['median'] and
                d['rss_ratio']==d['sophy_rss_kib']['median']/d['reference_rss_kib']['median'],'invalid ratios')
    threads=passed(E/'threads/summary.json')
    require(threads['formal'] and 1 in threads['widths'] and max(threads['widths'])==machine['threads']
            and set(threads['cases'])==set(specs) and set(threads['io'])=={'combine-log','combine-tree'},'thread and I/O trials')
    for key,d in threads['cases'].items():
        ref(d['reference'],d['reference_sha256'])
        require(d['status']=='PASS' and [r['cpus'] for r in d['runs']]==threads['widths'],'thread widths '+key)
        for r in d['runs']:
            ref(r['source'],r['sha256'])
            require(r['identical'] and r['output_sha256']==d['expected_sha256'],'thread consistency')
    profiles=passed(E/'profiles/summary.json')
    require({specs[key]['workload'] for key in profiles['cases']}==set(inputs),'missing profile')
    for key,d in profiles['cases'].items():
        require(d['status']=='PASS' and d['perf'] and d['syscalls'] and d['cachegrind'] and d['massif']
                and d['output_sha256']==threads['cases'][key]['expected_sha256'],'profile '+key)
    return dict(totals=totals,pairs=len(rows),max_error=dict(errors),widths=threads['widths'],
        slowest=max(rows,key=lambda r:float(r['sophy_s'])),peak=max(rows,key=lambda r:int(r['sophy_rss_kib'])),
        reference_peak=max(int(r['reference_rss_kib']) for r in rows))


def many_draws():
    base=E/'fixed-many'
    record=passed(base/'summary.json')
    ref('tools/large_fixed.py',record['driver_sha256'])
    for path in [CLI,'scratch/fixed_workload','tools/check_fixed.py','tools/fixed_cases.py','tools/fixed_workload.rs']:
        ref(path,record['hashes'][str(path)])
    ref(base/'annotation.json',record['summary_sha256'])
    summary=read(base/'annotation.json')
    counts=record['independent']
    program=record['program']
    require(record['machine']['git']==read(E/'candidate.json')['head']
            and program==read(base/'fixed.json') and program['exit']==0 and not program['timeout']
            and not program['observer_errors'] and positive(program['rss_kib']) and positive(program['wall_s'])
            and record['source']==read(base/'source.json') and record['source']['bytes']==program['input_bytes']
            and program['argv'][program['argv'].index('--memory-limit')+1]=='256MiB','large fixed run')
    require(record['tips']==summary['leaves']==counts['tips']==25001 and
            record['draws']==counts['draws']==10000 and record['retained']==summary['samples']==9000
            and counts['burnin']==1000 and counts['nodes']==50001 and counts['internal_support_one']==25000
            and summary['settings']['fixed'] and summary['selection_peak_bytes']==0 and summary['score']==0
            and summary['settings']['hpd']==[.95] and summary['chains'][0]['first']['state']==1000000
            and summary['chains'][0]['last']['state']==9999000
            and record['batches']==summary['batches']>1 and
            0<record['temporary_bytes']==summary['temp_peak_bytes']<=32<<30,'large fixed scope')
    fields={'height','length','rate','newick_length'}
    require(set(counts['max_scaled_error'])==set(counts['values_checked'])==fields
            and all(0<=n<=1e-10 for n in counts['max_scaled_error'].values())
            and counts['values_checked']['newick_length']==50000
            and all(counts['values_checked'][k]>=50001 for k in fields-{'newick_length'})
            and counts['temporary_bytes']==16*50001*9000,'tiled independent fixed-tree comparison')
    return dict(summary=ref(base/'summary.json'),wall_s=program['wall_s'],rss_kib=program['rss_kib'],
                temporary_bytes=record['temporary_bytes'],batches=record['batches'],
                max_error=max(counts['max_scaled_error'].values()),checked=sum(counts['values_checked'].values()))


def large_trees():
    from stream_soak import verify_chain
    fixed=read(E/'fixed/summary.json')
    require(len(fixed)==3 and {(r['tips'],r['draws']) for r in fixed}==
            {(25001,512),(100000,32),(100000,128)},'fixed topology sizes')
    for r in fixed:
        ref(r['evidence'],r['sha256'])
        detail=passed(Path(r['evidence']))
        require(r['status']=='PASS' and max(r['max_error'].values())<=1e-10 and
                detail['negative']['unpublished'] and detail['negative']['result']['exit']==3 and
                len(detail['resources'])==2 and all(d['sha256']==r['tree_sha256'] for d in detail['resources']),
                'fixed topology exactness')
    ess=read(E/'tree-ess/summary.json')
    require([r['trees'] for r in ess]==[100,500,1000],'pairwise ESS sizes')
    for r in ess:
        ref(r['evidence'],r['sha256'])
        n=r['trees']
        require(r['status']=='PASS' and r['tips']==1000 and r['pairs']==n*(n-1)//2
                and r['checked_cells']==n*n and r['max_diagnostic_error']<=1e-6,'pairwise tree distances')
    scales=read(E/'scales/summary.json')
    require(len(scales)==6 and {(r['tips'],r['n'],r['variant']) for r in scales}==
            {(t,n,v) for t,n in [(100,1000),(10000,10000),(100000,10000)] for v in ['diverse','local']},
            'large tree scale coverage')
    for r in scales:
        ref(r['path'],r['sha256'])
        record=passed(Path(r['path']))
        finding=record['comparison']
        for item in ('merge','annotation','witness','oracle'):
            measured=record[item]
            require(measured['exit']==0 and not measured['timeout'] and
                    not measured['observer_errors'] and positive(measured['rss_kib']),
                    'completed scale measurement '+item)
            if item!='witness' and r['tips']>=10000:
                require(positive(measured['temporary_scans']),'missing spill observations '+item)
        require(record['scale']['formal_scale'] and finding['status']=='PASS' and
                finding['nodes_verified']==r['tips']*2-1 and finding['candidate_scores_checked']==r['n']*9//10
                and r['error']==finding['max_scaled_error']<=1e-10,'large tree node check')
    capacity=passed(E/'capacity.json')
    require(len(capacity['calibration'])==6 and all(item['difference']==0 for item in capacity['calibration'])
            and not capacity['full_100k_by_100k_annotation'],'partition plan')
    base=E/'soak'
    soak=passed(base/'summary.json')
    n=soak['trees']
    require(soak['full_scale'] and soak['tips']==n==100000 and soak['blocks']==500
            and soak['total_edges']==n*(2*n-2) and soak['rate_fields']==n*(2*n-1),'stream count')
    cp=base/'checkpoint.json'
    ref(cp,soak['checkpoint_sha256'])
    records=read(cp)['records']
    require(len(records)==soak['blocks'],'stream block count')
    opt=SimpleNamespace(out=base,count=n,block=200)
    seed=sha(base/'manifest.json')
    for count,previous,block in verify_chain(opt,records,seed,0):
        require(block['verified']['trees']==200,'stream readback count')
    require(count==n and previous==soak['receipt_chain_sha256'],'stream final receipt')
    redo,=base.glob('*/restart.json')
    restart=passed(redo)
    replay=redo.parent/'receipt.json'
    ref(replay,restart['sha256'])
    require(restart['reproduced']==records[0] and read(replay)['verified']==
            read(base/records[0]['folder']/'receipt.json')['verified'],'checkpoint replay')
    return dict(fixed=fixed,many=many_draws(),ess=ess,scales=scales,capacity=capacity['estimates_only'],stream=soak)


def numeric_limits():
    # Retain the units and comparison rule. The largest absolute difference
    # among diagnostics need not be the largest normalized error.
    trace=table(ORACLE/'trace-ref/differences.tsv')
    history=table(ORACLE/'history/comparisons.tsv')
    require(len(trace)==read(ORACLE/'trace-ref/summary.json')['compared'] and
            len(history)==read(ORACLE/'history/summary.json')['comparisons'],'missing observations')
    largest=defaultdict(float)
    worst={}
    for r in trace:
        delta=float(r['absolute_error'])
        bound=float(r['threshold'])
        require(r['status']=='PASS' and 0<=delta<=bound,'statistical tolerance')
        if delta==0:continue
        reference=float(r['reference'])
        diagnostic=r['field'] in 'rhat rhat_rank rhat_folded ess_bulk ess_tail ess_mean mcse_mean act ess mcse bootstrap_se correlation'.split()
        denom=abs(reference) if diagnostic and reference else max(1,abs(reference))
        key='diagnostic_relative' if diagnostic and reference else 'summary_scaled'
        metric=delta/denom
        require(metric<=(1e-6 if key=='diagnostic_relative' else 1e-10),'recomputed numerical tolerance')
        for k,v in ((key,metric),('absolute',delta)):
            if v>largest[k]:largest[k]=v;worst[k]=r
    missing=Counter()
    for r in history:
        delta=float(r['absolute_error'])
        x,y=float(r['reference']),float(r['actual'])
        require(r['pass']=='True','population history')
        if not math.isfinite(x) or not math.isfinite(y):
            require(math.isnan(x) and math.isnan(y) and math.isnan(delta),'history missing value disagreement')
            missing[r['model']]+=1
            continue
        require(delta==abs(x-y) and 0<=delta<=1e-10*max(1,abs(x)),'population history tolerance')
        if delta>largest['history_absolute']:
            largest['history_absolute']=delta
            worst['history_absolute']=r
    return dict(maxima=dict(largest),worst=worst,history_paired_missing=dict(missing),
            trace=ref(ORACLE/'trace-ref/differences.tsv'),
            history=ref(ORACLE/'history/comparisons.tsv'))


def parts(v):
    a=[s.strip() for s in v.split(',') if s.strip()]
    require(len(a)==len(set(a)),'duplicate binding '+v[:50])
    return a


def proof(base,head,key,body):
    path=E/base/(key+'.json')
    path.parent.mkdir(exist_ok=True)
    require(not path.exists() and not path.is_symlink(),'existing receipt '+str(path))
    save(path,dict(id=key,status='PASS',commit=head,**body))
    return dict(id=key,status='PASS',commit=head,evidence=str(path),sha256=sha(path))


def links(stages,labels):
    return [stages[label] for label in dict.fromkeys(labels.split()) if label]


def bindings(head,report,stages,tests,entries,hosts,parity_rows):
    seed=by_id(table(S/'requirements.tsv'))
    specs=[S/('seed-'+group+'.tsv') for group in ('engine','trace','io-tree')]
    bind=by_id([row for spec in specs for row in table(spec)])
    require(len(seed)==97 and seed.keys()==bind.keys() and not set(seed)&set(entries),'baseline requirements')
    upstream_receipts={k:{col:v for col,v in r.items() if col in COLUMNS} for k,r in entries.items()}
    source=ref(E/'candidate.json')
    checklog=ref(LOGS/'platform.log')
    terminal_cases=ref(E/'parity.json')
    extras=' '.join(k for k in stages if k.startswith(('apple-','windows','licenses-windows')))
    contexts={
      'CORE-01':'unpacked schemas','CORE-02':'schemas host','CORE-03':'host desktop-scale desktop-live',
      'CORE-04':'host schemas','CORE-05':'threads host fixed','CORE-06':'host desktop-controls',
      'IO':'schemas host','COMBINE':'desktop-controls bench','ANALYSE':'figures bench',
      'TRACE':'figures publication desktop-ice desktop-cases bench','DEMOGRAPHY':'figures desktop-controls',
      'DIAGNOSTICS':'figures desktop-ice','ANNOTATE':'fixed fixed-many scales bench','TREETRACE':'tree-ess',
      'MONITOR':'endurance pty-live pty-workflow desktop-live desktop-controls','TUI':'pty-smoke pty-live pty-workflow unpacked',
      'TUI-04':'pty-live desktop-scale host','QA-01':'kit licenses-linux '+extras,
      'QA-02':'kit pty-smoke desktop-ice','QA-03':'fuzz-log fuzz-tree','QA-04':'figures schemas',
      'QA-05':'desktop-real','QA-06':'desktop-real','QA-07':'host endurance pty-live desktop-live desktop-scale',
      'QA-08':'programs unpacked desktop-unpacked','QA-09':'programs unpacked desktop-unpacked licenses-linux '+extras,
      'QA-10':'bench threads profiles fixed fixed-many tree-ess scales capacity interrupt soak programs unpacked'}
    summaries={stage:ref(E/stage/'summary.json') for stage in stages if (E/stage/'summary.json').is_file()}
    commands=ref(E/'reproduction.json')
    rows=[]
    for key,r in seed.items():
        b=bind[key]
        test_ids=parts(b['tests'])
        actual_tests={name:tests[name] for name in test_ids}
        require(all(actual_tests.values()),'missing test '+key+' '+str([t for t in test_ids if not tests[t]]))
        u=[upstream_receipts[k] for k in parts(b['entries'])]
        p=[parity_rows[k] for k in parts(b['pty'])]
        if r['module'] not in {'QA','CORE','MONITOR','TUI'}:
            require(p and actual_tests,'missing science replay or test '+key)
        stage_keys='platform oracles entries desktop-matrix '+contexts.get(key,contexts.get(r['module'],''))
        evidence=links(stages,stage_keys)
        measured=dict(rust_tests=actual_tests,host_cases=hosts.get(key,[]),upstream=u,cli_core_terminal_desktop=p,
            summaries=[summaries[k] for k in dict.fromkeys(stage_keys.split()) if k in summaries],
            mismatched_exports=0,failed_assertions=0)
        if key in ('QA-05','QA-06'):
            group='Y' if key=='QA-05' else 'MT'
            measured['real_group']=read(E/'evaluation.json')['real']['groups'][group]
        body=dict(requirement=r,expected=b['expectation'],notes=b['notes'],criteria=LIMITS,
            binding=b,environment=source,inputs=ref('KIT.sha256'),observations=measured,
            rust_log=checklog,all_cases=terminal_cases,evaluation=report,reproduction=commands,runs=evidence)
        rows.append(proof('seed',head,key,body))
    rows.extend(upstream_receipts.values())
    require(len(set(r['sha256'] for r in rows))==len(rows),'reused functional receipt')
    return rows


# Independent GUI acceptance. Ordered browser scenarios refer to test names
# recorded by the real browser driver. Native cases also carry the build ID.
GUI={
  1:('platform schemas programs unpacked desktop-unpacked',[],[]),
  2:('desktop-ice desktop-controls desktop-recovery desktop-unpacked', [1], [3]),
  3:('desktop-controls desktop-recovery', [3,4,6], []),
  4:('desktop-real desktop-ice', [4],[3]),
  5:('desktop-real desktop-ice desktop-controls desktop-scale',[4],[5,13]),
  6:('desktop-real desktop-ice desktop-cases',[4,5],[3,5,13,18]),
  7:('desktop-controls desktop-matrix desktop-cases',[5,7,15],[1]),
  8:('desktop-controls figures desktop-matrix desktop-scroll',[7],[3,5,20]),
  9:('desktop-controls desktop-ice desktop-matrix',[7,22],[3,13]),
  10:('desktop-controls desktop-matrix figures',[8],[]),
  11:('desktop-controls desktop-matrix fixed tree-ess',[9,21,22,23],[]),
  12:('desktop-controls desktop-matrix host',[6,10],[]),
  13:('desktop-controls desktop-live desktop-ice endurance',[11,12,13],[]),
  14:('desktop-recovery desktop-controls desktop-live',[1,3],[11]),
  15:('desktop-controls desktop-matrix desktop-ice figures host',[6,7],[19]),
  16:('desktop-live desktop-scale desktop-cases',[14,18,19,20],[8,9]),
  17:('desktop-ice desktop-controls ui-kit',[1,17],[2,4,6]),
  18:('ssh desktop-ssh',[],[]),
  19:('entries oracles desktop-matrix desktop-real desktop-cases desktop-ice',[],[1]),
  20:('desktop-scale desktop-live desktop-real',[17,18,19,20],[]),
  21:('platform programs unpacked desktop-unpacked',[],[]),
  22:('ui-kit platform desktop-ice',[],[3,4]),
  23:('ui-kit desktop-ice desktop-controls desktop-interaction terminal-gallery gallery',[],[3,5]),
  24:('desktop-ice',[],[7,10,11]),
  25:('desktop-recovery desktop-controls desktop-ice desktop-scroll',[],[4,6,7,10]),
  26:('desktop-ice desktop-controls desktop-scale desktop-scroll',[1,17,19],[6,12,14,18]),
  27:('desktop-recovery desktop-controls',[1,3],[17]),
  28:('desktop-real desktop-cases desktop-ice desktop-ssh',[4,5,7],[5,13,15,16]),
  29:('desktop-live desktop-controls desktop-ssh',[11,12,13,14],[]),
}


def desktop_rows(head,report,stages,gui):
    ledger=by_id(table(S/'gui.tsv'))
    require(set(ledger)=={f'GUI-{i:02d}' for i in GUI},'GUI checklist mismatch')
    rows=[]
    for i,(names,regular,trace) in GUI.items():
        key=f'GUI-{i:02d}'
        labels=names.split()
        interactive={}
        for driver,indices in [('browser',regular),('trace-browser',trace)]:
            if indices:
                labels.append(driver)
                interactive[driver]=[gui['browser'][driver]['tests'][n-1] for n in indices]
        if i==15:labels.append('publication')
        if i==20:labels.extend(k for k in stages if k.startswith(('ui-after-','ui-tracer-')))
        if i in (17,21,23) and 'windows' in stages:labels+=['windows-real','windows-motion']
        if i in (18,21) and 'windows' in stages:labels+=['windows-build','windows-precision','windows']
        if i==21:labels.extend(k for k in stages if k.startswith('apple-'))
        related=[]
        for name in labels:
            path={'ui-kit':E/'ui-kit.json','ssh':E/'ssh.json','platform':E/'platform.json',
                  'windows-motion':E/'windows-motion/motion.json',
                  'windows':E/'windows/verification.json','desktop-matrix':E/'parity.json',
                  'entries':REPORT/'entry-summary.json','programs':E/'delivery.json'}.get(name,E/name/'summary.json')
            if path.is_file():related.append(ref(path))
        body=dict(requirement=ledger[key],expected=ledger[key]['requirement'],criteria=LIMITS,
            inputs=ref(S/'gui.tsv'),environment=ref(E/'candidate.json'),evaluation=report,
            observations=dict(browser_scenarios=interactive,successful_stages=labels,measurements=related,
                failed_assertions=0),runs=links(stages,' '.join(labels)),reproduction=ref(E/'reproduction.json'))
        rows.append(proof('desktop-requirements',head,key,body))
    return rows


def repeat_instructions(stages,info):
    opts=info['settings']
    command='python3 tools/acceptance.py'
    if opts['windows']:command+=' --windows'
    if opts['apple']:command+=' --apple-checks'
    save(E/'reproduction.json',dict(commit=opts['commit'],command=command,stages=stages,
         working_directory='candidate root',setup=ref('docs/build.md'),history=ref('docs/validation-history.md'),
         environment=ref(E/'candidate.json'),limits=LIMITS))
    return command


def report_text(d,head,command):
    upstream_info=d['upstream']
    total=97+sum(v['entries'] for v in upstream_info['groups'].values())
    largest=d['errors']['maxima']
    error=d['errors']['worst']['absolute']
    b=d['timings']
    a=b['slowest']
    peak=b['peak']
    desk=d['gui']
    real=d['real']
    stress=d['large']
    soak=stress['stream']
    check=d['engineering']
    delivery=d['delivery']
    run=d['endurance']
    platform=d['platform']
    lines=[
      '# Sophy v0.0.1 本地验收记录','',
      f"候选 `{head}` 的功能与工程记录通过 {total}/{total} 项（100%），其中 97 项为初始要求，"
      f"{total-97} 项为七组上游入口。桌面独立清单通过 {len(GUI)}/{len(GUI)} 项。"
      f"正式性能场景通过 {len(b['totals'])}/9，共 {b['pairs']} 对。以上检查失败 0 项。",'',
      f"参数统计中最大绝对差为 {largest['absolute']:.12g}，出现在 {error['case']} 的 "
      f"{error['field']}，参照 {error['reference']}，允许绝对误差 {error['threshold']}。"
      f"诊断最大相对差 {largest['diagnostic_relative']:.12g}，其他统计按尺度归一后的最大差 "
      f"{largest['summary_scaled']:.12g}，人口史最大绝对差 {largest['history_absolute']:.12g}，"
      f"上游注释树最大归一误差 {upstream_info['tree_scaled']:.12g}，扩展规模最大归一误差 "
      f"{max(r['error'] for r in stress['scales']):.12g}。",'',
      f"正式计时中 Sophy 最慢单次为 {a['case']} 第 {a['trial']} 轮，用时 {float(a['sophy_s']):.4f} 秒。"
      f"最高峰值 RSS 为 {int(peak['sophy_rss_kib']):,} KiB，来自 {peak['case']} 第 {peak['trial']} 轮。"
      f"参照进程最高峰值 RSS 为 {b['reference_peak']:,} KiB。各项的墙钟和内存分别取中位数。",'',
      '未测范围包括 macOS 原生运行、签名安装及公网 SSH。十万叶乘十万棵只做流式耐久、校验和分区容量分析，'
      '未执行该规模的整批注释或平方级全配对。原版不提供或无法启用的入口逐项列在 '
      '`unreachable.tsv`，已实测的拒绝和缺陷另记在相应的入口证据。','',
      '结构检查和阈值复算见 `check-release.json` 及 `evidence/runs/check-release.log`。'
      '程序包校验和另存于 `dist/SHA256SUMS`，证据包根目录的 `revision.json` 记录其余发行包的哈希及私有路径诊断的摘要。','',
      '## 计时与内存','',
      '| 场景 | 轮数 | 参照秒 | Sophy 秒 | 加速 | 参照 KiB | Sophy KiB | RSS 比 |',
      '|---|---:|---:|---:|---:|---:|---:|---:|']
    for key,r in b['totals'].items():
        lines.append(f"| {key} | {r['trials']} | {r['reference_s']['median']:.5f} | {r['sophy_s']['median']:.5f} | "
                     f"{r['speedup']:.3f}× | {r['reference_rss_kib']['median']:,.0f} | "
                     f"{r['sophy_rss_kib']['median']:,.0f} | {r['rss_ratio']:.5f} |")
    lines+=['','每轮使用新进程，正式测量前依次执行一次无显式预读的启动和一次预热。'
      '未清空系统共享缓存。两端交替先后，保持相同处理器集合与输入。Tracer 与 Sophy 另列载入至统计就绪的计时和完整启动墙钟。'
      'FX 注释采用双方的精确低内存模式，所有注释场景的 Translate 分号前统一增加一个换行，处理前后核验树体字节。'
      '完整记录见 `benchmarks.tsv`、`evidence/bench`、`evidence/threads` 与 `evidence/profiles`。','',
      '## 功能及参考实现','',
      '| 原版入口组 | 已核对 |','|---|---:|']
    for k,r in sorted(upstream_info['groups'].items()):lines.append(f"| {k} | {r['passed']}/{r['entries']} |")
    lines+=['',f"统计字段 {upstream_info['trace_values']:,} 项，人口史 {upstream_info['history_values']:,} 项，"
        f"其中两端均缺失 {sum(d['errors']['history_paired_missing'].values()):,} 项，另核对 {upstream_info['history_checks']} 项结构与导出。"
        f"合并 {upstream_info['io']} 个对照用例，十进制输入 {upstream_info['decimal_inputs']:,} 行、"
        f"{upstream_info['decimal_modes']} 个模式，树注释对照 {upstream_info['tree']['PASS']} 例。"
        f"篡改内存副本的负面检查 {upstream_info['negative_controls']} 例。原版发行包及源码见 `upstream.lock.tsv`。",'',
        f"每项初始要求在 `coverage.tsv` 独立绑定。上游展开清单的 SHA256 为 `{upstream_info['discovery_sha256']}`。"
        '菜单、选项、默认值、例外、命令与源代码位置见 `discovery.tsv`、`entries.tsv` 和 `evidence/entry`。'
        '最大差对应的原值、上游限制及按类别列出的缺失情况见 `evidence/evaluation.json`。','',
        f"Rust 测试 {platform['rust_tests']} 项，前端 {platform['ui_tests']} 项，文档请求 {platform['examples']} 个。"
        f"故障及宿主测试 {check['host_cases']} 例、{check['checks']} 个断言。"
        f"图形 {check['figures']['cases']} 例，核验 {check['figures']['coordinates']} 个坐标、"
        f"{check['figures']['numeric_checks']} 项数值。见 `evidence/host`、`evidence/figures`、`evidence/schemas`。",'',
        '## 实际数据与界面','',
        '[打开操作录屏和界面图集](INTERFACES.html)，可查看各工具的实测结果及矢量图形。','',
        f"只读核验 {real['pairs']} 对冻结输出，涉及 {real['totals']['log_rows']:,} 条完整日志记录、"
        f"{real['totals']['trees']:,} 棵树、{real['totals']['nodes']:,} 个节点。"
        '逐文件检查与分组合并分别取只读快照，运行中的链可能在两次取样间增长。']
    for group,rec in real['groups'].items():
        lines.append(f"- {group} 组包含 {len(rec['chains'])} 条链，合并 {rec['merged_rows']:,} 条记录及 {rec['merged_trees']:,} 棵树。")
    extra=real['extra_totals']
    lines+=['',f"另核验 {real['extra_pairs']} 对输出，涉及 {extra.get('logs',0):,} 条完整记录、"
            f"{extra.get('trees',0):,} 棵树、{extra.get('nodes',0):,} 个节点。"
            '快照截止点、配对和逐组回读见 `evidence/oracles/additional.json`。']
    lines+=['','统计和后代集合的独立核对见 `evidence/oracles/real.json` 和 `evidence/oracles/io-audit`。'
        '原版对照使用固定回归输入，真实数据的全量校验与原版发行包对照分别统计。','',
        '四个执行入口逐案检查的结果见 `evidence/parity.json`。']
    lines.extend(f"- {n} 例 {scope}" for scope,n in d['interface_scopes'].items())
    ui=desk['timings']
    overall=ui['summary']
    lines+=['','### 载入后交互','',
        f"本候选在 Linux 原生窗口中测试 {overall['count']:,} 次已缓存参数切换。"
        f"按下到高亮 P95 为 {overall['highlight_ms']['p95']:.3f} 毫秒，"
        f"{overall['highlights_at_or_over_16_ms']} 次达到或超过 16 毫秒。"
        f"高亮与结果均就绪的 P95 为 {overall['ready_ms']['p95']:.3f} 毫秒，"
        f"{overall['ready_under_50_ms']:,} 次低于 50 毫秒。"
        f"标签页和工具切换 P95 分别为 {overall['tabs']['page_ms']['p95']:.3f} 和 "
        f"{overall['tools']['page_ms']['p95']:.3f} 毫秒。",'',
        '| 时间轴 | 保留数 | 软件 | 主机 CPU % | Estimates 就绪 P95 ms | Trace 就绪 P95 ms | 标签 P95 ms | 拖选变化/秒 |',
        '|---|---:|---|---:|---:|---:|---:|---:|']
    axes={'raw':'原始七链','index':'七链等距副本','single':'131 列单链','segments':'单链拆成七段'}
    for key,row in ui['series'].items():
        axis,count,app=key.split('-')
        name='Sophy' if app=='after' else 'Tracer 1.7.2'
        prefix=f"| {axes[axis]} | {int(count):,} | {name} | {row['cpu_percent'][1]:.2f} | "
        if 'rejected' in row:
            lines.append(prefix+'状态不等距，拒绝读取 | — | — | — |')
        else:
            lines.append(prefix+f"{row['estimates']['ready']['ready_ms']['p95']:.3f} | "
                         f"{row['trace']['ready']['ready_ms']['p95']:.3f} | "
                         f"{row['tabs']['page_ms'][1]:.3f} | {row['visible_changes_s']:.2f} |")
    lines+=['','按 X11 实际输入与屏幕像素变化计时。等距副本只改变状态列。单链拆段仅测试绘制负载，'
            '各段不作为独立链解释。各组负载、内存、文件读取及原始事件见 `evidence/ui-timing`。'
            '计时不含物理显示器刷新。','', '### 图形、终端和监控']
    s=desk['scale']
    publication=desk['publication']
    lines+=['',f"出版预览和交互视图共导出 {publication['svgPdfPairs']} 对 SVG 与 PDF，"
        f"核验 {publication['panels']} 个等轴长绘图区和 {publication['operations']:,} 次绘图操作。"
        '浏览器使用生成的分类与连续变量测试输入，双主题逐项检查见 `evidence/publication/report.json`。','',
        f"桌面原生截图在 `evidence/desktop-ice` 和 `evidence/desktop-controls`。"
        f"检查了 {desk['resizes']} 种窗口与详情组合、{len(desk['navigation'])} 个导航入口。"
        '真实日志使用匿名文件名。参数拖选和标签切换的原生截图、录屏见 `evidence/desktop-interaction`。'
        '终端多文件、全列监控和 Tracer 操作见 `evidence/terminal-gallery`。','',
        f"百万行、32 列输入 {s['input_bytes']:,} 字节，启动 {s['startup_s']:.3f} 秒，"
        f"选择参数就绪 {s['selected_ready_s']:.3f} 秒，全部列就绪 {s['all_ready_s']:.3f} 秒，"
        f"取消应答 {s['cancel_ack_ms']:.2f} 毫秒，桌面进程组采样峰值 {s['memory']['peak_kib']:,} KiB。"
        '该采样包括 WebKit，可能重复计算共享页。见 `gui.tsv`、`evidence/desktop-scale`。','',
        f"真实终端 {d['terminal']['n']} 次切换 P95 为 {d['terminal']['p95_ms']:.3f} 毫秒。"
        f"追加回放 {run['completion']['t']:.2f} 秒，离线截止点检查 {run['cutoffs']['offline_checks']} 次，"
        f"静默窗口经 inotify 核验 {run['idle']['verified_idle_seconds']:.2f} 秒，观察到意外访问 0 次。"
        f"峰值 RSS {run['peak']['rss_kib']:,} KiB。见 `evidence/runs/pty-live.log` 和 `evidence/runs/endurance.log`。"]
    for name,x in d['fuzz'].items():
        lines.append(f"- {name} 解析器模糊测试 {x['seconds']} 秒，共 {x['executions']:,} 次，"
                     f"覆盖计数 {x['coverage']}，特征 {x['features']}，语料见 `fuzz`。")
    lines+=['','## 大树与流式处理','',
        '| 叶数 × 树数 | 拓扑 | 合并秒 | 注释秒 | 注释 KiB | 临时峰值字节 | 最大归一差 |',
        '|---|---|---:|---:|---:|---:|---:|']
    for r in stress['scales']:
        lines.append(f"| {r['tips']:,} × {r['n']:,} | {r['variant']} | {r['merge_s']:.3f} | "
            f"{r['annotate_s']:.3f} | {r['annotate_kib']:,} | {r['temporary_bytes']:,} | {r['error']:.5g} |")
    lines+=['','固定拓扑对全部节点计算精确统计，两个内存预算下输出摘要一致。故意改变后代集合时拒绝发布。']
    lines.extend(f"- {r['tips']:,} 叶 × {r['draws']} 棵，RSS 峰值分别为 {r['rss_kib'][0]:,} 与 "
                 f"{r['rss_kib'][1]:,} KiB。" for r in stress['fixed'])
    many=stress['many']
    lines+=['',f"25,001 叶 × 10,000 棵的固定拓扑输入去除 1,000 棵后，用 256 MiB 工作预算分 "
            f"{many['batches']} 批汇总。程序用时 {many['wall_s']:.2f} 秒，峰值 RSS {many['rss_kib']:,} KiB，"
            f"程序临时文件峰值 {many['temporary_bytes']:,} 字节。另行核验全部 50,001 个节点和 "
            f"{many['checked']:,} 个数值，最大归一化误差为 {many['max_error']:.4g}。"
            '独立校验器的临时用量和计时另记在 `evidence/fixed-many/summary.json`。']
    lines+=['',f"十万叶乘十万棵流水线完成 {soak['blocks']} 个分块和独立回读，重复校验首个断点块，"
        f"共 {soak['total_bytes']:,} 字节、{soak['total_edges']:,} 条边，Sophy 峰值 {soak['peak_rss_kib']:,} KiB。"
        '分区容量估算见 `evidence/capacity.json`，RF 全配对的三个规模见 `evidence/tree-ess`。'
        '大树 50 倍加速为额外挑战，缺少同规模同机的有效原版完整结果时不报比值。','',
        '## 平台、包和复验','',
        f"Linux 原生离线构建及解压运行通过。隔离运行 {delivery['linux_cases']} 个终端用例。"
        f"另用解压包启动桌面端，双链烧入后核对 {delivery['desktop_fields']} 个字段，导出与 CLI 逐字节一致。"]
    if delivery['windows']:
        win=delivery['windows']
        modes=win['motion']['modes']
        lines+=['',f"Windows 下以 7 条链、8,827 个保留样本验证快速点击、按住、松开和下拉菜单展开与关闭。"
                f"标准、应用内减少动效、WebView2 模拟系统减少动效分别采集 {modes['on']['frames']}、"
                f"{modes['off']['frames']} 和 {modes['system']['frames']} 帧。"
                '原速视频、时间戳与关键帧见 `evidence/windows-motion`。','']
        lines.append(f"Windows GNU x64 交叉构建后实际在 Windows {win['release']}、WebView2 {win['engine']} 执行，"
                     '核对七类命令及从 Windows 桌面经 OpenSSH 到 Linux 的回环测试。'
                     '六类结果逐字节相同。监控只单独记录每次运行的 observed_seconds，核实两值有限且非负，'
                     '其余字节完全一致。两端原件与 SHA256 见 `evidence/windows/verification.json` 和对应数据文件。')
    else:lines.append('本候选未执行 Windows 原生验证。')
    if delivery['apple_cross_checks']:lines.append('执行 Intel 与 Apple Silicon 两个 macOS 目标的无图形 cargo check，未在 macOS 实机运行。')
    else:lines.append('本候选未执行 macOS 交叉检查或原生验证。')
    lines+=['','| 本地包 | SHA256 |','|---|---|']
    lines.extend(f"| {name} | `{r['sha256']}` |" for name,r in delivery['archives'].items())
    lines+=['','在有完整依赖和验证输入的源码工作区中复验。环境准备和资源限额见 `docs/build.md`。','',
        '```sh','bash tools/offline.sh --desktop',command,'```','',
        '逐阶段命令、耗时、返回码及峰值见 `evidence/reproduction.json` 与 `evidence/runs`。'
        '缺陷、原版异常、修复及旧试验记录见 `validation-history.md`。'
        '证据包只含相对路径及筛选后的原始诊断，依赖原版程序的重跑需要本地参考目录。','']
    return '\n'.join(lines)


def main():
    import shutil
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--precheck',action='store_true',
        help='read and cross-check all non-timing products before long tests, without issuing a verdict')
    precheck=parser.parse_args().precheck
    head=snapshot()
    check_candidate(head)
    manifest=read(E/'candidate.json')
    settings=manifest['settings']
    require(manifest['clean'] and manifest['serial'] and settings['commit']==head,'need a clean candidate')
    require(precheck or not settings['preflight'],'a rehearsal cannot issue a verdict')
    stages={}
    for step in stage_list(SimpleNamespace(**settings)):
        name,cap,args,opts=step
        if name==('precheck' if precheck else 'evidence'):break
        stage=read_stage(name,head)
        require(stage['argv']==['bash','tools/guard.sh',str(cap),*args] and stage['exit']==opts.get('expected',0),
                'unexpected command '+name)
        stages[name]=stage
    tests,env=check_platform(head)
    print('Checking raw upstream outcomes, original command receipts and numerical limits',flush=True)
    entries,oracles=upstream(head)
    terminal_rows=ORACLE/'pty'
    parity_rows,scopes=parity(terminal_rows,E/'desktop-matrix',env)
    mapping=defaultdict(list)
    for key,r in index(terminal_rows/'cases.jsonl').items():
        for source in r['discovery_ids']:mapping[source].append(key)
    require(set(entries)<=set(mapping),'entries without interface coverage')
    hosts,engineering_info=engineering(head,env)
    d=dict(commit=head,platform=env,upstream=oracles,errors=numeric_limits(),real=real_inputs(head,env),
          interface_scopes=scopes,engineering=engineering_info,terminal=terminal(),
          gui=gui_checks(env),delivery=delivery(head,settings,env))
    if precheck:
        check_candidate(head)
        print('Verified',len(entries),'upstream receipts,',len(parity_rows),
              'interface cases and extracted programs. No timing verdict.')
        return
    save(E/'parity.json',dict(status='PASS',commit=head,scopes=scopes,rows=parity_rows,discovery=mapping))
    print('Reviewing large-tree witnesses and all formal pairs',flush=True)
    d.update(endurance=endurance(),fuzz=fuzz(head),large=large_trees(),timings=timings(head))
    command=repeat_instructions(stages,manifest)
    save(E/'evaluation.json',d)
    report=ref(E/'evaluation.json')
    records=bindings(head,report,stages,tests,entries,hosts,parity_rows)
    gui=desktop_rows(head,report,stages,d['gui'])
    require(len(records)==97+len(entries) and len(gui)==29,'incomplete ledgers')
    for r in records+gui:verify_row(r)
    write_table(REPORT/'coverage.tsv',records)
    write_table(REPORT/'gui.tsv',gui)
    for p in ('validation-history.md','build.md'):
        shutil.copyfile(Path('docs')/p,REPORT/p)
    with (REPORT/'FINAL.md').open('x',encoding='utf8') as f:f.write(report_text(d,head,command))
    check_candidate(head)
    print(len(records),'functional and engineering receipts,',len(gui),'desktop receipts,',
          d['timings']['pairs'],'verified timed pairs. Run check_release.py next.')


if __name__=='__main__':main()
