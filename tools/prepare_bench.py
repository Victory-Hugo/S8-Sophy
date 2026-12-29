#!/usr/bin/env python3
"""Freeze full-size inputs. Never replace a previous batch with changed bytes."""
import hashlib, subprocess, collections, json, sys, os, shutil
from pathlib import Path
BASE=Path('benchmarks/raw/v1')
def sha(p):
    h=hashlib.sha256()
    with p.open('rb') as f:
        for buf in iter(lambda:f.read(1<<20),b''):h.update(buf)
    return h.hexdigest()
def digest(paths):
    return hashlib.sha256(''.join(f'{sha(p)}  {p.name}\n' for p in paths).encode()).hexdigest()
def audit(p,n,tips):
    with p.open('rb') as f:
        header=next(f)
        if tips:
            assert header.strip()==b'#NEXUS'
            for line in f:
                if line.strip()==b'Translate':break
            for i in range(1,tips+1):assert next(f).strip()==f'{i} T{i}{"," if i<tips else ";"}'.encode()
            for j in range(n):
                s=next(f)
                assert s.startswith(f'tree STATE_{j*1000} = [&R] '.encode())
                assert s.count(b'(')==s.count(b')')==tips-1
                assert s.count(b'[&rate=')==tips*2-1 and s.count(b':')==tips*2-2
                assert s.endswith(b';\n')
            assert next(f).strip()==b'End;'
            assert not f.read()
            return dict(nodes=n*(2*tips-1),tips=tips)
        assert len(header.split())==33
        import numpy as np
        sums=np.zeros(32)
        squares=np.zeros(32)
        for start in range(0,n,10000):
            import itertools
            block=b''.join(itertools.islice(f,10000))
            x=np.fromstring(block,sep=' ').reshape((-1,33))
            assert np.array_equal(x[:,0],np.arange(start,start+len(x))*1000)
            assert len(x)==10000 and np.isfinite(x).all() and np.min(x[:,25:])>0
            sums+=x[:,1:].sum(axis=0)
            squares+=np.square(x[:,1:]).sum(axis=0)
        assert not f.read()
        return dict(mean=(sums/n).tolist(),variance=(squares/n-(sums/n)**2).tolist())
def main():
    BASE.mkdir(exist_ok=True,parents=True)
    assert shutil.disk_usage(BASE).free>6*1024**3
    exe=BASE/'generator'
    src=Path('tools/workload.rs')
    subprocess.run(['rustc','--edition','2024','-O',src,'-o',exe],check=True)
    data={}
    names={}
    for kind,n,tips,chains in [('log',1000000,0,4),('tree',2500,1000,4),('tree',10000,1000,1)]:
        paths=[]
        for chain in range(1,chains+1):
            p=BASE/f'{kind}-{n}-{tips}-{chain}.{"log" if not tips else "trees"}'
            args=list(map(str,[kind,chain,n,tips]))
            tmp=p.with_suffix('.part')
            if not p.exists():
                with tmp.open('xb') as f:subprocess.run([exe,*args],stdout=f,check=True)
                tmp.rename(p)
            data[p.name]=dict(args=args,size=p.stat().st_size,sha256=sha(p),count=n,**audit(p,n,tips))
            paths.append(p)
            print(p.name,p.stat().st_size,data[p.name]['sha256'],flush=True)
        names['combine-'+kind if chains==4 else 'annotate']=paths
    names['analyse']=names['trace']=names['combine-log'][:1]
    batches={k:{'paths':[p.name for p in paths],'sha256':digest(paths)} for k,paths in names.items()}
    report=dict(freeze=sha(src),files=data,batches=batches)
    lock=Path('reports/workload-v1.json')
    if lock.exists():assert report==json.loads(lock.read_text())
    else:lock.write_text(json.dumps(report,indent=2,sort_keys=True))
if __name__=='__main__':main()
