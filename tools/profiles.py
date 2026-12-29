#!/usr/bin/env python3
"""Supplementary Linux profiles. These runs never enter the paired timing table."""
import argparse
import json
import os
from pathlib import Path
import re
import shutil
import subprocess as sp
import tempfile
from benchmark import Trials, SPECS
from measure import date, lock, host, save, sha, relative, warm


def profile_env():
    private=Path('.local/profiler/usr')
    env=dict(os.environ,LC_ALL='C')
    if (private/'libexec/valgrind').is_dir():
        env.update(PATH=str(private.resolve()/'bin')+':'+env['PATH'],
                   VALGRIND_LIB=str(private.resolve()/'libexec/valgrind'))
    return env


def parse_cache(path):
    events=totals=None
    counts={}
    fn='?'
    with path.open(errors='replace') as f:
        for s in f:
            if s.startswith('events:'):events=s.split()[1:]
            if s.startswith('summary:'):totals=list(map(int,s.split()[1:]))
            if s.startswith('fn='):fn=s[3:].strip()
            if s[0].isdigit():
                v=int(s.split()[1])
                counts[fn]=counts.get(fn,0)+v
    assert len(events)==len(totals)
    stats=dict(zip(events,totals))
    assert stats['Ir']>0 and stats['D1mr']>0 and stats['Dr']>0
    assert sum(counts.values())==stats['Ir']
    return dict(counts=stats,d1_miss_rate=(stats['D1mr']+stats['D1mw'])/(stats['Dr']+stats['Dw']),
                functions_by_instructions=sorted(counts.items(),key=lambda p:-p[1])[:20])


def parse_massif(path):
    frames=[]
    for line in path.read_text(errors='replace').splitlines():
        if line.startswith('snapshot='):frames.append({})
        if line.startswith('mem_'):
            k,v=line.split('=')
            frames[-1][k]=int(v)
    assert frames and all('mem_heap_B' in f and 'mem_heap_extra_B' in f for f in frames)
    return dict(samples=len(frames),peak_heap_bytes=max(f['mem_heap_B'] for f in frames),
                peak_heap_with_metadata_bytes=max(f['mem_heap_B']+f['mem_heap_extra_B'] for f in frames))


def invoke(argv,env,base,output=None):
    t=date()
    p=sp.run(argv,env=env,stdout=sp.PIPE,stderr=sp.PIPE,timeout=1200)
    receipt={'started':t,'finished':date(),'argv':[relative(s) for s in argv],'exit':p.returncode}
    for extension,b in (('.out',p.stdout),('.err',p.stderr)):
        f=base.with_name(base.name+extension)
        f.write_text(relative(b.decode('utf-8','replace')))
        receipt[extension]=dict(path=str(f),sha256=sha(f))
    if output and output.exists():
        receipt['output_sha256']=sha(output)
        receipt['bytes']=output.stat().st_size
    save(base.with_name(base.name+'.json'),receipt)
    p.check_returncode()
    print(date(),base,flush=True)
    return receipt


def workload(o,b,case,d,env):
    spec=SPECS[case]
    w=spec['workload']
    dest=o.out/case
    dest.mkdir()
    f=d/'profile.result'
    temp=d/'working'
    temp.mkdir()
    full=b.paths(w)
    warm(full)
    cmd=b.command(spec,'sophy',full,f,temp)
    def baseline(label,args):
        r=invoke(args,env,dest/label,f)
        assert r['bytes']>0
        f.unlink()
        return r['output_sha256']
    perf=d/'perf.data'
    digest=baseline('cpu',['perf','record','-e','cpu-clock:u','-F','199','-o',perf,'--',*cmd])
    invoke(['perf','report','--stdio','-i',perf,'--sort','symbol','--percent-limit','0.5','--no-children'],
           env,dest/'functions')
    assert 'Samples:' in (dest/'functions.out').read_text()
    table=dest/'syscalls.txt'
    second=baseline('syscalls',['strace','-qq','-c','-f','-o',table,*cmd])
    assert digest==second,'inconsistent production profile exports'
    text=table.read_text()
    assert 'read' in text and 'write' in text and 'total' in text
    if o.bench:
        pair=json.loads((o.bench/case/'1/pair.json').read_bytes())
        assert pair['commit']==b.system['git'] and pair['comparison']['status']=='PASS'
        assert digest==pair['sophy']['result']['sha256']
    result=dict(perf='199 Hz user-mode software CPU clock, full frozen input',
        output_sha256=digest,inputs=b.inputs[w],syscalls_sha256=sha(table),
        syscalls=[s.split() for s in text.splitlines() if s.split() and
                  s.split()[-1] in ('read','write','futex','mmap','mprotect','fsync','fdatasync','lseek','brk')])
    # A separate prefix generated from the frozen input generator exercises
    # cache simulation and the allocator under instrumentation, never speed.
    tree=w in ('annotate','combine-tree')
    sources=[]
    for i in range(1,3 if w.startswith('combine') else 2):
        path=d/(str(i)+('.trees' if tree else '.log'))
        generate=[o.generator,'tree',str(i),'128','128'] if tree else [o.generator,'log',str(i),'6000']
        with path.open('xb') as out:sp.run(generate,stdout=out,check=True)
        sources.append(path)
    b.threads=1
    small=b.command(spec,'sophy',sources,f,temp)
    b.threads=len(os.sched_getaffinity(0))
    if '--burnin-states' in small:
        small[small.index('--burnin-states')+1]='600000'
    result['instrumented_input']=[dict(name=p.name,bytes=p.stat().st_size,sha256=sha(p)) for p in sources]
    expected=baseline('original',small)
    for t in ('massif','cachegrind'):
        target=dest/(t+'.txt')
        opts=['--cache-sim=yes','--branch-sim=yes'] if t=='cachegrind' else ['--time-unit=B','--stacks=no']
        args=['valgrind','--tool='+t,'--'+t+'-out-file='+str(target),*opts]
        debug=Path('.local/profiler/usr/lib/debug')
        if debug.is_dir():args.append('--extra-debuginfo-path='+str(debug.resolve()))
        assert baseline(t,[*args,*small])==expected
        result[t]=parse_massif(target) if t=='massif' else parse_cache(target)
        result[t]['raw_sha256']=sha(target)
    result.update(instrumented_output_sha256=expected,status='PASS')
    save(dest/'summary.json',result)
    return result


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    parser.add_argument('--generator',type=Path,default=Path('benchmarks/raw/v1/generator'))
    parser.add_argument('--out',type=Path,required=True)
    parser.add_argument('--bench',type=Path)
    parser.add_argument('--case',action='append',choices=list(SPECS))
    args=parser.parse_args()
    assert __debug__
    with lock():
        env=profile_env()
        b=Trials(args.exe,args.out,Path('scratch/benchmark-classes'),len(os.sched_getaffinity(0)))
        b.supplement=False
        summary=dict(started=date(),versions={},cases={},status='RUNNING')
        for exe in ('perf','valgrind','strace'):
            summary['versions'][exe]=sp.check_output([exe,'--version'],env=env,text=True).splitlines()[0]
        for case in args.case or ['trace-tracer','analyse-beast2','combine-log-beastx','combine-tree-beast2','annotate-beastx']:
            with tempfile.TemporaryDirectory(dir='scratch',prefix='profile-') as p:
                summary['cases'][case]=workload(args,b,case,Path(p),env)
            save(args.out/'summary.json',summary)
        summary.update(status='PASS',finished=date())
        save(args.out/'summary.json',summary)
