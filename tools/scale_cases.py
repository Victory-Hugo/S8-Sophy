#!/usr/bin/env python3
"""Measure actual growing-tree merge, MCC+CA and exhaustive independent reread.

A workload-v1 chain is split into four disjoint, consecutive state ranges.
Merge uses zero burn-in to preserve the complete generated stream. The
annotation stage removes a single 10% prefix, without further thinning.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tempfile
import time

from measure import cg,date,host,lock,read_int,read_mem,run,save,sha
from partition_capacity import sizing


SCALES=((100,1000),(10000,10000),(100000,10000))
DIALECT='workload-v1'
GIB=1<<30


def oracle_plan(tips,retained):
    """Mirror scale_oracle.rs. The sort and attribute files have disjoint lifetimes."""
    assert tips>=2 and 0<retained<=65535 and retained*tips<2**32-1
    entries=(tips-1)*retained
    nodes=2*tips-1
    width=(tips-1).bit_length()
    tape=8*((tips*retained*width+63)//64+1)
    freq=2*entries
    spooled=16*entries
    shards=128
    sort_max=min(spooled,128<<20)
    # During scoring all write buffers and the input parser have been dropped.
    intake=tape+shards*(64<<10)+(2<<20)+384*tips
    scoring=tape+freq+sort_max+4*(tips+retained)+(1<<20)
    # Attributes follow selection after the permutation, ranks and sort files
    # have been released. Four f64 series per node grow by powers of two.
    per=max(5000000//retained,1024)
    files=(nodes+per-1)//per
    capacity=max(4,1<<(retained-1).bit_length())
    attributes=nodes*1536+files*(1<<19)+min(nodes,per)*4*8*capacity
    return dict(leaf_bits=width,permutation_bytes=tape,frequency_bytes=freq,
                sort_shards=shards,sort_buffer_max_bytes=sort_max,
                selection_bytes_spooled=spooled,attribute_spool_max_bytes=25*nodes*retained,
                peak_temp_estimate=max(spooled,25*nodes*retained),
                bulk_memory_estimate=max(intake,scoring,attributes)+(64<<20))


def require_oracle_memory(estimate):
    assert read_mem('MemAvailable')*1024>estimate+3*GIB, 'insufficient available host memory'
    limit=read_int(cg()/'memory.max')
    assert limit is None or limit>=estimate, 'oracle estimate exceeds local cgroup memory ceiling'


def generate(exe,path,first,n,tips,diverse):
    start=time.monotonic()
    args=[exe,'tree','1',str(n),str(tips),str(first)]
    if diverse:
        args.append('diverse')
    with path.open('xb') as f:
        sp.run(args,stdout=f,check=True)
        f.flush()
        os.fsync(f.fileno())
    return dict(command=list(map(str,args)),path=str(path),offset=first,count=n,
                wall_s=time.monotonic()-start,bytes=path.stat().st_size,sha256=sha(path))


def expected_stream(paths,tips):
    """Hash the exact merged header and every original tree line, without re-serialization."""
    body=hashlib.sha256()
    for i,path in enumerate(paths):
        with path.open('rb',buffering=2<<20) as f:
            header=b''.join(f.readline() for _ in range(tips*2+8))
            if not i:
                first=header
                body.update(first)
            assert header==first
            for line in f:
                if line==b'End;\n':
                    assert not f.read()
                    break
                body.update(line)
            else:
                raise RuntimeError('missing source trailer')
    body.update(b'End;\n')
    return body.hexdigest()


def checked(cmd,base,paths,temp=None,timeout=14400):
    info=run(cmd,base,paths=paths,temp=temp,cache='ambient',timeout=timeout)
    assert info['exit']==0 and not info['timeout'], 'see logs for '+str(base)
    assert not info['observer_errors'] and info['rss_kib']>0
    if temp:
        assert not list(temp.iterdir()), 'leftover temporary files'
    return info


def scenario(args,tips,n,diverse,output):
    started=date()
    variant='diverse' if diverse else 'local'
    path=output/f'{tips}-{n}-{variant}'
    path.mkdir()
    size=tips*n
    available=shutil.disk_usage('scratch').free
    # At most two complete streams during merge. After independent
    # verification reclaim the four components before annotation.
    input_estimate=size*66+tips*160
    selection=sizing(tips,n-n//10,args.memory_mib<<20)
    oracle=oracle_plan(tips,n-n//10)
    oracle_memory=oracle['bulk_memory_estimate']
    peak=max(args.temp_gib*GIB,oracle['peak_temp_estimate'])
    assert available>max(2*input_estimate,input_estimate+peak)+(8<<30)
    require_oracle_memory(oracle_memory)
    plan=dict(tips=tips,count=n,variant=variant,estimated_source_bytes=input_estimate,
              binary_selection_max_estimate_bytes=selection['safe_upper_bytes'],
              binary_selection_plan=selection,oracle_bulk_memory_estimate=oracle_memory,oracle_plan=oracle,
              temp_budget=args.temp_gib*GIB,memory_budget=args.memory_mib<<20,available_disk=available,
              generation='4 strictly consecutive slices, chain=1, seed=20261229, first state zero',
              started=started,formal_scale=(tips,n) in SCALES)
    save(path/'plan.json',plan)
    with tempfile.TemporaryDirectory(dir='scratch',prefix='scale-') as directory:
        work=Path(directory)
        temp=work/'tmp'
        temp.mkdir()
        inputs=[]
        sources=[]
        for i in range(4):
            lo=n*i//4
            count=n*(i+1)//4-lo
            chunk=work/f'part-{i}.trees'
            inputs.append(chunk)
            sources.append(generate(args.generator,chunk,lo,count,tips,diverse))
        expected=expected_stream(inputs,tips)
        save(path/'sources.json',dict(sources=sources,merged_sha256=expected))
        merged=work/'merged.trees'
        runtime=['--threads',str(args.threads),'--memory-limit',f'{args.memory_mib}MiB',
                 '--temp-dir',temp,'--temp-limit',f'{args.temp_gib}GiB','--progress=off']
        combine=[args.exe,'combine',*runtime,'--trees','--keep-states','--burnin-samples','0',
                 *inputs,'-o',merged]
        merge_info=checked(combine,path/'merge',inputs,temp)
        witness=checked([args.witness,merged,str(tips),'0',str(n)],path/'witness',[merged])
        readback=json.loads((path/'witness.out').read_text())
        assert readback['sha256']==expected
        assert readback['tips']==tips and readback['trees']==n
        assert readback['edges']==(tips*2-2)*n and readback['rate_fields']==(tips*2-1)*n
        assert readback['first_state']==0 and readback['last_state']==1000*(n-1)
        for chunk in inputs:
            chunk.unlink()
        tree=path/'mcc.nexus'
        summary=path/'annotation.json'
        annotate=[args.exe,'annotate',*runtime,'--burnin-percent','10','--external',
                  '--topology','mcc','--heights','ca','--format','native','--nexus-header',
                  '--tree-summary',summary,'-o',tree,merged]
        timing=checked(annotate,path/'annotate',[merged],temp)
        stats=json.loads(summary.read_text())
        assert stats['leaves']==tips and stats['samples']==n-n//10
        assert stats['settings']['external'] and stats['settings']['heights']=='ca'
        assert stats['settings']['hpd']==[0.95]
        assert stats['temp_peak_bytes']<=args.temp_gib*GIB
        assert stats['selection_peak_bytes']==selection['selection_peak_bytes']
        require_oracle_memory(oracle_memory)
        assert shutil.disk_usage(temp).free>oracle['peak_temp_estimate']+(8<<30)
        audit=checked([args.oracle,merged,tree,summary,temp],path/'oracle',[merged,tree,summary],temp)
        finding=json.loads((path/'oracle.out').read_text())
        assert finding['status']=='PASS' and finding['max_scaled_error']<=1e-10
        assert finding['nodes_verified']==tips*2-1 and finding['candidate_scores_checked']==n-n//10
        for key in ('permutation_bytes','frequency_bytes','selection_bytes_spooled','sort_shards'):
            assert finding[key]==oracle[key], key
        assert finding['sort_buffer_bytes']<=oracle['sort_buffer_max_bytes']
        assert finding['attribute_bytes_spooled']<=oracle['attribute_spool_max_bytes']
        assert finding['bytes_spooled']==finding['attribute_bytes_spooled']+finding['selection_bytes_spooled']
        result=dict(status='PASS',started=started,finished=date(),scale=plan,merged_sha256=expected,
                    merge=merge_info,annotation=timing,readback=readback,witness=witness,
                    oracle=audit,comparison=finding,annotation_sha256=sha(tree),summary_sha256=sha(summary),
                    details={k:stats[k] for k in ['samples','branches','source','score','passes','batches',
                            'temp_peak_bytes','selection_peak_bytes','reduction_peak_bytes','partition_cleanup']})
        save(path/'case.json',result)
        print(path.name,'PASS',finding['nodes_verified'],'nodes',finding['numeric_checks'],'fields',
              finding['max_scaled_error'],'max err',flush=True)
    return dict(case=path.name,path=str(path/'case.json'),sha256=sha(path/'case.json'),tips=tips,
                n=n,variant=variant,merge_s=merge_info['wall_s'],merge_kib=merge_info['rss_kib'],
                annotate_s=timing['wall_s'],annotate_kib=timing['rss_kib'],
                temporary_bytes=stats['temp_peak_bytes'],error=finding['max_scaled_error'])


def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--generator',type=Path,default=Path('benchmarks/raw/v1/generator'))
    p.add_argument('--witness',type=Path,default=Path('target/release/examples/stream_witness'))
    p.add_argument('--oracle',type=Path,default=Path('target/release/examples/scale_oracle'))
    p.add_argument('--threads',type=int,default=len(os.sched_getaffinity(0)))
    p.add_argument('--temp-gib',type=int,default=160)
    p.add_argument('--memory-mib',type=int,default=4096)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--scale',action='append',help='NxM, default all three scales')
    p.add_argument('--variant',choices=('local','diverse','both'),default='both')
    opt=p.parse_args()
    if not __debug__:
        p.error('assertions required')
    sizes=[tuple(map(int,v.split('x'))) for v in opt.scale] if opt.scale else SCALES
    variants=[False,True] if opt.variant=='both' else [opt.variant=='diverse']
    with lock():
        opt.out.mkdir(parents=True,exist_ok=False)
        machine=host()
        machine.update(hashes={str(p):sha(p) for p in (opt.exe,opt.oracle,opt.witness,opt.generator,
                       Path('tools/scale_cases.py'),Path('tools/workload.rs'),Path('tools/scale_oracle.rs'))})
        save(opt.out/'machine.json',machine)
        results=[]
        for tips,n in sizes:
            assert n>=4 and tips>=2
            for diverse in variants:
                results.append(scenario(opt,tips,n,diverse,opt.out))
                save(opt.out/'summary.json',results)
    return 0


if __name__=='__main__':
    sys.exit(main())
