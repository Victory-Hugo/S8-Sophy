#!/usr/bin/env python3
"""Private, read-only Delphy output validation. Emit aggregate measurements only."""
from pathlib import Path
from collections import Counter,defaultdict
import argparse,sys,subprocess,re,json,statistics,hashlib,math,tempfile,time,traceback
import tree_compare
import io_audit

def digest(raw):return hashlib.sha256(raw).hexdigest()
def table(p):
    lines=[x.split() for x in p.read_text().splitlines() if x.strip() and not x.startswith(('#','['))]
    assert all(len(l)==len(lines[0]) for l in lines)
    return lines[0],lines[1:]

def distance(a,b):
    assert math.isfinite(a) and math.isfinite(b)
    return abs(a-b)/max(1,abs(b))

def one_stat(xs):
    n=len(xs)
    s=sorted(xs)
    k=(95*n+99)//100
    low=min(range(n-k+1),key=lambda j:s[j+k-1]-s[j])
    mean=statistics.fmean(xs)
    return [mean,statistics.median(xs),math.fsum((x-mean)**2 for x in xs)/max(1,n-1),s[0],s[-1],s[low],s[low+k-1]]

def verify_stats(p,actual):
    header,rows=table(p)
    states=[int(x[0]) for x in rows]
    assert all(a<b for a,b in zip(states,states[1:]))
    result={r['column']:r for r in actual}
    assert set(header[1:])==set(result) and len(result)==len(header)-1
    worst=0
    for j,key in enumerate(header[1:],1):
        s=result[key]
        assert s['count']==len(rows) and s['first_state']==states[0] and s['last_state']==states[-1]
        xs=[float(x[j]) for x in rows]
        expected=one_stat(xs)
        values=[s[k] for k in ('mean','median','variance','min','max')]+s['hpd95']
        worst=max(worst,*map(distance,values,expected))
    assert worst<=1e-10
    return states,rows,dict(log_count=len(rows),parameters=len(result),max_scaled_error=worst,distinct_intervals=len(set(b-a for a,b in zip(states,states[1:]))))

def posterior(p):
    """Local dialect has one complete tree per statement. Keep hashes of long attrs by clade."""
    s=p.read_text()
    header=re.search(r'(?is)\btranslate\s+[^;]+;',s).group()
    for m in re.finditer(r'(?im)^\s*tree\s+STATE_(\d+)\s*=([^;]+);',s):
        short=re.sub(r'\[&mutations=\{[^\]]*\}\]',lambda t:'[&digest="'+digest(t.group().encode())+'"]',m[2])
        nodes=tree_compare.read(header+'\ntree T ='+short+';')
        yield int(m[1]),nodes
def fingerprint(nodes):
    return digest(repr(sorted((k,n['length'],n['edge'],n['node']) for k,n in nodes.items())).encode())

class Check:
    def __init__(self,args,root):
        self.root=root
        self.args=args
        self.report=[]
        self.head=subprocess.check_output(['git','rev-parse','HEAD'],text=True).strip()
        self.exe_hash=digest(args.exe.read_bytes())
    def call(self,act,*paths):
        self.stage=act
        result=subprocess.run([self.args.exe,act,'--burnin-samples','0','--input-format','delphy','--threads','4',*paths],capture_output=True)
        if result.returncode:
            self.last_error=dict(exit=result.returncode,stderr_sha=digest(result.stderr))
            raise RuntimeError('execution failed')
        return json.loads(result.stdout) if result.stdout else None
    def group(self,group,sources):
        self.stage='snapshot'
        out=dict(group=group,chains=[],commit=self.head,binary=self.exe_hash)
        self.report.append(out)
        assert len(sources)>0
        logpaths=[];treepaths=[];allrows=[];prints=[];freq=Counter();topos=[]
        header=None
        for i,t in enumerate(sources):
            self.stage='copy'
            name=f'{group}{i+1:02}'
            p=t.with_name('chain.log')
            lp=self.root/(name+'.log')
            tp=self.root/(name+'.trees')
            # Anchor the statistics, monitor and independent checks to the same bytes,
            # including when either source continues growing after the snapshot.
            log_info=io_audit.snapshot(p,lp)
            tree_info=io_audit.snapshot(t,tp)
            if getattr(self.args,'reference',False):
                ref=next(r for r in io_audit.reference_rows() if r['id']==name)
                io_audit.check_reference(ref,log_info,tree_info)
            raw=lp.read_bytes();binary=tp.read_bytes()
            assert raw.endswith(b'\n')
            assert binary.rstrip().endswith(b';')
            open_tree=not binary.rstrip().lower().endswith(b'end;')
            if open_tree:
                with tp.open('ab') as closed:
                    closed.write(b'\nEnd;\n')
            logpaths.append(lp);treepaths.append(tp)
            row=dict(id=name,log_sha=digest(raw),tree_sha=digest(binary),tree_bytes=len(binary),log_bytes=len(raw),closed_snapshot=open_tree)
            out['chains'].append(row)
            snapshots=self.call('monitor',lp,'--trees',tp,'--column','numMuts')
            states,rows,stats=verify_stats(lp,self.call('analyse',lp))
            row.update(stats)
            h,_=table(lp)
            if header is None:header=h
            assert set(header)==set(h)
            order=[h.index(c) for c in header]
            allrows.extend([[r[k] for k in order[1:]] for r in rows])
            self.stage='posterior'
            numbers=[]
            for state,nodes in posterior(tp):
                numbers.append(state);prints.append(fingerprint(nodes))
                splits=frozenset(k for k in nodes if len(k)>1)
                freq.update(splits);topos.append(splits)
            assert len(numbers)==len(set(numbers))
            monitored=snapshots['chains'][0]
            paired=len(set(states)&set(numbers))
            assert monitored['tree_count']==len(numbers) and monitored['pairing']['matched']==paired
            row.update(tree_count=len(numbers),paired=paired,unmatched_tree=len(numbers)-paired,unmatched_log=len(states)-paired,tips=max(map(len,splits)))
            print(name,'validated',len(states),len(numbers),paired,flush=True)
        log=self.root/(group+'-merged.log')
        tree=self.root/(group+'-merged.trees')
        rep=self.root/(group+'-summary.trees')
        self.call('combine',*logpaths,'--renumber','--split-restarts','-o',log)
        hdr,merged=table(log)
        self.stage='merged logs'
        assert hdr==header and len(merged)==len(allrows)
        assert all(int(row[0])==i and row[1:]==allrows[i] for i,row in enumerate(merged))
        self.call('combine',*treepaths,'--renumber','--split-restarts','--trees','-o',tree)
        self.stage='merged trees'
        assert [(state,fingerprint(nodes)) for state,nodes in posterior(tree)]==list(enumerate(prints))
        out.update(merged_rows=len(merged),merged_trees=len(prints),clades=len(freq))
        rows=self.call('annotate',tree,'--topology','mcc','--heights','mean','--nexus-header','--tree-output',rep)
        self.stage='support'
        found={tuple(sorted(row['clade'])):row for row in rows}
        assert set(found)==set(freq)
        for k,n in freq.items():
            row=found[k]
            assert row['count']==n and row['total']==len(prints) and abs(row['support']-n/len(prints))<=1e-12
        target=frozenset(k for k,r in found.items() if r['on_target'])
        score=lambda t:math.fsum(math.log(freq[k]/len(prints)) for k in t)
        assert target in topos and abs(score(target)-max(map(score,topos)))<1e-10
        self.stage='representative'
        actual=tree_compare.read(rep.read_text())
        assert target=={k for k in actual if len(k)>1}
        assert all(distance(actual[k]['length'],found[k]['length'])<=1e-10 for k in target)
        readback=self.call('combine',rep,'--preview','--trees')
        assert readback['total']==1
        out.update(on_target=len(target),readback=True,verified=True)
    def run(self):
        groups=defaultdict(list)
        if self.args.reference:
            for _,t,ref in io_audit.reference_pairs(self.args.root):
                groups['MT' if ref['id'].startswith('MT') else 'Y'].append(t)
        for _,t in (() if self.args.reference else io_audit.pairs(self.args.root)):
            words=str(t).lower()
            if 'chry' in words:groups['Y'].append(t)
            elif 'mtdna' in words:groups['MT'].append(t)
        failed=False
        for key in ('MT','Y'):
            self.last_error={}
            try:self.group(key,groups[key])
            except Exception as e:
                where=[(Path(f.filename).name,f.lineno) for f in traceback.extract_tb(e.__traceback__)]
                failed=True
                failure=dict(stage=self.stage,kind=type(e).__name__,at=where,**self.last_error)
                self.report[-1]['failure']=failure
                print(key,failure,flush=True)
            self.args.out.write_text(json.dumps(self.report,indent=2))
        return int(failed)
if __name__=='__main__':
    parser=argparse.ArgumentParser()
    parser.add_argument('--reference',action='store_true')
    parser.add_argument('--root',type=Path,default=io_audit.SOURCE)
    parser.add_argument('--exe',type=Path,default=Path('target/release/sophy'))
    parser.add_argument('--out',type=Path,default=Path('reports')/f'real-{int(time.time())}.json')
    opt=parser.parse_args()
    assert not opt.out.exists()
    with tempfile.TemporaryDirectory(dir='scratch') as root:
        sys.exit(Check(opt,Path(root)).run())
