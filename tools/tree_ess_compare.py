#!/usr/bin/env python3
"""Validate per-chain Fréchet ESS, lag accounting and full Cartesian RF counts.

The upstream executable is compiled by tools/tree_reference.py. Each upstream
invocation receives exactly one chain. The independent four-leaf enumeration
below does not use a program-produced RF matrix as its oracle.
"""
from collections import Counter
from pathlib import Path
import argparse
import csv
import json
import math

from tree_cases import nexus
from tree_validation import check, relative, run, save, sha

REPRESENTATIVES = {
    "a": "((1:1,2:1):4,(3:2,4:2):3)",
    "b": "((1:1,3:1):4,(2:1,4:1):4)",
    "c": "((1:1,4:1):4,(2:1,3:1):4)",
}
CLADES = {
    "a": {("A","B"),("C","D")},
    "b": {("A","C"),("B","D")},
    "c": {("A","D"),("B","C")},
}


def distance(a,b):
    return len(CLADES[a]^CLADES[b])


def close(x,y):
    return math.isfinite(x) and math.isfinite(y) and abs(x-y)<=1e-12*max(1,abs(y))


def histogram(values):
    return {str(k):v for k,v in Counter(values).items()}


def verify_chain(a, ref, got):
    n=len(a)
    check(ref["num_samples"]==got["samples"]==n,"sample count")
    d=[[distance(u,v) for v in a] for u in a]
    check(ref["d_ij"]==d,"Delphy reference RF")
    check(got["within_rf"]==histogram(d[i][j] for i in range(n) for j in range(i+1,n)),"within RF histogram")
    check(got["pairs"]==n*(n-1)//2, "within pair count")
    lag=[sum(d[i][i+k]**2 for i in range(n-k)) for k in range(n)]
    check(got["lag_squares"]==lag,"lag square sums")
    check(got["lag_pairs"]==list(range(n,0,-1)),"lag sample counts")
    variance=sum(lag)/(n*(n-1)) if n>=2 else None
    check(got["variance"]==variance,"RF variance")
    if not variance:
        check(got["reason"] and got["ess"] is None and got["act"] is None,"missing degeneracy diagnostic")
        check(ref["effective_sample_size"]==n and ref["auto_correlation_time"]==1,
              "unexpected reference degeneracy convention")
        return {"samples":n,"reason":got["reason"],"delphy_ess":n}
    rho=[1-0.5*(x/(n-k))/variance for k,x in enumerate(lag)]
    check(len(got["rho"])==len(ref["rho_s"])==n,"lag count")
    for i,(x,y,z) in enumerate(zip(got["rho"],ref["rho_s"],rho)):
        check(close(x,z) and close(y,z), f"lag {i} correlation")
    cutoff=next((i for i in range(1,n) if rho[i]+rho[i-1]<=0),n)
    check(got["cutoff"]==cutoff,"adjacent-pair cutoff")
    act=1.0
    for r in rho[1:cutoff]:
        act+=2*r
    check(close(got["act"],act) and close(ref["auto_correlation_time"],act),"ACT")
    if act>0:
        check(close(got["ess"],n/act) and close(ref["effective_sample_size"],n/act),"Frechet ESS")
    else:
        check(got["reason"] and got["ess"] is None,"missing nonpositive ACT warning")
    return {"samples":n,"variance":variance,"cutoff":cutoff,"act":act,"ess":got["ess"],
            "delphy_ess":ref["effective_sample_size"]}


def verify_multichain(chains, report, matrix):
    combined="".join(chains)
    n=len(combined)
    check(report["pairs"]==n*(n-1)//2, "total pairs")
    with matrix.open() as src:
        rows=list(csv.reader(src,delimiter="\t"))
    check(len(rows)==n+1 and len(rows[0])==n+1,"matrix dimensions")
    for i,row in enumerate(rows[1:]):
        check(row[0]==rows[0][i+1],"matrix source label mismatch")
        check([int(x) for x in row[1:]]==[distance(combined[i],v) for v in combined],"matrix cell")
    seen=set()
    for between in report["between"]:
        i,j=between["chain_a"]-1,between["chain_b"]-1
        check(i<j and (i,j) not in seen,"duplicated chain pair")
        seen.add((i,j))
        a,b=chains[i],chains[j]
        check(between["pairs"]==len(a)*len(b),"Cartesian pair count")
        check(between["rf"]==histogram(distance(u,v) for u in a for v in b),"Cartesian RF histogram")
    check(len(seen)==len(chains)*(len(chains)-1)//2,"missing chain pair")
    expected=set().union(*(CLADES[c] for c in combined))
    check({tuple(c["clade"]) for c in report["clades"]}==expected,"clade union")
    for c in report["clades"]:
        key=tuple(c["clade"])
        counts=[sum(key in CLADES[t] for t in chain) for chain in chains]
        p=[k/len(chain) for k,chain in zip(counts,chains)]
        check(c["count"]==counts and c["frequency"]==p,"clade frequency or zero fill")
        check(c["max_difference"]==max(p)-min(p),"between-chain frequency difference")
    for chain,t in zip(chains,report["chains"]):
        check(len(t["distance_trace"])==len(chain),"reference trace length")
        for ch,row in zip(chain,t["distance_trace"]):
            d=distance(combined[0],ch)
            check(row["symmetric_rf"]==d and row["x_one_sided_rf"]*2==d,"reference trace value")


def main(args):
    base=Path(relative(args.out))
    base.mkdir(parents=True)
    results=[]
    save(base/"manifest.json",{"revision":"d070e71c2ebc85cc6260f6b28b3597bac9c03086",
         "sophy_sha256":sha(args.sophy),"delphy_sha256":sha(args.delphy),"driver_sha256":sha(__file__)})
    designs={
        "fixture":["aabab"], "split":["aab","ab"], "single":["a"], "constant":["a"*25],
        "disjoint":["a"*17,"b"*29,"c"*7], "ordered":["a"*40+"b"*40,"ab"*40],
        "long":["aabbbccabca"*31,"cbaab"*27],
    }
    for name,chains in designs.items():
        folder=base/name
        folder.mkdir()
        files=[]
        references=[]
        for i,chain in enumerate(chains):
            path=folder/f"source-{i+1}.trees"
            path.write_text(nexus(REPRESENTATIVES[c] for c in chain))
            files.append(str(path))
            references.append(run([args.delphy,"--burnin-trees","0",path],folder/f"delphy-{i+1}"))
        if name=="fixture":
            files=["tests/fixtures/inputs/all.trees"]
        elif name=="split":
            files=[f"tests/fixtures/inputs/part{i}.trees" for i in [1,2]]
        path=folder/"result.json"
        matrix=folder/"rf.tsv"
        occurrences=folder/"sources.tsv"
        argv=["treetrace","--burnin-samples","0","--threads","3","--block-size","7","--matrix",str(matrix),
              "--clade-sources",str(occurrences),*files,"-o",str(path)]
        proc=run([args.sophy,*argv],folder/"candidate")
        record={"id":"TREE-ESS-"+name.upper(),"sophy_argv":argv,"argv":argv,"inputs":files,
                "input_sha256":{p:sha(p) for p in files},"reference":references,"sophy":proc,
                "output":str(path),"auxiliary":[str(matrix),str(occurrences)],
                "discovery_ids":["TREETRACE-01","TREETRACE-02","TREETRACE-03","TREETRACE-04"]}
        try:
            check(proc["returncode"]==0 and all(source["returncode"]==0 for source in references),
                  "execution failed")
            report=json.loads(path.read_text())
            check(len(report["chains"])==len(chains),"chain count")
            scores=[]
            for tokens,up,got in zip(chains,references,report["chains"]):
                raw=json.loads(Path(up["stdout"]).read_text())
                scores.append(verify_chain(tokens,raw["chain_results"][0],got))
            verify_multichain(chains,report,matrix)
            with occurrences.open() as f:
                rows=list(csv.DictReader(f,delimiter="\t"))
            check(len(rows)==2*sum(map(len,chains)), "source listing size")
            identifiers={v["id"]:tuple(v["clade"]) for v in report["clades"]}
            observed={(int(r["chain"]),int(r["index"]),int(r["state"]),identifiers[int(r["clade_id"])]) for r in rows}
            expected={(i+1,j,1000*(j+(3 if name=="split" and i==1 else 0)),c)
                      for i,chain in enumerate(chains) for j,token in enumerate(chain) for c in CLADES[token]}
            check(observed==expected,"source provenance")
            record["comparison"]={"status":"PASS","chains":scores,"pairs":report["pairs"]}
        except (ValueError,KeyError,TypeError,OSError,IndexError) as e:
            record["comparison"]={"status":"FAIL","error":str(e)}
        print(record["id"],record["comparison"]["status"],record["comparison"].get("error",""),flush=True)
        results.append(record)
        save(base/"cases.json",results)
    return int(any(r["comparison"]["status"]=="FAIL" for r in results))


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--out",type=Path,required=True)
    p.add_argument("--sophy",type=Path,default=Path("target/release/sophy"))
    p.add_argument("--delphy",type=Path,default=Path("references/delphy-tree-ess/target/release/calc-tree-ess"))
    raise SystemExit(main(p.parse_args()))
