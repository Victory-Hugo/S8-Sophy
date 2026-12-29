#!/usr/bin/env python3
"""Replay exported v1 requests through a separate Rust service client and a real terminal.

Inputs are synthetic oracle directories. Never feed private paths into this test.
All comparisons use fresh targets. Real terminal output is decoded at cell level.
"""
import argparse
import csv
import fcntl
import hashlib
import json
import os
from pathlib import Path
import pty
import select
import struct
import subprocess as sp
import sys
import termios
import time
import traceback

sys.path.insert(0, '.local/python')
import pyte
from pdf_check import verify as pdf_verify
from io_extra import io_cases, io_truth

OUTPUTS = ('audit', 'mapping', 'raw-trace', 'selected-trace', 'pdf', 'svg', 'panel-data',
           'tree-output', 'clade-report', 'tree-summary', 'metrics', 'matrix', 'clade-sources',
           'snapshot-config')


def sha(p):
    with p.open('rb') as f:
        digest = hashlib.sha256()
        while data := f.read(1 << 20):
            digest.update(data)
        return digest.hexdigest()


def write(path, data):
    path.write_text(json.dumps(data,indent=2,ensure_ascii=False)+'\n')


class Terminal:
    def __init__(self, argv, folder, record):
        self.folder = folder
        self.master, self.slave = pty.openpty()
        self.before = termios.tcgetattr(self.slave)
        self.raw = bytearray()
        self.screen = pyte.Screen(134, 39)
        self.parser = pyte.ByteStream(self.screen)
        fcntl.ioctl(self.slave,termios.TIOCSWINSZ,struct.pack('HHHH',39,134,0,0))
        self.events = []
        record.update(terminal=[134,39],tui_argv=list(map(str,argv)),events=self.events)
        self.record = record
        self.p = sp.Popen(argv,stdin=self.slave,stdout=self.slave,stderr=self.slave,
                          env=dict(os.environ,TERM='xterm-256color'))
        self.exit_key = b'q'

    def __enter__(self):
        return self

    def until(self,*needles,keys=b'',timeout=12):
        if keys:
            os.write(self.master, keys)
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            text='\n'.join(x.rstrip() for x in self.screen.display)
            for needle in needles:
                if needle in text:
                    frame=f'frame-{len(self.events):02}.txt'
                    (self.folder/frame).write_text(text+'\n')
                    self.events.append(dict(keys=keys.decode(),match=needle,frame=frame,
                                            sha256=sha(self.folder/frame)))
                    return needle
            if select.select([self.master],[],[],0.04)[0]:
                data=os.read(self.master,65536)
                self.parser.feed(data)
                self.raw.extend(data)
            elif self.p.poll() is not None:
                break
        (self.folder/'unexpected.txt').write_text(text+'\n')
        raise AssertionError(('missing terminal text',needles))

    def __exit__(self,exc_type,exc,bt):
        try:
            os.write(self.master,self.exit_key)
            end=time.monotonic()+3
            while self.p.poll() is None and time.monotonic()<end:
                if select.select([self.master],[],[],.02)[0]:
                    self.raw.extend(os.read(self.master,65536))
            if self.p.poll() is None:
                self.p.terminate()
            code=self.p.wait(timeout=4)
            restored=termios.tcgetattr(self.slave)==self.before
            self.record.update(tui_exit=code,exit_key=self.exit_key.decode(),
                               terminal_restored=restored,pty_sha256=hashlib.sha256(self.raw).hexdigest())
            if exc_type is None:
                assert code==0 and restored, 'failed to restore terminal'
        finally:
            os.close(self.master)
            os.close(self.slave)


FIXTURES=Path('tests/fixtures')


def expected(group):
    with (FIXTURES/f'expected-{group}.tsv').open() as f:
        return list(csv.DictReader(f,delimiter='\t'))


def fixture_cases():
    modes=dict(X='beastx',FX='beast2')
    for name in ('statistics','burnin'):
        for n,row in enumerate(expected(name),1):
            args=(['analyse','--burnin-samples',row['burnin_samples']] if name=='statistics'
                  else ['combine','--preview','--burnin-percent',row['burnin_percent']])
            args.extend(['--compat',modes[row['profile']],str(FIXTURES/'inputs'/row['input'])])
            yield f'KIT-{name}-{n}',[],args,'fixture',None
    for label,files in [('one',['all.trees']),('two',['part1.trees','part2.trees'])]:
        yield (f'KIT-trees-{label}',[],['annotate','--burnin-samples','0','--topology','mcc',
               *[str(FIXTURES/'inputs'/f) for f in files]],'fixture',None)


def fixture_truth(ID, root, record):
    _,name,which=ID.split('-')
    observed=json.loads((root/'cli/main.out').read_text())
    rows=expected(name)
    if name=='trees':
        values={''.join(sorted(r['clade'])):r for r in observed}
        assert set(values)=={r['clade'] for r in rows}
        actual=[]
        truth=[]
        for row in rows:
            v=values[row['clade']]
            actual.append([row['clade'],v['count'],v['total'],v['support'],v['mean'],v['ca'],int(v['on_mcc'])])
            truth.append([row['clade'],int(row['count']),int(row['total']),float(row['support']),
                          float(row['mean_height_when_present']),float(row['mean_mrca_all_trees']),int(row['on_mcc'])])
    else:
        e=rows[int(which)-1]
        if name=='statistics':
            x=next(row for row in observed if row['column']=='x')
            actual=[x['median'],*x['hpd95']]
            truth=[float(e[k]) for k in ('x_median','x_hpd95_low','x_hpd95_high')]
        else:
            x,=observed['chains']
            actual=[x['input'],x['burned'],x['retained'],x['first_state']]
            truth=[int(e[k]) for k in ('input_count','removed_count','retained_count','first_source_state')]
    record.update(expected=truth,actual=actual,fixture_sha256=sha(FIXTURES/f'expected-{name}.tsv'))
    assert truth==actual, (truth,actual)


def cases(args):
    if args.fixtures:
        yield from fixture_cases()
        yield from io_cases(args.out / "extra-io")
    if args.trace:
        for line in (args.trace/'cases.jsonl').read_text().splitlines():
            row=json.loads(line)
            yield (row['discovery_ids'][0],row['discovery_ids'],row['argv'][1:],
                   'help' if not row['tui_argv'] else 'data',None)
    for root in (args.tree,args.ess):
        if root:
            for row in json.loads((root/'cases.json').read_text()):
                yield row['id'],row['discovery_ids'],row['sophy_argv'],row.get('kind','data'),None
    if args.io:
        for file in sorted(args.io.glob('*.json')):
            row=json.loads(file.read_text())
            if 'sophy_argv' not in row:
                continue
            original=row.get('sophy',{})
            argv=original.get('argv',[])[1:]
            kind='reject' if original.get('exit') else row['expect']
            yield row['case'],row['discovery_ids'],argv,kind,row.get('sophy_stdin')


def clean_args(args, folder):
    cleaned=[]
    it=iter(args)
    for token in it:
        if token=='--save-config':
            next(it)
        elif token in ('-o','--output') or token.removeprefix('--') in OUTPUTS:
            key='output' if token in ('-o','--output') else token[2:]
            suffix=Path(next(it)).suffix
            cleaned.extend([token,str(folder/(key+suffix))])
        else:
            cleaned.append(token)
    if '-o' not in cleaned and '--output' not in cleaned:
        cleaned.extend(['-o',str(folder/'main.out')])
    return cleaned


def request_variant(req, folder, stdin_file=None):
    req=json.loads(json.dumps(req))
    req['output']=str(folder/Path(req['output']).name)
    for key in OUTPUTS:
        if key in req['options']:
            req['options'][key]=str(folder/Path(req['options'][key]).name)
    # A terminal consumes stdin for its key reader. Point this one case at the
    # identical original byte stream. The other two hosts both use the pipe.
    if stdin_file:
        req['inputs']=[stdin_file if name=='-' else name for name in req['inputs']]
    return req


def invoke(argv, root, channel, record, stdin):
    result=sp.run(argv, input=stdin or b'',capture_output=True,timeout=45)
    meta=dict(argv=list(map(str,argv)),exit=result.returncode)
    for key,content in [('err',result.stderr),('out',result.stdout)]:
        path=root/(channel+'.'+key)
        path.write_bytes(content.replace(str(Path.cwd()).encode(),b'.')
                         .replace(str(Path.home()).encode(),b'<home>'))
        meta[key]=sha(path)
    record[channel]=meta
    return result.returncode


def interactive(args, ID, argv, kind, root, record):
    if argv and '--help' in argv:
        assert invoke([args.exe,*argv],root,'cli',record,None)==0
        assert b'Usage:' in (root/'cli.out').read_bytes()
    command=argv[0] if argv and argv[0]!='tui' else (
        'trace' if 'TRACER' in ID else 'combine' if kind=='cancel' else 'annotate')
    preferences=root/'saved.json'
    host=[args.exe,'tui','--action',command,'--color','always','--save-config',preferences]
    if 'TRACER' in ID:
        host.extend(['--compat','tracer'])
    with Terminal(host,root,record) as t:
        t.until('Sophy')
        if kind in ('empty','reject'):
            t.until('Error ·',keys=b'\r')
        elif kind in ('quit','cancel'):
            t.until('Parameters ·',keys=b'\t')
            t.until('Results ·',keys=b'\x1b')
        elif ID.endswith('-PREFERENCES'):
            t.until('Parameters ·',keys=b'\t')
            t.until('--config',keys=b'e')
            assert json.loads(preferences.read_text())['action']==command
        elif ID.endswith(('-CUT','-PASTE','-SELECT-ALL','-FIND','-DELETE')):
            t.until('search ›',keys=b'/')
            t.until('example',keys=b'\x1b[200~example\x1b[201~')
            t.until('examplZ',keys=b'\x7fZ')
            t.until('replaced',keys=b'\x15replaced')
            t.until('Results ·',keys=b'\r')
        else:
            t.until('WORKSPACE',keys=b'?')
            t.until('PARAMETERS')
            t.until('Replay ·',keys=b'!')
    record['scope']='non-numeric entry or unreachable control, see original desktop audit'


def outputs(root):
    return {p.name:sha(p) for p in sorted(root.iterdir()) if p.is_file()}


def replay(args, item, root, record):
    ID,ids,argv,kind,stdin_file=item
    if kind=='help' or not argv:
        interactive(args,ID,argv,kind,root,record)
        return
    dirs=[root/key for key in ('cli','core','tui')]
    for folder in dirs:
        folder.mkdir()
    cli,core,tui=dirs
    cfg=root/'cli.json'
    cmd=[args.exe,*clean_args(argv,cli),'--save-config',cfg]
    stdin=Path(stdin_file).read_bytes() if stdin_file else None
    if stdin is not None:
        record['stdin']={'path':stdin_file,'sha256':hashlib.sha256(stdin).hexdigest()}
    code=invoke(cmd,root,'cli',record,stdin)
    reject=kind=='reject'
    assert (code!=0)==reject, (code,kind)
    if not cfg.exists():
        assert code==2 and reject and not outputs(cli), 'expected request-level rejection'
        # Contradictory flags or an unknown option cannot be represented by
        # the typed model. Check the form fails closed on an incomplete request.
        interactive(args,ID,argv,kind,root,record)
        record['scope']='CLI rejected before request construction, TUI empty-input guard separately checked'
        return
    req=json.loads(cfg.read_text())
    record['request_sha256']=sha(cfg)
    record['input_sha256']={str(p):sha(p) for s in req['inputs'] if (p:=Path(s)).is_file()}
    write(root/'core.json',request_variant(req,core))
    write(root/'tui.json',request_variant(req,tui,stdin_file))
    core_code=invoke([args.core,root/'core.json'],root,'core',record,stdin)
    assert (core_code!=0)==reject, ('core exit',core_code)
    host=[args.exe,'tui','--config',root/'tui.json','--color','always']
    with Terminal(host,root,record) as t:
        t.until('Sophy')
        if req['inputs']:
            preview=t.until('Ready ·','Error ·')
            record['preview']=preview
        else:
            t.until('Ready')
        assert not outputs(tui), 'preview should never export'
        t.until('Replay ·',keys=b'!')
        t.until('sophy '+req['action'])
        t.until('Results ·',keys=b'!')
        if reject:
            # Change the status first, to prevent mistaking an earlier
            # preview error for the result of a new action.
            t.until('Changed ·',keys=b'c')
            for i in range(3 if req['action'] in ('analyse','trace','demography','monitor') else 2):
                os.write(t.master,b'c')
            t.until('Error ·',keys=b'x')
        else:
            assert t.until('Exported ·','Error ·',keys=b'x')=='Exported ·'
    collected={d.name:outputs(d) for d in dirs}
    record['outputs']=collected
    for pdf in sorted(cli.glob('*.pdf')):
        record.setdefault('pdf', {})[pdf.name]=pdf_verify([d/pdf.name for d in dirs])
    if reject:
        assert not any(collected.values()), 'unexpected partial file'
        record['scope']='all three hosts rejected, zero outputs'
    else:
        assert collected['cli'] and collected['cli']==collected['core']==collected['tui'], 'output mismatch'
        record['scope']='CLI, independent core host, PTY x export byte-identical'
        if kind=='fixture':
            fixture_truth(ID,root,record)
        elif kind=="io-extra":
            io_truth(ID,root,record)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    for k in ('trace','tree','ess','io'):
        ap.add_argument('--'+k,type=Path)
    ap.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    ap.add_argument('--core',type=Path,default=Path('target/release/examples/replay'))
    ap.add_argument('--out',type=Path,required=True)
    ap.add_argument('--only',nargs='+')
    ap.add_argument('--fixtures',action='store_true')
    opt=ap.parse_args()
    if not __debug__:
        raise RuntimeError('validation requires assertions')
    opt.out.mkdir(parents=True,exist_ok=False)
    dataset=list(cases(opt))
    if opt.trace:
        from trace_extra import cases as trace_cases, verify as trace_truth
        dataset.extend(trace_cases(opt.trace))
    if opt.only:
        dataset=[r for r in dataset if r[0] in opt.only]
    assert len(dataset)==len(set(r[0] for r in dataset))>0
    passed=0
    issues=[]
    covered=set()
    failed_ids=set()
    metadata=dict(exe=sha(opt.exe),core=sha(opt.core),driver=sha(Path(__file__)))
    with (opt.out/'cases.jsonl').open('x') as index:
        for i,item in enumerate(dataset,1):
            ID,ids,argv,kind,stdin_file=item
            root=opt.out/ID
            root.mkdir()
            record=dict(id=ID,discovery_ids=ids,kind=kind,source_arguments=argv,
                        build=metadata,status='FAIL')
            try:
                replay(opt,item,root,record)
                if kind=='trace-extra':
                    trace_truth(opt.trace,root,record)
                record['status']='PASS'
                passed+=1
                covered.update(ids)
            except Exception as exc:
                issues.append(ID)
                failed_ids.update(ids)
                record['error']=traceback.format_exc().replace(str(Path.cwd()),'.')
                print('ERROR',ID,str(exc)[:180],flush=True)
            file=root/'case.json'
            write(file,record)
            print(json.dumps(dict(id=ID,status=record['status'],discovery_ids=ids,
                                  evidence=str(file),sha256=sha(file))),file=index,flush=True)
            if i%30==0:
                print(f'{i}/{len(dataset)} checked, {passed} matched',flush=True)
    result=dict(checked=len(dataset),passed=passed,failed=issues,covered=sorted(covered-failed_ids))
    print(len(dataset), 'cases,', passed, 'matched,', len(result['covered']), 'discovery IDs')
    write(opt.out/'summary.json',result)
    return int(bool(issues))


if __name__=='__main__':
    sys.exit(main())
