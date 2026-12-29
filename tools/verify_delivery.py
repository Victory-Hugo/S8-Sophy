#!/usr/bin/env python3
"""Check local Sophy archives without Git, unpacking files, or executing their contents.

This is a consistency check against the supplied receipts. It does not authenticate
an untrusted publisher or repeat the scientific comparisons.
"""
import argparse
import csv
from fractions import Fraction
import hashlib
import io
import json
from pathlib import Path, PurePosixPath
import re
from statistics import median
import tarfile
import zipfile


LINUX='sophy-linux-x86_64.tar.gz'
SOURCE='sophy-source.tar.gz'
WINDOWS='sophy-windows-x86_64.zip'
PROOF='sophy-evidence.tar.gz'
WIN_CHECK='reports/evidence/windows/verification.json'
INDEX={'revision.json','reports/check-release.json','reports/evidence/delivery.json',
       'reports/benchmarks.tsv','reports/gui.tsv','reports/coverage.tsv','reports/discovery.tsv',
       'specs/requirements.tsv','specs/gui.tsv','specs/benchmarks.tsv','REVISION',WIN_CHECK}
OMIT={'.git','.java','.userPrefs','.sophy','__pycache__','node_modules','.local','worktrees',
      'references','target','scratch','datasets','Sophy-UI-Kit'}


def require(ok,message):
    if not ok:
        raise ValueError(message)


def digest(stream,remember=False):
    value=hashlib.sha256()
    size=0
    keep=bytearray()
    while part:=stream.read(1<<20):
        value.update(part)
        size+=len(part)
        if remember:
            require(size<=16<<20,'oversized ledger file')
            keep.extend(part)
    return value.hexdigest(),bytes(keep)


def members(path):
    base=path.name.removesuffix('.tar.gz').removesuffix('.zip')
    contents={}
    index={}
    def accept(name,stream):
        key=name.removeprefix(base+'/')
        require(name==base+'/'+key and key and key not in contents and name.isprintable()
                and not any(c in name for c in ':\\') and all(
                    part not in ('','.','..') and part not in OMIT for part in name.split('/')),
                'invalid or duplicate member in '+path.name)
        require(PurePosixPath(name).suffix not in {'.pyc','.class','.jar','.jmod'},'unexpected cache or reference')
        if path.name==PROOF:require(not key.startswith('reports/private/'),'private diagnostics')
        contents[key],data=digest(stream,key in INDEX)
        if key in INDEX:index[key]=data
    if path.suffix=='.zip':
        with zipfile.ZipFile(path,'r') as z:
            for info in z.infolist():
                require(info.external_attr>>28==8,'unexpected ZIP entry')
                with z.open(info) as stream:accept(info.filename,stream)
    else:
        with tarfile.open(path,'r|gz') as archive:
            for info in archive:
                require(info.isfile() and not any((info.uid,info.gid,info.uname,info.gname)),
                        'unexpected tar entry or owner')
                if path.name==LINUX and '/bin/' in info.name:
                    require(info.mode&0o111,'missing execute bit')
                with archive.extractfile(info) as stream:accept(info.name,stream)
    return contents,index


def table(index,path):
    return list(csv.DictReader(io.StringIO(index[path].decode('utf-8'),newline=''),delimiter='\t'))


def keyed(rows,key):
    result={r[key]:r for r in rows}
    require(len(result)==len(rows) and all(result),'empty or duplicate key '+key)
    return result


def proofs(contents,index,head):
    seen=set()
    def checked(r):
        path=r['evidence']
        require(r['commit']==head and path.startswith('reports/evidence/') and
                contents[path]==r['sha256'] and r['sha256'] not in seen,'invalid evidence '+path)
        seen.add(r['sha256'])
    seed=keyed(table(index,'specs/requirements.tsv'),'id')
    new=keyed(table(index,'reports/discovery.tsv'),'id')
    gui=keyed(table(index,'specs/gui.tsv'),'id')
    require(len(seed)==97 and len(new)>=379 and len(gui)==29 and set(seed).isdisjoint(new),'requirement lists')
    for name,expected in [('coverage',set(seed)|set(new)),('gui',set(gui))]:
        ledger=keyed(table(index,'reports/'+name+'.tsv'),'id')
        require(set(ledger)==expected,'incomplete '+name)
        for r in ledger.values():
            require(r['status']=='PASS',r['id'])
            checked(r)
    scenarios=keyed(table(index,'specs/benchmarks.tsv'),'case')
    require(len(scenarios)==9,'missing benchmark definitions')
    measures={case:{} for case in scenarios}
    inputs={}
    for r in table(index,'reports/benchmarks.tsv'):
        checked(r)
        name=r['case']
        n=int(r['trial'])
        work=scenarios[name]['workload']
        require(r['correct']=='PASS' and n not in measures[name] and
                inputs.setdefault(work,r['input_sha256'])==r['input_sha256'],'performance receipt '+name)
        fields=[Fraction(r[k]) for k in ('reference_s','sophy_s','reference_rss_kib','sophy_rss_kib')]
        require(all(x>0 for x in fields),'nonpositive timings')
        measures[name][n]=fields
    for name,group in measures.items():
        spec=scenarios[name]
        require(len(group)>=int(spec['min_trials']) and sorted(group)==list(range(1,len(group)+1)),
                'trial count '+name)
        a,b,c,d=[median(col) for col in zip(*group.values())]
        require(a/b>=Fraction(spec['min_speedup']) and d/c<=Fraction(spec['max_rss_ratio']),
                'performance threshold '+name)
    print(len(seed)+len(new),'requirements,',len(gui),'desktop cases,',
          sum(map(len,measures.values())),'measured pairs checked')


def verify(folder):
    checksums={}
    for line in (folder/'SHA256SUMS').read_text().splitlines():
        digest_text,name=line.split('  ',1)
        require(name not in checksums and name in (LINUX,SOURCE,PROOF,WINDOWS),'unexpected archive name')
        require(re.fullmatch('[0-9a-f]{64}',digest_text),'invalid digest')
        with (folder/name).open('rb') as stream:
            require(digest(stream)[0]==digest_text,'checksum mismatch '+name)
        checksums[name]=digest_text
    require({LINUX,SOURCE,PROOF}.issubset(checksums),'incomplete delivery')
    contents,index=members(folder/PROOF)
    revision=json.loads(index['revision.json'])
    head=revision['commit']
    release=json.loads(index['reports/check-release.json'])
    expected=json.loads(index['reports/evidence/delivery.json'])
    require(re.fullmatch(r'[a-f0-9]{40}|[a-f0-9]{64}',head) and head==expected['commit']==release['commit']
            and expected['status']==release['status']=='PASS' and release['exit']==0
            and release['stage']=='check-release' and contents[release['log']]==release['sha256'],'release verdict')
    require(expected['archives']==revision['archives'] and {r['name']:r['sha256'] for r in expected['archives']}
            =={name:h for name,h in checksums.items() if name!=PROOF},'archive set changed')
    if WINDOWS in checksums:
        native=json.loads(index[WIN_CHECK])
        require(native['status']=='PASS' and native['negative_controls']==10 and
                native['windows_sha256']==contents['reports/evidence/windows/summary.json'],
                'Windows runtime comparison')
        require(set(native['commands'])==set('analyse trace combine annotate treetrace demography monitor'.split()),
                'Windows command set')
        for action,r in native['commands'].items():
            root='reports/evidence/windows/'
            require(r['status']=='PASS' and contents[root+action+'.json']==r['sha256']
                    and contents[root+'linux/'+action+'.json']==r['linux_sha256'],'raw command outputs '+action)
            if action!='monitor':
                require(r['sha256']==r['linux_sha256']==r['compared_sha256'],'command bytes '+action)
    proofs(contents,index,head)
    for entry in expected['archives']:
        name=entry['name']
        path=folder/name
        payload,metadata=members(path)
        require(metadata['REVISION'].decode('ascii').strip()==head and entry['bytes']==path.stat().st_size
                and entry['files']==len(payload),'revision or file count '+name)
        require('docs/README.md' in payload and 'LICENSE' in payload,'missing user manual or license')
        if name==SOURCE:
            for p,h in contents.items():
                if p=='KIT.sha256' or p.startswith(('tools/','specs/','tests/fixtures/')):
                    require(payload[p]==h,'source and evidence differ at '+p)
        else:
            executables=['sophy','sophy-desktop'] if name==LINUX else [
                'sophy.exe','sophy-desktop.exe','WebView2Loader.dll']
            for program in executables:
                require(payload['bin/'+program]==expected['artifacts'][program]['sha256'],'binary mismatch '+program)
            require('THIRD-PARTY-NOTICES.txt' in payload,'missing third-party notices')
        print(name,len(payload),'members OK')
    print('Local delivery verified',head)


if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('directory',nargs='?',type=Path,default=Path('dist'))
    verify(parser.parse_args().directory)
