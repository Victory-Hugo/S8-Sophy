"""Paired release invocations. Run via xvfb-run for the Tracer case only."""
import csv
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from measure import date, host, run, save, sha, lock
from prepare_bench import BASE, digest
from bench_compare import annotation
import bench_nexus

SPECS={c['case']:c for c in csv.DictReader(open('specs/benchmarks.tsv'),delimiter='\t')}
HEAP=8<<30
JDK=next(Path('references').glob('jdk-*/bin'))
APP=Path('references/releases/app/lib/BEAST.app.jar')
BASE_JAR=Path('references/releases/base/lib/BEAST.base.jar')
LAUNCHER=Path('references/launcher.jar')
FX=[LAUNCHER,APP,BASE_JAR]
X=Path('references/releases/BEASTv10.6.0/lib/beast.jar')
TRACER=Path('references/releases/lib/tracer.jar')
FXJAVA=Path('references/fx/beast/jre/bin/java')


def cp(paths):
    return os.pathsep.join(map(str,paths))


def prepare(classes):
    classes.mkdir(exist_ok=True,parents=True)
    for file, deps in [('trace_Probe',[X,*FX]),('trace_Tracer',[TRACER])]:
        # The FX distribution embeds Java 17. Both drivers must be loadable
        # there as well as on the independently pinned Java 21 runtime.
        sp.run([JDK/'javac','--release','17','-cp',cp(deps),'-d',classes,'tools/'+file+'.java'],check=True)


class Bench:
    def __init__(self, exe, out, classes, threads):
        self.exe=Path(exe)
        self.out=Path(out)
        self.classes=Path(classes)
        self.threads=threads
        self.inputs=json.loads(Path('reports/workload-v1.json').read_text())['batches']
        # Same verified NEXUS layout for all X/FX and Sophy annotation cases.
        layout=json.loads(bench_nexus.LAYOUT.read_text())
        self.inputs['annotate']=bench_nexus.check(layout)
        self.out.mkdir(parents=True,exist_ok=False)
        self.env=os.environ.copy()
        self.env.update(LC_ALL='C.UTF-8',LANG='C.UTF-8')
        self.system=host()
        self.system["annotation_layout"]=layout
        self.system.update(version='0.0.1',threads=threads,heap_bytes=HEAP,sha256={
            str(p):sha(p) for p in (self.exe,X,*FX,TRACER,JDK/'java',FXJAVA)})
        save(self.out/'machine.json',self.system)

    def paths(self,workload):
        desc=self.inputs[workload]
        paths=[BASE/name for name in desc['paths']]
        assert digest(paths)==desc['sha256']
        return paths

    def java(self,mode,temp):
        argv=[FXJAVA if mode=='beast2' else JDK/'java',f'-Xmx{HEAP>>30}g','-Duser.language=en','-Duser.country=US',
              '-Djava.io.tmpdir='+str(temp.resolve()),'-Duser.home='+str(temp.resolve())]
        if mode=='beast2':
            argv+=['-Dbeast.user.package.dir=references/packages']
        return argv

    def command(self,spec,side,paths,target,temp):
        w=spec['workload']
        mode=spec['reference']
        x=mode=='beastx'
        tree=w=='combine-tree'
        common=['--compat',mode,'--threads',str(self.threads),'--memory-limit',str(HEAP),
                '--temp-dir',temp,'--progress=off']
        if side=='sophy':
            if w in ('analyse','trace'):
                flags=['--burnin-percent','10'] if mode=='beast2' else ['--burnin-states','100000000']
                return [self.exe,w,*common,*flags,'--format','json','--timings',*paths,'-o',target]
            if w=='annotate':
                # FX's default keeps all tree objects, and reports exit 0 even
                # on heap exhaustion. Use each tool's exact streaming mode for
                # this pair, preserving the frozen file, burn-in and traits.
                return [self.exe,'annotate',*common,*([] if x else ['--low-memory']),
                        '--burnin-percent','10','--topology','mcc',
                        '--heights','mean','--limit-frequency','0','--format','native','--nexus-header',
                        *paths,'-o',target]
            return [self.exe,'combine',*common,'--burnin-percent','10','--renumber',
                    *(['--trees'] if tree else []),*paths,'-o',target]
        j=self.java(mode,temp)
        if w=='trace':
            return [*j,'-cp',cp([TRACER,self.classes]),'tracer.application.TraceDriver','bench',
                    paths[0],'100000000',target]
        j+=['-cp',cp([X] if x else FX)]
        if w=='analyse':
            flags=['dr.app.tools.LogAnalyser','-burnin','100000000'] if x else [
                'beastfx.app.tools.LogAnalyser','-quiet','-b','10']
            return [*j,*flags,*paths]
        if w=='annotate':
            flags=['dr.app.tools.treeannotator.TreeAnnotator','-threads',str(self.threads),
                   '-type','mcc','-heights','mean','-burninTrees','1000','-limitFrequency','0',
                   '-nexusHeader'] if x else ['beastfx.app.treeannotator.TreeAnnotator',
                   '-topology','MCC','-height','mean','-burnin','10','-limit','0','-lowMem','true']
            return [*j,*flags,*paths,target]
        if x:
            return [*j,'dr.app.tools.logcombiner.LogCombiner','-burninPercent','10','-renumber',
                    *(['-trees'] if tree else []),*paths,target]
        return [*j,'beastfx.app.tools.LogCombiner','-b','10','-renumber','-log',*paths,'-o',target]

    def measure(self,case,paths,folder,side,cache='warm'):
        spec=SPECS[case]
        target=folder/(side+'.result')
        with tempfile.TemporaryDirectory(prefix='tmp-',dir=folder) as directory:
            temp=Path(directory)
            cmd=self.command(spec,side,paths,target,temp)
            if side=='reference' and spec['workload']=='analyse':
                target=folder/'reference.out'
            info=run(cmd,folder/side,paths=paths,cache=cache,temp=temp,env=self.env)
        if side=='reference' and spec['workload']=='annotate':
            with (folder/'reference.err').open('rb') as log:
                oom=any(b'out of memory' in line.lower() or b'outofmemoryerror' in line.lower() for line in log)
            if oom:
                info['reported_failure']='reference exhausted memory'
            elif not target.is_file() or not target.stat().st_size:
                info['reported_failure']='reference returned no annotated tree'
        if target.exists():
            info['result']=dict(path=str(target),bytes=target.stat().st_size,sha256=sha(target))
        info['seconds']=info['wall_s']
        if spec['workload']=='trace' and not info['exit']:
            if side=='sophy':
                series=next(json.loads(x)['timings_ns'] for x in (folder/'sophy.err').read_text().splitlines()
                            if 'timings_ns' in x)
                marks=dict(series)
                info['marks']=marks
                info['seconds']=(marks['statistics_ready']-marks['load_start'])/1e9
            else:
                rows=(folder/'reference.out').read_text().splitlines()
                for name in ('TRACER_READY','TRACER_RESULT'):
                    row=next(x for x in rows if x.startswith(name+'\t'))
                    info[name]=dict(token.split('=',1) for token in row.split('\t')[1:])
                info['seconds']=int(info['TRACER_RESULT']['ready_ns'])/1e9
        save(folder/(side+'.json'),info)
        return info,target


def pilots(exe,out,classes,cases):
    with lock():
        b=Bench(exe,out,classes,len(os.sched_getaffinity(0)))
        failed=[]
        for case in cases:
            folder=b.out/case
            folder.mkdir()
            spec=SPECS[case]
            paths=b.paths(spec['workload'])
            order=('sophy','reference') if spec['workload']=='annotate' else ('sophy',)
            pair={}
            for side in order:
                pair[side]=b.measure(case,paths,folder,side)
            if any(r.get('reported_failure') or r['exit'] or not p.is_file() or not p.stat().st_size for r,p in pair.values()):
                failed.append(case)
                save(folder/'comparison.json',dict(status='FAIL',error='child failed or output missing'))
                print(case,'FAIL',flush=True)
                continue
            if len(pair)==2:
                try:
                    differences=annotation(pair['reference'][1],pair['sophy'][1])
                except Exception as e:
                    differences=dict(status='FAIL',error=str(e))
                if differences['status']!='PASS':failed.append(case)
                save(folder/'comparison.json',differences)
                print(case,differences['status'],differences.get('mismatches'),flush=True)
            if spec['workload'].startswith('combine'):
                r,path=pair['sophy']
                old=Path('reports/pilot1')/(case+'.check.json')
                if path.exists() and old.is_file() and r['result']['sha256']==json.loads(old.read_text())['sha256']:
                    print(case,'matches prior independently verified bytes',flush=True)
                    path.unlink()

        if failed:raise RuntimeError('Pilot failed: '+', '.join(failed))

if __name__=='__main__':
    import sys
    pilots(*sys.argv[1:4],sys.argv[4:])
