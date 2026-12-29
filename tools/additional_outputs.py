#!/usr/bin/env python3
"""Audit every newly discovered Delphy output pair separately from the frozen runs.

Only complete log rows and tree statements enter static analysis. The reader
reports the pending byte count before the private copies are trimmed. Source
files and original reference receipts are never modified.
"""
from collections import Counter, defaultdict
from pathlib import Path
import argparse
import json
import sys
import tempfile
import traceback

import io_audit as audit
import real_check


def failure(exc, stage):
    return dict(stage=stage, error=type(exc).__name__,
                at=[(Path(t.filename).name, t.lineno) for t in traceback.extract_tb(exc.__traceback__)])


def check(args, dest, summary):
    reader = audit.Check(args.exe, args.reader, args.exe)
    original = {(log, tree) for log, tree, _ in audit.reference_pairs(audit.SOURCE)}
    extra = [pair for pair in audit.pairs(audit.SOURCE) if pair not in original]
    summary.update(reference_pairs=len(original), additional_pairs=len(extra))
    totals = Counter()
    groups = defaultdict(list)
    cohort = real_check.Check(args, dest)
    for i, (log, tree) in enumerate(extra, 1):
        key = f'S{i:03}'
        record = summary['sources'][key] = dict(verified=False)
        reader.stage = 'snapshot'
        try:
            root = dest / key
            root.mkdir()
            p, t = root/'chain.log', root/'chain.trees'
            row = record['snapshot'] = {k: audit.snapshot(source, target)
                                          for k, source, target in [('log', log, p), ('tree', tree, t)]}
            reader.stage = 'complete records'
            sizes = reader.inspect(p, t)
            for kind, target in [('log', p), ('tree', t)]:
                end, pending = (sizes[kind][x] for x in ['end', 'trailing'])
                audit.require(end + pending == row[kind]['bytes'] and sizes[kind]['rows'] > 0,
                              'missing committed data')
                row[kind].update(committed=end, pending=pending)
                if pending:
                    # Keep harmless whitespace in the identical snapshot.
                    with target.open('r+b') as stream:
                        stream.seek(end)
                        suffix=stream.read()
                        row[kind]['whitespace_tail']=not suffix.strip()
                        if suffix.strip():
                            stream.truncate(end)
                            row[kind]['excluded_sha256']=audit.sha(suffix)
                            totals['partial_bytes'] += pending
                totals['pending_bytes'] += pending
            with tempfile.TemporaryDirectory(dir=dest) as folder:
                reader.check((p,t), Path(folder), record)
            reader.stage = 'cohort'
            tag = 'MT' if 'mtdna' in str(log).lower() else 'Y' if 'chry' in str(log).lower() else None
            audit.require(tag, 'unknown output group')
            with p.open('rb') as stream:
                header = next(s for s in stream if s.strip() and not s.startswith((b'#',b'[')))
            translation = next(audit.statements(t.read_bytes()))
            # Never mix separate collections just because they have the same
            # number of columns. Neither locations nor labels leave this process.
            groups[tag, log.parents[1], header, translation].append((key,t))
            totals.update(logs=record['log']['rows'], trees=record['tree']['rows'],
                          matched=record['pairing']['matched'], nodes=record['tree']['verified_nodes'])
            print(key, 'full read and re-export verified',flush=True)
        except Exception as e:
            record.update(verified=False, failure=failure(e,reader.stage))
            summary['failures'].append(key)
            print(key, record['failure'],flush=True)
    for n, (identity, pairs) in enumerate(groups.items(), 1):
        name = f'{identity[0]}S{n:02}_'
        try:
            cohort.group(name,[path for _,path in pairs])
            group = cohort.report[-1]
            group.update(sources=[key for key,_ in pairs])
            for (key,_), sample in zip(pairs,group['chains'],strict=True):
                item = summary['sources'][key]
                assert sample['log_sha']==item['log']['sha256'] and sample['tree_sha']==item['tree']['sha256']
                assert sample['paired']==item['pairing']['matched']
                assert 0 <= sample['max_scaled_error'] <= 1e-10
        except Exception as e:
            problem = failure(e,cohort.stage)
            cohort.report[-1].update(verified=False, failure=problem)
            summary['failures'].append(name)
            print(name,problem,flush=True)
    summary.update(totals=dict(totals), groups=cohort.report)


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    ap.add_argument('--reader',type=Path,default=Path('target/release/examples/audit_inputs'))
    ap.add_argument('--out',type=Path,required=True)
    args=ap.parse_args()
    audit.require(__debug__ and audit.PROJECT in args.out.resolve().parents,'invalid environment')
    summary=dict(sources={}, failures=[], started=audit.now(),
                 tools={p.name: audit.digest_file(p) for p in [args.exe,args.reader,Path(__file__),
                        Path(audit.__file__),Path(real_check.__file__),audit.REFERENCE]})
    with args.out.open('x') as out:
        try:
            with tempfile.TemporaryDirectory(dir='scratch') as folder:
                check(args,Path(folder),summary)
        except Exception as e:
            summary['failures'].append(failure(e,'setup'))
        summary.update(verified=not summary['failures'],finished=audit.now())
        json.dump(summary,out,indent=2)
    print('verified',summary['verified'],summary.get('totals'),summary['failures'],flush=True)
    return int(not summary['verified'])


if __name__=='__main__':
    sys.exit(main())
