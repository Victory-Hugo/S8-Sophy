#!/usr/bin/env python3
"""Formal, unfiltered pairs with fresh processes and full workloads.

Example:
  xvfb-run -a python3 tools/benchmark.py --out reports/evidence/perf-v1
A failed trial stays in the batch. Run a new candidate into a new directory.
"""
import argparse
import csv
import json
import os
from pathlib import Path
import statistics as st
import subprocess as sp
import sys
import tempfile
import traceback

import bench_compare as oracle
from bench_run import Bench, SPECS, X, FX, TRACER, prepare, cp
from measure import date, save, sha, run, lock


def stats(xs):
    return dict(median=st.median(xs),min=min(xs),max=max(xs),sd=st.pstdev(xs),
                mad=st.median([abs(x-st.median(xs)) for x in xs]))


def validate_info(result):
    assert not result['timeout'] and result['exit']==0, 'child failed'
    assert result['rss_kib'] and result['rss_kib']>0 and result['seconds']>0
    assert not result['observer_errors'], 'resource observer error'
    assert not result['observed_child_pids'], 'subprocesses require tree-wide measurement'
    assert not result.get('reported_failure'),result.get('reported_failure')
    assert result.get('result',{}).get('bytes',0)>0,'missing output'


class Trials(Bench):
    def command(self,spec,side,paths,target,temp):
        argv=super().command(spec,side,paths,target,temp)
        if spec['workload']=='analyse' and side=='sophy' and not self.supplement:
            argv[argv.index('--format')+1]='native'
            argv.remove('--timings')
        return argv

    def high_precision(self, case, paths, folder):
        mode=SPECS[case]['reference']
        with tempfile.TemporaryDirectory(dir=folder) as d:
            temp=Path(d)
            cmd=[*self.java(mode,temp),'-cp',cp([self.classes,X,*FX] if mode=='beastx' else
                  [self.classes,*FX,X]),'TraceProbe',mode,paths[0],'100000000' if mode=='beastx' else '10']
            info=run(cmd,folder/'preformat',paths=paths,temp=temp,env=self.env)
        assert info['exit']==0
        result=folder/'preformat.out'
        assert len(oracle.probe(result))==32
        return result

    def verify(self, case, paths, result, folder, precision):
        spec=SPECS[case]
        w=spec['workload']
        mode=spec['reference']
        for info, path in result.values():
            validate_info(info)
        ref=result['reference'][1]
        own=result['sophy'][1]
        if w.startswith('combine'):
            check=oracle.combined(paths,ref,own,w=='combine-tree',mode=='beast2')
        elif w=='trace':
            meta=result['reference'][0]['TRACER_RESULT']
            assert [int(meta[k]) for k in ['columns','count','step','burn_states','burn_samples','max_state']]==[
                32,900000,1000,100000000,100000,999999000]
            check=oracle.report(paths[0],ref,own,True)
        elif w=='analyse':
            native=oracle.native_report(ref,own)
            sub=folder/'preformat'
            sub.mkdir()
            self.supplement=True
            try:
                meta,file=self.measure(case,paths,sub,'sophy')
            finally:
                self.supplement=False
            validate_info(meta)
            check=oracle.report(paths[0],precision,file)
            check.update(serialization=native,oracle_path=str(precision),oracle_sha256=sha(precision),
                         supplemental=meta)
            if native['status']!='PASS':
                check['status']='FAIL'
        else:
            check=oracle.annotation(ref,own)
            logs=(folder/'reference.err').read_text()+(folder/'reference.out').read_text()
            if mode=='beastx':
                assert 'Total trees read: 10000' in logs and 'Ignoring first 1000 trees' in logs
            else:
                assert '9000' in logs or '9,000' in logs, 'verify FX retained count'
            check.update(total=10000,removed=1000,retained=9000,first_state=1000000,last_state=9999000)
        return check

    def compare_pair(self, case, trial, paths, series, precision, cache='warm'):
        folder=series/str(trial)
        folder.mkdir()
        order=['reference','sophy'] if isinstance(trial,int) and trial%2 else ['sophy','reference']
        workload=SPECS[case]['workload']
        ip=self.inputs[workload]
        records={}
        evidence=dict(case=case,trial=trial,commit=self.system['git'],started=date(),spec=SPECS[case],
                      machine=str(self.out/'machine.json'),machine_sha256=sha(self.out/'machine.json'),
                      input=ip,cache=cache,order=order)
        try:
            for side in order:
                info,path=self.measure(case,paths,folder,side,cache)
                records[side]=(info,path)
                evidence[side]=info
            check=self.verify(case,paths,records,folder,precision)
        except Exception:
            check=dict(status='FAIL',traceback=traceback.format_exc().replace(str(Path.cwd()),'.'))
        evidence.update(comparison=check,finished=date())
        ep=folder/'pair.json'
        save(ep,evidence)
        print(case,trial,check['status'],flush=True)
        if check['status']=='PASS' and workload.startswith('combine'):
            # The record includes both digests and the full source-body comparison.
            # Keep all logs and any failing streams. Reclaim only verified large copies.
            for _,path in records.values():
                path.unlink()
        row=dict(case=case,trial=trial,commit=evidence['commit'],input_sha256=ip['sha256'],
                 evidence=str(ep),sha256=sha(ep),correct=check['status'])
        for side in ('reference','sophy'):
            r=evidence.get(side,{})
            row[side+'_s']=r.get('seconds')
            row[side+'_rss_kib']=r.get('rss_kib')
        return row

    def batch(self,cases,trials,ambient=True):
        self.supplement=False
        all_rows=[]
        summaries={}
        header=Path('specs/templates/benchmarks.tsv').read_text().strip().split('\t')
        with (self.out/'benchmarks.tsv').open('x') as log:
            table=csv.DictWriter(log,header,delimiter='\t',lineterminator='\n')
            table.writeheader()
            for case in cases:
                spec=SPECS[case]
                assert trials>=int(spec['min_trials'])
                paths=self.paths(spec['workload'])
                series=self.out/case
                series.mkdir()
                # The input hashes were just recomputed. Ambient is a fresh process
                # without an explicit pre-read, not a claim of cold disk caches.
                precision=self.high_precision(case,paths,series) if spec['workload']=='analyse' else None
                first=self.compare_pair(case,'ambient',paths,series,precision,'ambient') if ambient else None
                warm=self.compare_pair(case,'warmup',paths,series,precision)
                rows=[]
                for trial in range(1,trials+1):
                    data=self.compare_pair(case,trial,paths,series,precision)
                    table.writerow(data)
                    log.flush()
                    rows.append(data)
                    all_rows.append(data)
                ok=(not ambient or first['correct']=='PASS') and warm['correct']=='PASS' and all(
                    d['correct']=='PASS' for d in rows)
                summary=dict(case=case,ambient=first['correct'] if first else None,warmup=warm['correct'],
                             trials=trials,correct=ok,status='FAIL')
                values={k:[r[k] for r in rows] for k in ('reference_s','sophy_s','reference_rss_kib','sophy_rss_kib')}
                if all(all(v) for v in values.values()):
                    summary.update({k:stats(v) for k,v in values.items()})
                    speed=summary['reference_s']['median']/summary['sophy_s']['median']
                    rss=summary['sophy_rss_kib']['median']/summary['reference_rss_kib']['median']
                    summary.update(speedup=speed,rss_ratio=rss)
                    if ok and speed>=float(spec['min_speedup']) and rss<=float(spec['max_rss_ratio']):
                        summary['status']='PASS'
                summaries[case]=summary
                save(self.out/'summary.json',summaries)
                print(case,summary['status'],summary.get('speedup'),summary.get('rss_ratio'),flush=True)
        return len(cases)==len(SPECS) and all(s['status']=='PASS' for s in summaries.values())


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--case',action='append',choices=list(SPECS))
    parser.add_argument('--trials',type=int,default=5)
    opt=parser.parse_args()
    wanted=opt.case or list(SPECS)
    if not __debug__:
        sys.exit('validation requires Python assertions, remove -O')
    assert len(set(wanted))==len(wanted)
    assert 'trace-tracer' not in wanted or os.environ.get('DISPLAY'), 'launch under xvfb-run -a'
    assert not sp.check_output(['git','status','--porcelain'])
    assert opt.out.is_relative_to(Path('reports/evidence'))
    with lock():
        classes=Path('scratch/benchmark-classes')
        prepare(classes)
        study=Trials(opt.exe,opt.out,classes,len(os.sched_getaffinity(0)))
        sys.exit(0 if study.batch(wanted,opt.trials) else 1)
