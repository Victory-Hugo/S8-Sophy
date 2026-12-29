#!/usr/bin/env python3
"""Exact full-pair ESS growth, with an independent clade bitset implementation.

Delphy's reader requires two delimiters on their own lines. Both executables
read exactly the same whitespace-adjusted NEXUS file, with every tree line
from workload v1 left intact.
"""
import argparse
from collections import Counter
import csv
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess as sp
import tempfile

from measure import date,host,lock,save,sha
from scale_cases import checked
from tree_reference import REV

MARK=re.compile(rb'([0-9]+|\))(?=\[&rate=)')


def generate(generator, src, n, tips):
    args=[str(generator),'tree','1',str(n),str(tips),'0']
    raw=hashlib.sha256()
    body=hashlib.sha256()
    with sp.Popen(args,stdout=sp.PIPE) as p,src.open('xb') as out:
        for i,line in enumerate(p.stdout):
            raw.update(line)
            if i==0:
                assert line==b'#NEXUS\n'
                line+=b'\n'
            if i==tips*2+7:
                assert line.strip()==f'{tips} T{tips};'.encode()
                line=line[:-2]+b'\n;\n'
            if line.startswith(b'tree '): body.update(line)
            out.write(line)
        assert p.wait()==0
    return dict(argv=args,raw_sha256=raw.hexdigest(),body_sha256=body.hexdigest(),sha256=sha(src),
                size=src.stat().st_size,normalization='add blank after #NEXUS, newline before Translate terminator')


def masks(src,n,tips):
    # Post-order tokens are sufficient on the strictly binary v1 workload.
    # A clade is represented by its entire leaf-membership integer.
    ids={}
    observed=[]
    for line in src.open('rb'):
        if not line.startswith(b'tree '): continue
        assert line.startswith(f'tree STATE_{len(observed)*1000} = '.encode())
        stack=[]
        indices=[]
        for match in MARK.finditer(line):
            v=match[0]
            if v!=b')':
                stack.append(1 << (int(v)-1))
            else:
                a,b=stack.pop(),stack.pop()
                assert a & b == 0
                mask=a|b
                stack.append(mask)
                indices.append(ids.setdefault(mask,len(ids)))
        assert stack==[(1<<tips)-1] and len(indices)==tips-1
        # Exclude the root, present in every tree.
        bits=bytearray((len(ids)+7)//8)
        for v in indices[:-1]:
            bits[v//8] |= 1 << (v%8)
        observed.append(int.from_bytes(bits,'little'))
        assert observed[-1].bit_count()==tips-2
    assert len(observed)==n
    return observed,len(ids)-1


def compare(src,n,tips,report,upstream,matrix):
    binary,clades=masks(src,n,tips)
    ref=upstream['chain_results'][0]
    chain=report['chains'][0]
    assert ref['num_samples']==chain['samples']==n and ref['burn_in_samples']==0
    assert len(report['clades'])==clades
    assert report['pairs']==chain['pairs']==n*(n-1)//2
    histogram=Counter()
    sums=[0]*n
    labels=[f'1:{i}:{i*1000}' for i in range(n)]
    with matrix.open() as f:
        table=csv.reader(f,delimiter='\t')
        assert next(table)==['chain:index:state',*labels]
        for i,x in enumerate(binary):
            row=next(table)
            assert row[0]==labels[i]
            distances=[(x^y).bit_count() for y in binary]
            assert distances==list(map(int,row[1:]))==ref['d_ij'][i],i
            histogram.update(str(v) for v in distances[i+1:])
            for lag,v in enumerate(distances[i:]): sums[lag]+=v*v
            item=chain['distance_trace'][i]
            assert item['source']['state']==i*1000 and item['symmetric_rf']==distances[0]
        assert next(table,None) is None
    assert histogram==chain['within_rf']
    assert sums==chain['lag_squares'] and chain['lag_pairs']==list(range(n,0,-1))
    variance=sum(sums)/(n*(n-1))
    assert variance>0 and variance==chain['variance']
    rho=[1-.5*v/(n-i)/variance for i,v in enumerate(sums)]
    stop=next((i for i in range(1,n) if rho[i-1]+rho[i]<=0),n)
    assert stop==chain['cutoff'] and len(rho)==len(ref['rho_s'])==len(chain['rho'])
    act=1.0
    for v in rho[1:stop]: act+=2*v
    assert act>0
    base=rho+[act,n/act]
    errors=[]
    for values in [chain['rho']+[chain['act'],chain['ess']],
                   ref['rho_s']+[ref['auto_correlation_time'],ref['effective_sample_size']]]:
        for a,b in zip(values,base,strict=True):
            e=abs(a-b)/abs(b) if b else abs(a)
            assert math.isfinite(e) and e <= (1e-6 if b else 1e-10)
            errors.append(e)
    return dict(status='PASS',trees=n,tips=tips,checked_cells=n*n,pairs=chain['pairs'],
                distinct_splits=clades,cutoff=stop,variance=variance,act=act,ess=n/act,
                max_diagnostic_error=max(errors))


def scenario(o,n):
    folder=o.out/str(n)
    folder.mkdir()
    with tempfile.TemporaryDirectory(dir='scratch',prefix='ess-') as d:
        src=Path(d)/'posterior.trees'
        meta=generate(o.generator,src,n,o.tips)
        save(folder/'input.json',meta)
        table=folder/'rf.tsv'
        target=folder/'result.json'
        own=checked([o.exe,'treetrace','--burnin-samples','0','--threads',str(o.threads),
                     '--compact-clades','--matrix',table,'-o',target,src],folder/'sophy',[src])
        ref=checked([o.delphy,'--burnin-trees','0',src],folder/'delphy',[src])
        oracle=folder/'delphy.out'
        result=compare(src,n,o.tips,json.loads(target.read_bytes()),json.loads(oracle.read_bytes()),table)
        proof=dict(input=meta,sophy=own,reference=ref,comparison=result,
                   sha256={f.name:sha(f) for f in [table,target,oracle]})
        save(folder/'comparison.json',proof)
        return dict(**result,seconds=own['wall_s'],rss_kib=own['rss_kib'],
           reference_s=ref['wall_s'],reference_rss_kib=ref['rss_kib'],
           evidence=str(folder/'comparison.json'),sha256=sha(folder/'comparison.json'))


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--delphy',type=Path,default=Path('references/delphy-tree-ess/target/release/calc-tree-ess'))
    p.add_argument('--generator',type=Path,default=Path('benchmarks/raw/v1/generator'))
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--threads',type=int,default=4)
    p.add_argument('--tips',type=int,default=1000)
    p.add_argument('--sizes',type=int,nargs='+',default=[100,500,1000])
    o=p.parse_args()
    if not __debug__:p.error('enable Python assertions')
    with lock():
        o.out.mkdir(parents=True,exist_ok=False)
        save(o.out/'machine.json',dict(**host(),delphy_revision=REV,
            hashes={str(f):sha(f) for f in [o.exe,o.delphy,o.generator,Path('tools/ess_scale.py')]}))
        results=[]
        for count in o.sizes:
            result=scenario(o,count)
            print(result,flush=True)
            results.append(result)
            save(o.out/'summary.json',results)
