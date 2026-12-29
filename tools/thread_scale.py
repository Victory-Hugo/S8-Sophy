#!/usr/bin/env python3
"""Non-ranking supplementary CPU-affinity and synchronous I/O measurements."""
import argparse
import json
import os
from pathlib import Path
import re
import tempfile

from benchmark import SPECS, Trials, validate_info
from measure import date, lock, run, save, sha


def io_floor(o,base,paths):
    with tempfile.TemporaryDirectory(dir=base) as d:
        copied=Path(d)/'copy'
        meta=run([o.copy,copied,*paths],base/'io-floor',paths=paths)
        assert not copied.exists() and meta['exit']==0 and not meta['timeout']
        lines=(base/'io-floor.out').read_text().splitlines()
        assert len(lines)==2
        scanned=sum(f.stat().st_size for f in paths)
        assert all(line.startswith(f'read={scanned} ') for line in lines)
        values={k:float(v) for k,v in re.findall(r'(\w+)=([0-9.]+)',' '.join(lines))}
        assert int(values['written'])==sum(f.stat().st_size-f.stat().st_size//10 for f in paths)
        assert values['scan_s']>0 and values['synced_copy_s']>=values['buffered_copy_s']>0
        return dict(values=values,raw=str(base/'io-floor.json'),sha256=sha(base/'io-floor.json'),
                    executable=sha(o.copy),units='seconds and bytes',duplicate_headers='unparsed body')


def measure(o):
    initial=sorted(os.sched_getaffinity(0))
    widths=sorted({1, min(len(initial),4), len(initial)})
    assert len(widths)>=2
    study=Trials(o.exe,o.out,Path('scratch/benchmark-classes'),len(initial))
    study.supplement=False
    result=dict(started=date(),status='RUNNING',widths=widths,cases={},io={},
                machine_sha256=sha(o.out/'machine.json'),formal=bool(o.bench and not o.case))
    for case in o.case or SPECS:
        spec=SPECS[case]
        work=spec['workload']
        folder=o.out/case
        folder.mkdir()
        paths=study.paths(work)
        entry=dict(status='RUNNING',input=study.inputs[work],runs=[])
        result['cases'][case]=entry
        expected=None
        if o.bench:
            pair=o.bench/case/'1/pair.json'
            ref=json.loads(pair.read_bytes())
            assert ref['case']==case and ref['trial']==1 and ref['comparison']['status']=='PASS'
            assert ref['commit']==study.system['git'] and entry['input']==ref['input']
            assert json.loads((o.bench/'machine.json').read_bytes())['sha256'][str(o.exe)]==sha(o.exe)
            expected=ref['sophy']['result']['sha256']
            entry.update(reference=str(pair),reference_sha256=sha(pair))
        if work.startswith('combine') and work not in result['io']:
            result['io'][work]=io_floor(o,folder,paths)
        for width in widths:
            part=folder/str(width)
            part.mkdir()
            study.threads=width
            try:
                os.sched_setaffinity(0,initial[:width])
                info,target=study.measure(case,paths,part,'sophy')
            finally:
                os.sched_setaffinity(0,initial)
            validate_info(info)
            assert info['cpu_ids']==initial[:width]
            actual=info['result']['sha256']
            expected=expected or actual
            match=expected==actual
            entry['runs'].append(dict(cpus=width,identical=match,output_sha256=actual,
                timescope=info['seconds'],wall_s=info['wall_s'],rss_kib=info['rss_kib'],cpu_s=info['cpu_s'],
                source=str(part/'sophy.json'),sha256=sha(part/'sophy.json')))
            save(o.out/'summary.json',result)
            assert match,case+' output changed with worker count'
            if work.startswith('combine'):target.unlink()
        for item in entry['runs']:
            item['speedup_from_one']=entry['runs'][0]['timescope']/item['timescope']
        entry.update(status='PASS',expected_sha256=expected)
        save(o.out/'summary.json',result)
    result.update(status='PASS',finished=date())
    save(o.out/'summary.json',result)


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    p.add_argument('--copy',type=Path,default=Path('scratch/io_floor'))
    p.add_argument('--out',required=True,type=Path)
    p.add_argument('--bench',type=Path,help='complete formal batch to cross-check')
    p.add_argument('--case',action='append',choices=list(SPECS))
    args=p.parse_args()
    assert __debug__
    with lock():measure(args)
