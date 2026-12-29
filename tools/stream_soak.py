#!/usr/bin/env python3
"""Deterministic blocked 100k-tip NEXUS pipeline with end-to-end validation.

The generator writes to an anonymous pipe, which is incrementally hashed.
Each bounded shard is its own complete NEXUS file. Sophy stages that single
stream under its temp budget. A separate Rust reader checks every output
record, label, node attribute, edge, state, root height and digest. Each block
gets a durable receipt before the verified synthetic output is discarded.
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
import threading
import time

from measure import date, host, lock, run, save, sha


class Producer(threading.Thread):
    def __init__(self,argv,output,stderr):
        super().__init__(daemon=True)
        self.argv=argv
        self.output=output
        self.stderr=stderr
        self.result={'command':list(map(str,argv))}
        self.error=None

    def run(self):
        start=time.monotonic()
        h=hashlib.sha256()
        count=0
        try:
            with self.output as w, self.stderr.open('xb') as err:
                with sp.Popen(self.argv,stdout=sp.PIPE,stderr=err) as proc:
                    self.result['pid']=proc.pid
                    try:
                        while block:=proc.stdout.read(1<<20):
                            h.update(block)
                            count+=len(block)
                            w.write(block)
                    finally:
                        proc.stdout.close()
                    self.result.update(exit=proc.wait(),sha256=h.hexdigest(),bytes=count,
                                       elapsed_s=time.monotonic()-start)
        except Exception as exc:
            self.error=exc


def block(opt,base,first,n,previous):
    attempt=0
    while (base/f'{first:06d}-{attempt}').exists():
        attempt+=1
    root=base/f'{first:06d}-{attempt}'
    root.mkdir()
    generator=[opt.generator,'tree','1',str(n),str(opt.tips),str(first)]
    if opt.diverse:
        generator.append('diverse')
    assert shutil.disk_usage('scratch').free > n*opt.tips*160 + (8<<30), 'need space for one block and reserve'
    started=date()
    with tempfile.TemporaryDirectory(prefix='shard-',dir='scratch') as name:
        work=Path(name)
        output=work/'out.trees'
        temp=work/'tmp'
        temp.mkdir()
        # A stream can be staged once. Configure the cap for the maximum
        # length of a v1 shard, with space for header and token buffers.
        limit=(n*opt.tips*72 + opt.tips*40 + (4<<20))
        argv=[opt.exe,'combine','--trees','--keep-states','--burnin-samples','0',
              '--threads',str(opt.threads),'--memory-limit','1GiB','--temp-limit',str(limit),
              '--temp-dir',temp,'--progress=off','-','-o',output]
        r,w=os.pipe()
        with os.fdopen(r,'rb') as pipe:
            feed=Producer(generator,os.fdopen(w,'wb'),root/'generator.err')
            feed.start()
            info=run(argv,root/'sophy',temp=temp,cache='ambient',stdin=pipe)
        feed.join(timeout=30)
        save(root/'generator.json',feed.result)
        if feed.error:
            raise feed.error
        assert not feed.is_alive() and feed.result['exit']==0
        assert not info['timeout'] and info['exit']==0
        assert not info['observer_errors'] and info['rss_kib']>0 and info['fd_peak']>0
        assert info['temporary_peak_bytes']<=limit and not any(temp.iterdir())
        # Read the closed output via an independent binary, without running
        # the Sophy parser or a precomputed reference tree index.
        check=run([opt.verifier,output,str(opt.tips),str(first),str(n)],
                  root/'witness',cache='ambient')
        assert not check['timeout'] and check['exit']==0
        assert not check['observer_errors'] and check['rss_kib']>0
        result=json.loads((root/'witness.out').read_text())
        assert result['sha256']==feed.result['sha256']
        assert result['bytes']==feed.result['bytes']==output.stat().st_size
        assert result['tips']==opt.tips and result['trees']==n
        assert result['rate_fields']==(2*opt.tips-1)*n
        assert result['edges']==(2*opt.tips-2)*n
        assert result['first_state']==first*1000 and result['last_state']==(first+n-1)*1000
        if n>1:
            assert result['max_height_micro']>result['min_height_micro']
        artifacts={p.name:sha(p) for p in sorted(root.iterdir()) if p.is_file()}
        receipt=dict(started=started,finished=date(),offset=first,count=n,previous=previous,
                     verified=result,source=feed.result,sophy=info,independent=check,files=artifacts)
        save(root/'receipt.json',receipt)
        return root/'receipt.json'


def verify_chain(opt,records,previous,total):
    for row in records:
        assert Path(row['folder']).name==row['folder']
        root=opt.out/row['folder']
        f=root/'receipt.json'
        assert sha(f)==row['sha256']
        data=json.loads(f.read_text())
        assert data['previous']==previous and data['offset']==total
        assert data['count']==min(opt.block,opt.count-total)
        assert data['source']['sha256']==data['verified']['sha256']
        for info in (data['sophy'],data['independent']):
            assert not info['observer_errors'] and not info['timeout'] and info['rss_kib']>0
        assert data['sophy']['temporary_scans']>0
        for name,expected in data['files'].items():
            assert Path(name).name==name and sha(root/name)==expected
        previous=row['sha256']
        total+=data['count']
        yield total,previous,data


def batch(opt):
    manifest=opt.out/'manifest.json'
    checkpoint=opt.out/'checkpoint.json'
    spec=dict(tips=opt.tips,count=opt.count,block=opt.block,seed=20261229,diverse=opt.diverse,
              threads=opt.threads,hashes={str(p):sha(p) for p in (Path(__file__).relative_to(Path.cwd()),
              Path('tools/workload.rs'),Path('tools/stream_witness.rs'),Path('tools/measure.py'),
              opt.exe,opt.generator,opt.verifier)})
    if opt.resume:
        assert manifest.is_file() and checkpoint.is_file()
        assert json.loads(manifest.read_text())['spec']==spec, 'inputs, tools or flags changed'
        records=json.loads(checkpoint.read_text())['records']
    else:
        opt.out.mkdir(parents=True,exist_ok=False)
        save(manifest,dict(started=date(),spec=spec,machine=host()))
        records=[]
        save(checkpoint,dict(records=records))
    seed=previous=sha(manifest)
    total=0
    for total,previous,detail in verify_chain(opt,records,seed,0):
        pass
    if opt.resume and total:
        # Reproduce the last verified block as an additional test, never
        # count its trees twice or include its time in the unique workload.
        copy=block(opt,opt.out,detail['offset'],detail['count'],previous)
        assert json.loads(copy.read_text())['verified']==detail['verified']
        save(copy.parent/'restart.json',dict(reproduced=records[-1],sha256=sha(copy),status='PASS'))
        print('revalidated checkpoint',total,flush=True)
    completed=0
    while total<opt.count:
        n=min(opt.block,opt.count-total)
        path=block(opt,opt.out,total,n,previous)
        previous=sha(path)
        records.append(dict(folder=path.parent.name,sha256=previous))
        total+=n
        completed+=1
        save(checkpoint,dict(records=records,total=total))
        print(date(),total,'/',opt.count,'verified',previous,flush=True)
        if opt.stop_after and completed>=opt.stop_after and total<opt.count:
            return False
    details=[data for _,_,data in verify_chain(opt,records,seed,0)]
    verified=sum(v['verified']['trees'] for v in details)
    assert total==verified==opt.count
    summary=dict(started=json.loads(manifest.read_text())['started'],finished=date(),tips=opt.tips,trees=verified,
                 blocks=len(records),receipt_chain_sha256=previous,checkpoint_sha256=sha(checkpoint),
                 status='PASS',scope='blocked stream and independent reread',full_scale=(
                     opt.count==100000 and opt.tips==100000),
                 total_bytes=sum(v['verified']['bytes'] for v in details),
                 total_edges=sum(v['verified']['edges'] for v in details),
                 rate_fields=sum(v['verified']['rate_fields'] for v in details),
                 pipeline_s=sum(v['sophy']['wall_s'] for v in details),
                 verifier_s=sum(v['independent']['wall_s'] for v in details),
                 peak_rss_kib=max(v['sophy']['rss_kib'] for v in details),
                 peak_fds=max(v['sophy']['fd_peak'] for v in details),
                 peak_temporary_bytes=max(v['sophy']['temporary_peak_bytes'] for v in details))
    save(opt.out/'summary.json',summary)
    print(summary)
    return True


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--generator',type=Path,default=Path('benchmarks/raw/v1/generator'))
    p.add_argument('--verifier',type=Path,default=Path('target/release/examples/stream_witness'))
    p.add_argument('--tips',type=int,default=100000)
    p.add_argument('--count',type=int,default=100000)
    p.add_argument('--block',type=int,default=200)
    p.add_argument('--threads',type=int,default=6)
    p.add_argument('--diverse',action='store_true')
    p.add_argument('--resume',action='store_true')
    p.add_argument('--stop-after',type=int,help='interrupt at N complete blocks for restart testing')
    a=p.parse_args()
    if not __debug__ or a.tips<2 or min(a.count,a.block,a.threads)<1:
        p.error('validation requires assertions, positive sizes and at least two tips')
    with lock():
        sys.exit(0 if batch(a) else 75)
