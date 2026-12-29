#!/usr/bin/env python3
"""Rehydrate pinned public references using an isolated cache, or verify offline.

The frozen asset list records whether a publisher digest was actually provided.
Locally recorded checksums allow reproducible reruns but are not signatures.
The reference trees and traces are synthetic and handled by separate drivers.
"""
import argparse
import concurrent.futures as cf
import csv
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess as sp
import sys
import tarfile
import tempfile
from xml.etree import ElementTree as ET
from zipfile import ZipFile

from measure import date, save, host
from prepare_bench import sha
import tree_reference

ROOT=Path('references')
SPEC=Path('tools/upstream')
RELEASES=ROOT/'releases'
JDK=ROOT/'jdk-21.0.13.1+2'
FX=ROOT/'fx/beast/jre'
FILES={
    'tracer':('Tracer_v1.7.2.tgz','lib/tracer.jar','LGPL-2.0-or-later','src/tracer/application/TracerApp.java'),
    'beastx':('BEAST_X_v10.6.0.tgz','BEASTv10.6.0/lib/beast.jar','LGPL-2.1','LICENSE'),
    'beast2-base':('BEAST.base.package.v2.7.8.zip','base/lib/BEAST.base.jar','LGPL-2.1','COPYING'),
    'beast2-app':('BEAST.app.package.v2.7.8.zip','app/lib/BEAST.app.jar','LGPL-2.1','LICENSE.txt'),
    'delphy':('','','MIT','LICENSE')
}


def read(path):
    with path.open(encoding='utf-8') as f:
        return list(csv.DictReader(f,delimiter='\t'))


def check(condition,description):
    if not condition:
        raise ValueError(description)


def public_download(asset,offline):
    target=ROOT/asset['file']
    if not target.exists():
        if offline:
            raise FileNotFoundError(asset['file'])
        with tempfile.NamedTemporaryFile(dir=ROOT) as temp:
            sp.run(['curl','--retry','3','--max-time','900','-fsSL',asset['url'],'-o',temp.name],check=True)
            check(sha(Path(temp.name))==asset['sha256'],'download checksum '+asset['file'])
            os.link(temp.name,target)
    check(sha(target)==asset['sha256'],'cache checksum '+asset['file'])


def checkout(row,offline):
    target=ROOT/row['id']
    rev=row['commit']
    src='https://github.com/'+row['repo']+'.git'
    if not (target/'.git').exists():
        if offline:
            raise FileNotFoundError(row['id'])
        with tempfile.TemporaryDirectory(dir=ROOT) as temp:
            folder=Path(temp)/'source'
            sp.run(['git','init','-q',folder],check=True)
            sp.run(['git','-C',folder,'fetch','--depth=1',src,rev],check=True)
            sp.run(['git','-C',folder,'checkout','--detach','-q',rev],check=True)
            folder.rename(target)
    def git(*args):
        return sp.check_output(['git','-C',target,*args],text=True).strip()
    check(git('rev-parse','HEAD')==rev and not git('status','--porcelain'),
          'unexpected reference revision or local changes '+row['id'])
    return git('rev-parse','HEAD^{tree}')


def unpack(name,destination,required):
    package=ROOT/name
    # Only after verifying the pinned archive. Do not overlay an existing
    # installation. Multiple tarballs share a parent, never a file.
    if all((destination/p).is_file() for p in required):
        return
    with tempfile.TemporaryDirectory(dir=ROOT) as stage:
        if name.endswith('.zip'):
            with ZipFile(package) as z:
                z.extractall(stage)
        else:
            sp.run(['tar','-xzf',package,'-C',stage],check=True)
        destination.mkdir(exist_ok=True,parents=True)
        for src in Path(stage).iterdir():
            if src.name.startswith('._'):
                continue
            out=destination/src.name
            check(not out.exists(),'incomplete extraction, inspect '+str(out))
            src.rename(out)


def bytes_hash(data):
    return hashlib.sha256(data).hexdigest()


def extracted(package,member,location):
    if package.endswith('.zip'):
        with ZipFile(ROOT/package) as z:
            expected=bytes_hash(z.read(member))
    else:
        with tarfile.open(ROOT/package) as t:
            expected=bytes_hash(t.extractfile(member).read())
    actual=sha(location)
    check(expected==actual,'installed archive member mismatch '+str(location))
    return actual


def prepare():
    unpack(FILES['tracer'][0],RELEASES,['lib/tracer.jar'])
    unpack(FILES['beastx'][0],RELEASES,['BEASTv10.6.0/lib/beast.jar'])
    unpack('BEAST.v2.7.7.Linux.x86.tgz',ROOT/'fx',['beast/jre/bin/java'])
    unpack('jdk.tar.gz',ROOT,[JDK.name+'/bin/java'])
    packages=ROOT/'packages'
    packages.mkdir(exist_ok=True)
    for name in ['base','app']:
        folder=RELEASES/name
        package=FILES['beast2-'+name][0]
        unpack(package,folder,['version.xml','lib/BEAST.'+name+'.jar'])
        for asset in ('version.xml','BEAST.'+name+'.src.jar'):
            extracted(package,asset,folder/asset)
        alias=packages/('BEAST.'+name)
        if not alias.exists():
            alias.symlink_to(Path('../releases')/name,target_is_directory=True)
        check(alias.resolve()==folder.resolve(),'verify package directory '+name)
        header=ET.parse(alias/'version.xml').getroot()
        check(header.attrib['version']=='2.7.8' and header.attrib['name']==alias.name,'expected 2.7.8')
    extracted('jdk.tar.gz',JDK.name+'/bin/java',JDK/'bin/java')
    extracted('BEAST.v2.7.7.Linux.x86.tgz','beast/jre/bin/java',FX/'bin/java')


def source_check(name):
    package=RELEASES/name/('BEAST.'+name+'.src.jar')
    source=ROOT/('beast2-'+name)/'src'
    with ZipFile(package) as z:
        rows={}
        for label in z.namelist():
            if label.endswith('.java'):
                disk=source/label
                rows[label]=dict(distribution=bytes_hash(z.read(label)),
                                 pinned=sha(disk) if disk.exists() else None)
    different=[k for k,v in rows.items() if v['pinned']!=v['distribution']]
    return dict(checked=len(rows),different=different,files=rows,source_archive=sha(package))


def ensure_ess(offline):
    folder=ROOT/'delphy-tree-ess'
    binary=folder/'target/release/calc-tree-ess'
    if not binary.exists():
        if offline:
            raise FileNotFoundError('tree ESS validation executable missing')
        sp.run([sys.executable,'tools/tree_reference.py',folder],check=True)
    for row in read(SPEC/'ess-source.tsv'):
        check(sha(folder/'tree-ess'/row['file'])==row['sha256'],'ESS source mismatch '+row['file'])
    return binary


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--offline',action='store_true')
    ap.add_argument('--out',type=Path,default=Path('reports'))
    opt=ap.parse_args()
    opt.out.mkdir(exist_ok=True,parents=True)
    ROOT.mkdir(exist_ok=True)
    specs=read(Path('specs/references.tsv'))
    assets={a['file']:a for a in read(SPEC/'assets.tsv')}
    with cf.ThreadPoolExecutor(4) as pool:
        trees=list(pool.map(lambda row:checkout(row,opt.offline),specs))
        list(pool.map(lambda row:public_download(row,opt.offline),assets.values()))
    prepare()
    tree_ess=ensure_ess(opt.offline)
    compared={key:source_check(key) for key in ['base','app']}
    save(opt.out/'package-sources.json',compared)
    machine=host()
    rows=[]
    for ref,tree in zip(specs,trees):
        key=ref['id']
        package,member,license_name,legal=FILES[key]
        asset=assets.get(package,{})
        if member:
            location=RELEASES/member
            digest=extracted(package,member.split('/',1)[1] if key.startswith('beast2-') else member,location)
        else:
            location=ROOT/key/'core/beasty_output.cpp'
            digest=sha(location)
        rows.append([key,ref['version'],ref['commit'],tree,
                     'https://github.com/'+ref['repo']+'/tree/'+ref['commit'],
                     asset.get('url','source-only'),asset.get('sha256','source-only'),
                     asset.get('verification','git commit'),str(location),digest,license_name,
                     str(ROOT/key/legal),sha(ROOT/key/legal)])
    for key,name,home,legal,licensed in [
        ('temurin','jdk.tar.gz',JDK,'legal/java.base/LICENSE','GPL-2.0 with Classpath Exception'),
        ('fx-jre','BEAST.v2.7.7.Linux.x86.tgz',FX,'legal/java.base/LICENSE','GPL-2.0 with Classpath Exception'),
        ('fx-launcher','launcher.jar',ROOT,'beast2-base/COPYING','LGPL-2.1')]:
        asset=assets[name]
        path=home/('launcher.jar' if key=='fx-launcher' else 'bin/java')
        rows.append([key,asset['release'],'distribution','distribution',asset['url'],
                     asset['url'],asset['sha256'],asset['verification'],str(path),sha(path),
                     licensed,str(home/legal),sha(home/legal)])
        if key!='fx-launcher':
            proc=sp.run([path,'-version'],capture_output=True,text=True,check=True)
            machine[key]=proc.stderr.strip().splitlines()
    legal=ROOT/'delphy-tree-ess/tree-ess/LICENSE'
    rows.append(['calc-tree-ess','source',tree_reference.REV,tree_reference.TREE,
                 'https://github.com/'+tree_reference.REPO+'/tree/'+tree_reference.REV+'/tree_ess',
                 'cargo build --release --locked',sha(SPEC/'ess-source.tsv'),'verified Git blobs + SHA-256',
                 str(tree_ess),sha(tree_ess),'MIT',str(legal),sha(legal)])
    at=date()
    with (opt.out/'upstream.lock.tsv').open('w',encoding='utf-8') as out:
        w=csv.writer(out,delimiter='\t',lineterminator='\n')
        w.writerow('id version commit tree source asset sha256 verification loaded_path loaded_sha256 license license_file license_sha256 verified_at'.split())
        for row in rows:
            w.writerow([*row,at])
    machine.update(verified_at=at,upstream_lock=sha(opt.out/'upstream.lock.tsv'),
                   packaged_sources=sha(opt.out/'package-sources.json'),java_classpath={
                   'tracer':['lib/tracer.jar'],'beastx':['BEASTv10.6.0/lib/beast.jar'],
                   'beast2':['../launcher.jar','app/lib/BEAST.app.jar','base/lib/BEAST.base.jar']},
                   classpath_base=str(RELEASES))
    save(opt.out/'upstream-runtime.json',machine)
    print('checked',len(specs),'commits,',len(assets),'assets,',len(rows),'lock entries')
    for name,result in compared.items():
        print(name,result['checked'],'Java files, differing from pinned commit',result['different'])


if __name__=='__main__':
    main()
