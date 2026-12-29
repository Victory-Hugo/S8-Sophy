#!/usr/bin/env python3
"""Optional same-host fixed-topology comparison, independent of the nine v1 cases.
Run from the candidate root under tools/guard.sh 11264 and xvfb-run -a.
All trials include input, exact means, HPD, traits and NEXUS serialization.
Avoid interpreting reference failure or insufficient evidence as a speedup.
"""
import argparse
import hashlib
import json
import os
import shutil
import sys
import tempfile
import traceback
from pathlib import Path

from measure import date, host, save, sha, lock, relative
from benchmark import stats, validate_info
from bench_run import Bench, HEAP, JDK, FXJAVA, FX, X
from bench_compare import annotation
from fixed_cases import generate
from prepare_bench import digest

class Challenge(Bench):
    def __init__(self, opt, source, detail):
        self.exe=opt.exe
        self.out=opt.out
        self.threads=len(os.sched_getaffinity(0))
        self.env=dict(os.environ, LC_ALL='C.UTF-8', LANG='C.UTF-8')
        self.source=source
        self.detail=detail
        self.draws=opt.draws
        self.tips=opt.tips
        self.burn=opt.draws//10
        self.machine=host()
        paths=[self.exe, X, *FX, JDK/'java', FXJAVA, opt.generator, Path('tools/fixed_workload.rs'),
               Path('tools/bench_run.py'), Path('tools/tree_compare.py'), Path('tools/measure.py')]
        self.machine.update(started=date(),version='0.0.1',threads=self.threads,heap_bytes=HEAP,
             workload='Additional fixed topology, no approximation, independent of the nine v1 cases',
             tips=opt.tips,draws=opt.draws,discard=self.burn,sha256={str(p):sha(p) for p in paths},
             driver_sha256=sha(Path(__file__)),source=detail)
        cand=Path('reports/evidence/candidate.json')
        if cand.is_file():
            md=json.loads(cand.read_bytes())
            assert self.machine['git']==md['head']
            self.machine.update(candidate_sha256=sha(cand),candidate_flags=md.get('build_flags'))
        save(opt.out/'machine.json',self.machine)

    def command(self,spec,side,paths,target,temp):
        argv=super().command(spec,side,paths,target,temp)
        if side=='sophy':
            argv[2:2]=['--fixed-topology','--tree-summary',target.parent/'selection.json']
        elif spec['reference']=='beastx':
            argv[argv.index('-burninTrees')+1]=str(self.burn)
        return argv

    def trial(self,mode,t):
        folder=self.out/mode/str(t)
        folder.mkdir(parents=True,exist_ok=False)
        order=['reference','sophy'] if isinstance(t,int) and t%2 else ['sophy','reference']
        cache='ambient' if t=='ambient' else 'warm'
        evidence=dict(trial=t,version=mode,order=order,cache=cache,input_sha256=self.detail['sha256'],
             machine_sha256=sha(self.out/'machine.json'),start=date(),verified=False)
        records={}
        try:
            assert sha(self.source)==self.detail['sha256']
            for side in order:
                info,path=self.measure('annotate-'+mode,[self.source],folder,side,cache)
                evidence[side]=info
                records[side]=path
            for s in order:
                validate_info(evidence[s])
            m=json.loads((folder/'selection.json').read_bytes())
            k=self.draws-self.burn
            assert m['settings']['fixed'] and m['samples']==k and m['score']==0
            assert m['settings']['hpd']==[.95] and m['leaves']==self.tips and m['branches']==self.tips-1
            assert m['chains'][0]['first']['state']==self.burn*1000
            assert m['chains'][0]['last']['state']==(self.draws-1)*1000
            logs=[]
            for path in [folder/'reference.out',folder/'reference.err']:
                assert path.stat().st_size<64<<20
                logs.append(path.read_text(errors='replace'))
            logs='\n'.join(logs)
            if mode=='beastx':
                assert f'Total trees read: {self.draws}' in logs
                assert f'Ignoring first {self.burn} trees' in logs
            else:
                assert f'Total number of trees {self.draws}, where {k} are used.' in logs
            assert f'Analyzing {k} trees' in logs
            evidence.update(discarded=self.burn,retained=k,
               observed_first_state=m['chains'][0]['first']['state'],observed_last_state=m['chains'][0]['last']['state'],
               selection_sha256=sha(folder/'selection.json'))
            comp=annotation(records['reference'],records['sophy'],self.tips)
            evidence['comparison']=comp
            assert comp['status']=='PASS' and comp['mismatches']==0 and comp['max_scaled']<=1e-10
            assert comp['candidate_nodes']==2*self.tips-1
            assert sha(self.source)==self.detail['sha256']
            evidence.update(verified=True)
        except Exception:
            evidence['failure']=relative(traceback.format_exc())
        evidence.update(finished=date())
        p=folder/'pair.json'
        save(p,evidence)
        print(mode,t,'compared',evidence['verified'],date(),flush=True)
        return dict(pair=str(p),sha256=sha(p),verified=evidence['verified'],
            **{s+'_'+v:evidence.get(s,{}).get(v) for v in ('seconds','rss_kib') for s in order})

    def evaluate(self,mode):
        rows=[]
        out=dict(rows=rows,verified=False,mode=mode,goal=dict(speedup=50,rss_ratio=.2))
        path=self.out/(mode+'.json')
        for t in ['ambient','warmup',1,2,3,4,5]:
            cur=self.trial(mode,t)
            cur.update(trial=t)
            rows.append(cur)
            save(path,out)
            if not cur['verified']:
                out['reason']='Unverified pair, no speed ratio'
                save(path,out)
                return out
        data={s+'_'+v:stats([r[s+'_'+v] for r in rows[2:]])
              for s in ('reference','sophy') for v in ('seconds','rss_kib')}
        rate=data['reference_seconds']['median']/data['sophy_seconds']['median']
        ratio=data['sophy_rss_kib']['median']/data['reference_rss_kib']['median']
        out.update(verified=True,stats=data,speedup=rate,rss_ratio=ratio,
                   challenge_met=rate>=50 and ratio<=.2)
        save(path,out)
        print(mode,'speedup',rate,'RSS ratio',ratio,'challenge met',out['challenge_met'],flush=True)
        return out


def shared(opt,work):
    src,source=generate(opt.generator,work,opt.tips,opt.draws)
    dest=work/'shared.trees'
    raw=hashlib.sha256()
    with src.open('rb') as original,dest.open('xb') as target:
        for i in range(3+opt.tips):
            line=original.readline()
            assert line.endswith(b'\n')
            if i==opt.tips+2:
                assert line==f' {opt.tips} T2;\n'.encode()
                target.write(line[:-2]+b'\n;\n')
            else:
                target.write(line)
        for i in range(opt.draws):
            line=original.readline()
            assert line.startswith(f'tree STATE_{i*1000} = [&R] '.encode()) and line.endswith(b';\n')
            raw.update(line)
            target.write(line)
        assert original.read()==b'End;\n'
        target.write(b'End;\n')
    with src.open('rb') as a,dest.open('rb') as b:
        for i in range(2+opt.tips):
            assert a.readline()==b.readline()
        assert a.readline()==b.readline()[:-1]+b.readline()
        for i in range(opt.draws+1):
            assert a.readline()==b.readline()
        assert not a.read(1) and not b.read(1)
    assert dest.stat().st_size==source['bytes']+1
    return dest,dict(original=source,sha256=sha(dest),ordered_digest=digest([dest]),tree_rows_sha256=raw.hexdigest(),
         bytes=dest.stat().st_size,layout='one LF before Translate terminator for both readers')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--tips',type=int,default=25001)
    p.add_argument('--draws',type=int,default=130)
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--generator',type=Path,default=Path('scratch/fixed_workload'))
    o=p.parse_args()
    assert __debug__ and 100<=o.tips<=25001 and 20<=o.draws<=200 and o.draws%10==0
    assert o.out.resolve().is_relative_to(Path('reports').resolve())
    assert shutil.disk_usage('scratch').free>20<<30
    o.out.mkdir(parents=True)
    with lock(),tempfile.TemporaryDirectory(prefix='challenge-',dir='scratch') as wd:
        data,meta=shared(o,Path(wd))
        b=Challenge(o,data,meta)
        results={mode:b.evaluate(mode) for mode in ('beastx','beast2')}
        save(o.out/'summary.json',results)
        return 0 if all(d['verified'] for d in results.values()) else 2

if __name__=='__main__':
    sys.exit(main())
