#!/usr/bin/env python3
"""Fixed topology stress. Every branch, sample summary and length is verified."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess as sp
import tempfile
from measure import date, host, lock, run, save, sha
from check_fixed import verify

DEFAULT = ((25001,512),(100000,32),(100000,128))


def generate(exe, folder, tips, n, conflict=False):
    path=folder/('changed.trees' if conflict else 'posterior.trees')
    argv=[str(exe),str(tips),str(n)]
    if conflict:
        argv.append('--conflict')
    with path.open('xb') as f:
        sp.run(argv,stdout=f,check=True)
    return path,dict(argv=argv,bytes=path.stat().st_size,sha256=sha(path))


def one(o,work,tips,draws):
    folder=o.out/f'{tips}-{draws}'
    folder.mkdir()
    temp=work/'tmp'
    temp.mkdir()
    data,src=generate(o.generator,work,tips,draws)
    shared=[o.exe,'annotate','--fixed-topology','--threads','4','--burnin-samples','0',
            '--topology','mcc','--heights','mean','--format','native','--nexus-header',
            '--temp-dir',temp,'--temp-limit','12GiB','--progress=off']
    save(folder/'input.json',src)
    rec=dict(started=date(),tips=tips,draws=draws,input=src,resources=[],status='RUNNING')
    for budget in (256,1024):
        label=f'{budget}MiB'
        tree=work/(label+'.tree')
        report=folder/(label+'-summary.json')
        cmd=[*shared,'--memory-limit',label,'--tree-summary',report,data,'-o',tree]
        info=run(cmd,folder/label,paths=[data],temp=temp)
        assert info['exit']==0 and not info['timeout'] and not info['observer_errors']
        assert not list(temp.iterdir())
        raw=json.loads(report.read_bytes())
        assert raw['settings']['fixed'] and raw['leaves']==tips
        assert raw['samples']==draws and raw['branches']==tips-1
        assert raw['settings']['hpd']==[0.95] and raw['score']==0
        assert raw['selection_peak_bytes']==0 and raw['temp_peak_bytes']<=12<<30
        assert raw['chains'][0]['first']['state']==0 and raw['chains'][0]['last']['state']==(draws-1)*1000
        digest=sha(tree)
        rec['resources'].append(dict(budget_mib=budget,sha256=digest,report_sha256=sha(report),
              passes=raw['passes'],batches=raw['batches'],temporary_bytes=raw['temp_peak_bytes'],**info))
        if budget==256:
            rec['oracle']=verify(tree,tips,draws)
            assert rec['oracle']['sha256']==digest
            assert rec['oracle']['nodes']==2*tips-1
            assert max(rec['oracle']['max_scaled_error'].values())<=1e-10
        else:
            assert rec['oracle']['sha256']==digest
        save(folder/'check.json',rec)
        tree.unlink()
    # Exercise the same input scale but replace a pair of nonsibling tip names
    # only in the last draw. No tree or sidecar may be published on rejection.
    data.unlink()
    changed,alternate=generate(o.generator,work,tips,draws,True)
    bad=work/'should-not-exist.tree'
    side=work/'should-not-exist.json'
    cmd=[*shared,'--memory-limit','256MiB','--tree-summary',side,changed,'-o',bad]
    info=run(cmd,folder/'conflict',paths=[changed],temp=temp)
    error=(folder/'conflict.err').read_text()
    assert info['exit']!=0 and not info['timeout'] and '--fixed-topology mismatch' in error
    assert not bad.exists() and not side.exists() and not list(temp.iterdir())
    rec.update(finished=date(),status='PASS',negative=dict(result=info,input=alternate,
        last_invalid_state=(draws-1)*1000,stderr_sha256=sha(folder/'conflict.err'),unpublished=True))
    save(folder/'check.json',rec)
    return dict(tips=tips,draws=draws,rss_kib=[r['rss_kib'] for r in rec['resources']],
        seconds=[r['wall_s'] for r in rec['resources']],tree_sha256=digest,
        max_error=rec['oracle']['max_scaled_error'],evidence=str(folder/'check.json'),
        sha256=sha(folder/'check.json'),status=rec['status'])


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--out',type=Path,required=True)
    p.add_argument('--generator',type=Path,default=Path('scratch/fixed_workload'))
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--scale',action='append')
    opt=p.parse_args()
    if not __debug__: p.error('enable Python assertions')
    scales=[tuple(map(int,s.split('x'))) for s in opt.scale] if opt.scale else DEFAULT
    with lock():
        opt.out.mkdir(parents=True,exist_ok=False)
        save(opt.out/'machine.json',dict(**host(),hashes={str(file):sha(file) for file in
          [opt.exe,opt.generator,Path('tools/fixed_workload.rs'),Path('tools/check_fixed.py'),Path('tools/fixed_cases.py')]}))
        results=[]
        for tips,n in scales:
            assert tips>3 and n>1 and shutil.disk_usage('scratch').free>tips*n*75+(13<<30)
            with tempfile.TemporaryDirectory(dir='scratch',prefix='fixed-') as d:
                value=one(opt,Path(d),tips,n)
                print(value,flush=True)
                results.append(value)
                save(opt.out/'summary.json',results)
