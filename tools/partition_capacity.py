#!/usr/bin/env python3
"""Disk planning for exact external clade counts, calibrated against real runs.

The model follows the order of reservations in crates/tree/src/external.rs.
It predicts logical temporary bytes for binary trees only, excluding the source,
result, and the separately budgeted downstream attribute-reduction phase.
"""
from pathlib import Path
import argparse
import json
from prepare_bench import sha

FAN=24


def sizing(tips,trees,memory):
    assert tips>=2 and 0<trees<2**32-1 and memory>=1<<20
    total=trees*(tips-1)
    tape=tips*4*trees
    selectors=total*28
    frequencies=total*12
    block=min(memory//5,256<<20)
    peak=tape
    peak_where='leaf order'
    steps={}

    for width in (28,12):
        capacity=block//width
        n=0
        levels=[]
        merges=0
        generated=0
        while n<total:
            take=min(capacity,total-n)
            n+=take
            generated+=1
            # Keys are flushed when the *next* key arrives, then the current
            # tree's leaf order is added. Counts remaining in RAM are only
            # flushed after both the sorted keys and tape have been released.
            if width==28:
                extra=(n//(tips-1))*4*tips
            else:
                extra=(tape+selectors) if n<total else 0
            depth=0
            copies=0
            while True:
                if len(levels)==depth:levels.append([])
                levels[depth].append(take)
                if len(levels[depth])<FAN:break
                take=sum(levels[depth])
                copies=max(copies,take)
                levels[depth]=[]
                depth+=1
                merges+=1
            size=extra+(n+copies)*width
            if size>peak:
                peak,peak_where=size,f'{width}-byte run flush'
        runs=[v for level in levels for v in level]
        assert sum(runs)==total
        while len(runs)>FAN:
            runs.sort()
            merged=sum(runs[:FAN])
            runs=[merged,*runs[FAN:]]
            size=(tape if width==28 else 0)+(total+merged)*width
            if size>peak:
                peak,peak_where=size,f'{width}-byte final merge'
            merges+=1
        steps[str(width)]=dict(initial_runs=generated,extra_merges=merges,readers=len(runs),capacity=capacity)
    upper=tape+2*(selectors+frequencies)
    assert peak<=upper
    return dict(tips=tips,retained_trees=trees,clade_occurrences=total,key_bytes=selectors,
                leaf_order_bytes=tape,frequency_bytes=frequencies,block_bytes=block,
                memory_limit=memory,fan_in=FAN,selection_peak_bytes=peak,peak_phase=peak_where,
                safe_upper_bytes=upper,sorts=steps)


def verify(roots,strict=True):
    cases=[]
    for root in roots:
        for path in sorted(root.glob('*/case.json')):
            row=json.loads(path.read_bytes())
            assert row['status']=='PASS'
            v=row['scale']
            actual=row['details']['selection_peak_bytes']
            computed=sizing(v['tips'],row['details']['samples'],v['memory_budget'])
            assert actual==computed['selection_peak_bytes'],(path.name,actual,computed)
            cases.append(dict(source=str(path),sha256=sha(path),predicted=computed,observed=actual,
                              difference=actual-computed['selection_peak_bytes']))
    assert cases
    if strict:assert len(cases)==6
    return cases


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--scales',type=Path,nargs='+',required=True)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--development',action='store_true')
    opt=p.parse_args()
    assert __debug__
    checks=verify(opt.scales,not opt.development)
    estimates=[sizing(100000,n,mib<<20) for mib in (256,4096) for n in (90000,100000)]
    result=dict(status='PASS',scope='logical temporary disk for external binary clade counting only',
        code_sha256=sha(Path('crates/tree/src/external.rs')),calibration=checks,
        estimates_only=estimates,full_100k_by_100k_annotation=False)
    with opt.out.open('x') as f:json.dump(result,f,indent=2)
    print(len(checks),'exact calibrations;',[(x['memory_limit']>>20,x['retained_trees'],
          x['selection_peak_bytes']) for x in estimates])
