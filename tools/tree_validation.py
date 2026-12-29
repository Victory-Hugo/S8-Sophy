#!/usr/bin/env python3
"""Run the release jars and Sophy on reproducible synthetic tree inputs.

Run from the workspace root. Use a fresh output directory for each run.
The differential checks compare tree nodes and branches, not rendered text.
All paths in cases.json are relative to that root.
"""
import argparse
from collections import Counter, defaultdict
import csv
import hashlib
import json
import math
import os
from pathlib import Path
import re
import signal
import subprocess as sp
import sys

from tree_cases import case_list, fixtures
from tree_compare import compare, read


def sha(path):
    with Path(path).open("rb") as stream:
        digest=hashlib.sha256()
        for chunk in iter(lambda:stream.read(2**20),b""):
            digest.update(chunk)
        return digest.hexdigest()


def save(path, value):
    temp = path.with_name(path.name+".part")
    temp.write_text(json.dumps(value, ensure_ascii=False, indent=2)+"\n")
    temp.replace(path)


def relative(path):
    return os.path.relpath(path, Path.cwd())


def sanitize(message):
    return (message.replace(str(Path.cwd()),".").replace(str(Path.home()),"<home>"))


def run(argv, path, timeout=60):
    argv = [str(x) for x in argv]
    p = sp.Popen(argv, stdout=sp.PIPE, stderr=sp.PIPE, start_new_session=True,
                 env=dict(os.environ, LC_ALL="C.UTF-8", LANG="C.UTF-8"))
    try:
        out, err = p.communicate(timeout=timeout)
        timed_out = False
    except sp.TimeoutExpired:
        os.killpg(p.pid, signal.SIGKILL)
        out, err = p.communicate()
        timed_out = True
    files = {}
    for suffix, raw in [("stdout", out), ("stderr", err)]:
        name = path.with_suffix("."+suffix)
        name.write_text(sanitize(raw.decode("utf-8", errors="replace")))
        files[suffix] = relative(name)
    return dict(argv=[sanitize(x) for x in argv], returncode=p.returncode, timeout=timed_out, **files)


def diagnostics(proc):
    return "\n".join(Path(proc[k]).read_text() for k in ("stdout","stderr"))


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def numbers_close(reference, value, limit=1e-10):
    return math.isfinite(value) and abs(reference-value) <= limit*max(1, abs(reference))


def compare_metrics(a, b):
    def table(path):
        with path.open() as f:
            return list(csv.reader(f, delimiter="\t"))
    x, y = table(a), table(b)
    check(x[0] == y[0] and len(x[0]) == 9, "distance columns differ")
    check(len(x) == len(y) and len(x)>1,"distance record count mismatch")
    maximum = 0.0
    for j,(p,q) in enumerate(zip(x[1:],y[1:])):
        check(p[0]==q[0] and len(p)==len(q)==9, f"tree index or distance count differs at {j}")
        for i,(u,v) in enumerate(zip(p[1:],q[1:])):
            check(numbers_close(float(u),float(v),1e-12), f"distance differs at row {j}, column {i+1}")
            maximum=max(maximum,abs(float(u)-float(v)))
    return {"trees": len(x)-1,"distances": 8*(len(x)-1), "max_abs":maximum}


def compare_tree(case, ref_path, candidate, meta, upstream_log, folder):
    sa=case.id.startswith("FX-") and "--no-sa" not in case.options
    check(meta["settings"]["sampled_ancestors"]==sa,"wrong ancestor processing mode")
    result = compare(ref_path,candidate,limit=1e-12 if case.input.name=="all.trees" else 1e-10,
                     sampled_ancestors=sa)
    if case.id in ("FX-SA","FX-NOSA","FX-SA-MIX","FX-NOSA-MIX"):
        mixed=case.id.endswith("-MIX")
        expected=2/3 if mixed and sa else 1.0
        check(meta["samples"]==(3 if mixed else 2),"sampled ancestor sample count differs")
        check(numbers_close(math.log(expected),meta["score"],1e-12),"ancestor-aware clade score differs")
        for path in (ref_path,candidate):
            nodes=read(path.read_text(),sampled_ancestors=sa)
            identities={k:v["sampled_ancestor"] for k,v in nodes.items() if "sampled_ancestor" in v}
            check(identities==({("A","B"):"A"} if sa else {}),"wrong direct ancestor or parent clade")
            branch=nodes[("A","B")]["node"]
            check(numbers_close(expected,branch["posterior"],1e-12),"ancestor-aware support differs")
            check(numbers_close(5/3 if mixed and not sa else 2.0,branch["height"],1e-12),
                  "ancestor-aware conditional height differs")
        result["ancestor_support"]=expected
    if "-OPT" in case.id or case.id.endswith("-NOVEL"):
        method=meta["settings"]["topology"]
        if case.id.endswith("-NOVEL"):
            expected={"AB","ABC","DE","DEF","ABCDEF"}
            score=2*math.log(0.5)
            check(meta["samples"]==4 and meta["source"] is None,"unexpected sampled topology")
        else:
            check(meta["samples"]==50,"optimization burn-in")
            majority=method in ("mscc","mrhipstr")
            expected={"AB","ABC","ABCD"} if majority else {"AC","ACD","ABCD"}
            score=(1.90 if method=="mscc" else math.log(0.56*0.34) if majority else 2*math.log(0.44))
            if method in ("mscc","mcc"):
                index=(33 if majority else 0) if case.id.endswith("-REVERSE") else (0 if majority else 28)
                check(meta["source"]["index"]==index and meta["source"]["state"]==1000*index,
                      "winning tree not the first maximizing sample")
            else:
                check(meta["source"] is None,"derived tree unexpectedly points to a posterior source")
        check(numbers_close(score,meta["score"],1e-12),"selected tree score differs from manual product or sum")
        for path in [ref_path,candidate]:
            internal={"".join(k) for k in read(path.read_text()) if len(k)>1}
            check(internal==expected,"wrong optimum in independent clade enumeration")
        result["manual_optimum"]={"score":score,"internal":len(expected),
                                  "observed":not case.id.endswith("-NOVEL")}
    if case.id in ("X-TIE","X-REVERSE","FX-TIE","FX-REVERSE","FX-MSCC-TIE","FX-MSCC-REVERSE"):
        check(meta["source"]["index"]==0 and meta["source"]["state"]==0,"first equal optimum not selected")
        expected={"AC","BD","ABCD"} if case.id.endswith("REVERSE") else {"AB","CD","ABCD"}
        for path in [ref_path,candidate]:
            check({"".join(k) for k in read(path.read_text()) if len(k)>1}==expected,"input-order tie break")
        result["first_tied_winner"]=True
    if case.id.startswith("X-BURN-BOTH"):
        chain=meta["chains"][0]
        check(chain["first_index"]==3 and chain["retained"]==2 and chain["first"]["state"]==3000,
              "intersection of tree and state thresholds differs")
        result["retained_from_index"]=3
    if case.id in ("X-DEFAULT","X-LIMIT-COUNT-ZERO"):
        check(meta["settings"]["min_count"]==0,"effective X count threshold differs from code")
    if case.id=="X-2D-MULTI":
        for path in [ref_path,candidate]:
            fields=read(path.read_text())[("A","B")]["node"]
            for percent in (50,80):
                check(fields[f"loc_{percent}%HPD_modality"]>=2,"missing joint contour at explicit level")
    if case.id in ("FX-GUI-NEGATIVE","FX-GUI-MALFORMED"):
        check(meta["samples"]==(20 if case.id.endswith("NEGATIVE") else 18),"GUI adjusted burn-in")
    if case.id == "X-METRICS":
        result["distance_table"]=compare_metrics(folder/"upstream.tsv",folder/"sophy.tsv")
    if case.id == "X-REFERENCE":
        m = re.search(r"Clades in common with reference tree:\s*(\d+)",upstream_log)
        check(m and int(m[1]) == meta["reference"]["common"], "reference tree intersection differs")
        result["reference_clades"]=meta["reference"]
    if case.id == "X-CREDIBILITY":
        with (folder/"clades.tsv").open() as f:
            table=list(csv.DictReader(f,delimiter="\t"))
        obs={tuple(json.loads(r["clade"])):(int(r["count"]),int(r["total"])) for r in table}
        expected={("A","B"):(3,5),("C","D"):(3,5),("A","C"):(2,5),
                  ("B","D"):(2,5),("A","B","C","D"):(5,5)}
        check(obs==expected,"clade support counts differ from the enumeration")
        check(meta["weakest_internal_support"]==0.6,"weakest internal support differs")
        credibility = meta["target_credibility"]
        check(credibility["internal_nodes"]==3 and credibility["equal_one"]==1, "target/root count")
        check(credibility["median"]==0.6 and numbers_close(2.2/3,credibility["mean"],1e-12),
              "target credibility mean or median")
        counts = dict(re.findall(r"Number of clades with credibility (?:> )?([0-9.]+): (\d+)",upstream_log))
        check({k:int(v) for k,v in counts.items()}==credibility["strictly_above"],
              "strict credibility counts or X 1.0 convention")
        result["credibility_checks"]=len(obs)
        result["credibility_table"]=credibility
    if case.id.startswith("X-N"):
        try:
            n=int(case.id[3:])
        except ValueError:
            n=0
        if n:
            for path in [ref_path,candidate]:
                fields=read(path.read_text())[("A","B")]["node"]
                check(("height_95.0%_HPD" in fields)==(n>=10), "HPD threshold differs")
                check(("height_KDE" in fields)==(n>=100), "KDE threshold differs")
                if n>=100:
                    check(len(fields["height_KDE"])==101,"KDE point count differs")
            result["threshold_samples"]=n
    if case.id in ("X-2D","FX-2D"):
        for path in [ref_path,candidate]:
            fields=read(path.read_text())[("A","B")]["node"]
            check(fields["loc_80%HPD_modality"]>=2,"expected multiple bivariate contours")
    return result


def split_tie(case, record, folder, meta):
    # Both optimal trees have two splits with support 1/2. Check every
    # single field of each unmodified release run against the matching
    # manual oracle. Retain a separate result for the unseeded process.
    def oracle(path):
        items=read(path.read_text())
        ab=("A","B") in items
        pair_heights=({"AB":1.0,"CD":2.0} if ab else {"AC":1.0,"BD":1.0})
        expected={("A","B","C","D"):{"length":0.0,"node":{"posterior":1.0},"edge":{}}}
        for group,height in pair_heights.items():
            expected[tuple(group)]={"length":5-height,"node":{"posterior":0.5},"edge":{}}
            for leaf in group:
                expected[(leaf,)]={"length":height,"node":{},"edge":{}}
        check(items==expected,"split-tie branch, annotation or height differs from exact enumeration")
        return "AB-CD" if ab else "AC-BD"

    expected="AC-BD" if case.id.endswith("-REVERSE") else "AB-CD"
    candidate=folder/"sophy.tree"
    check(oracle(candidate)==expected, "Sophy did not retain the first tied split")
    check(meta["samples"]==2 and meta["source"] is None and numbers_close(math.log(0.25),meta["score"],1e-12),
          "unexpected optimum or source in split-tie test")
    selected=None
    variants={}
    verified={}
    runs=[("unseeded",record["reference"],folder/"upstream.tree")]
    for seed,proc in record["seeded_releases"].items():
        runs.append((seed,proc,folder/("seed-"+seed+".tree")))
    for seed,proc,path in runs:
        check(not proc["timeout"] and proc["returncode"]==0 and path.exists(),"seeded release invocation failed")
        label=oracle(path)
        verified[seed]={"tree":str(path),"sha256":sha(path),"topology":label}
        variants.setdefault(label,path)
        if selected is None and label==expected:
            selected=path
    check(len(variants)==2,"expected the release to exhibit both random split-tie outcomes")
    result=compare(selected,candidate,limit=1e-12)
    result["observed_release_outcomes"]=verified
    result["release_entry"]="REPRODUCED_RANDOM_SPLIT_TIE"
    result["numeric_oracle"]=str(selected)
    result["manual_optimum"]={"score":math.log(0.25),"tied":2,"selected":expected}
    return result


def majority_half(case, record, folder, meta, logs):
    check("FIXED_FINGERPRINT_SEED\t1" in logs and "Finding majority-rule consensus tree" in logs and
          "BiClade.getChildClades()" in logs and "is null" in logs and "RESULT\tcomplete=false" in logs,
          "did not reproduce the X majority-at-half GUI exception")
    check(not (folder/"upstream.tree").exists(), "unexpected output from failed X consensus")
    # Derive the expected tree from both raw samples. Each proper internal
    # clade occurs exactly once. Each leaf's path length is the sum of all
    # edge lengths of clades containing it, including the singleton edge.
    raw=case.input.read_text()
    head=raw[:raw.index("tree STATE_")]
    trees=[read(head+line+"\nEnd;") for line in raw.splitlines() if line.startswith("tree STATE_")]
    check(len(trees)==meta["samples"]==2,"expected the two-tree majority example")
    tips=sorted(k[0] for k in trees[0] if len(k)==1)
    counts=Counter(k for t in trees for k in t if 1<len(k)<len(tips))
    check(len(tips)==4 and len(counts)==4 and all(2*n==len(trees) for n in counts.values()),
          "input no longer has four incompatible half-frequency clades")
    leaves=[]
    for tip in tips:
        paths=[sum(v["length"] for k,v in t.items() if tip in k) for t in trees]
        check(paths==[5.0,5.0], "unexpected source leaf distance")
        leaves.append(f"{tip}:{sum(paths)/len(paths)}")
    oracle=folder/"enumerated.tree"
    oracle.write_text("("+",".join(leaves)+")[&posterior=1.0];\n")
    result=compare(oracle,folder/"sophy.tree",limit=1e-12)
    result["release_entry"]="REPRODUCED_UPSTREAM_EXCEPTION"
    result["numeric_oracle"]="independent enumeration of strict-majority clades and both root-to-tip lengths"
    result["enumerated_reference"]=str(oracle)
    result["half_frequency_clades"]=len(counts)
    result["summary_sha256"]=sha(folder/"summary.json")
    result["posterior_samples"]=meta["samples"]
    record["retained"]=meta["chains"]
    record["effective"]=meta["settings"]
    return result


def evaluate(case, record, folder):
    source = record["reference"]
    logs=diagnostics(source)
    check(not source["timeout"],"release invocation timed out")
    if case.gui:
        check("WINDOW\t" in logs and "CLICK\t" in logs,"GUI did not reach the action button")
        if "drop=true" in case.upstream:
            hits=re.findall(r"^DROP_HIT\t(\d+,\d+)\t(true|false)$", logs, re.MULTILINE)
            check(len(hits)>=2 and hits[-2]==hits[-1] and hits[-1][1]=="true",
                  "GUI drag destination did not settle under the pointer")
            check("DRAG_READY\tCOPY" in logs and "TRANSFER\ttrue" in logs
                  and f"DROP\t{Path(case.input).name}" in logs,
                  "native file drop did not acknowledge, transfer and load the requested tree")
    if case.kind=="quit":
        check(source["returncode"]==0 and "CLICK\tQuit" in logs and not (folder/"upstream.tree").exists(),
              "GUI quit did not finish without output")
        return {"status":"PASS","check":"quit"}
    if case.kind=="empty":
        which={"X-GUI-EMPTY-TARGET":"target","X-GUI-EMPTY-OUTPUT":"output"}.get(case.id,"input")
        check(f"No {which} file specified" in logs and not (folder/"upstream.tree").exists(),
              f"missing {which} was not rejected")
        return {"status":"PASS","check":"empty-"+which}
    rust=record["sophy"]
    check(not rust["timeout"],"Sophy invocation timed out")
    output=folder/"sophy.tree"
    ref_path=folder/"upstream.tree"
    if case.kind=="help":
        check("topology" in diagnostics(rust),"Sophy option help is missing")
        check(("-type" if case.id.startswith("X-") else "-topology") in logs,"release usage missing")
        return {"status":"PASS","check":"usage"}
    if case.kind=="reject":
        check(rust["returncode"]!=0 and not output.exists(),"invalid case not rejected by Sophy")
        check(not ref_path.exists() and re.search(
            r"(?i)(error|exception|cannot|should|invalid|unknown|unrecognized|unsupported|only|usage|incompatib)", logs),
            "release did not produce the expected validation error")
        return {"status":"PASS","check":"both-rejected"}
    if case.kind=="stdout":
        text=Path(source["stdout"]).read_text()
        match=re.search(r"(?is)#nexus.*?begin\s+trees\s*;.*?\bend\s*;",text)
        check(match,"missing standard output NEXUS tree")
        ref_path.write_text(match[0]+"\n")
    check(rust["returncode"]==0 and output.is_file(),"Sophy did not produce a tree")
    meta=json.loads((folder/"summary.json").read_text())
    if case.id=="X-GUI-HALF":
        return majority_half(case,record,folder,meta,logs)
    indirect = record.get("independent_release")
    if indirect is not None:
        # The original exception and its exact preconditions are part of
        # the regression. A missing or different diagnostic must still fail.
        check(not ref_path.exists(),"unexpected output from defective release entry")
        if case.kind=="inactive":
            check("Usage: treeannotator" in logs and source["returncode"]!=0,
                  "unregistered spelling unexpectedly accepted by release")
        elif case.id=="X-GUI-KDE":
            check("ConcurrentModificationException" in logs and "RESULT\tcomplete=false" in logs,
                  "did not reproduce X GUI parallel CA race")
            # This particular posterior has identical descendant sets in
            # every retained tree. Its CA and conditional height vectors
            # coincide observation by observation, including tie order.
            raw=case.input.read_text()
            head=raw[:raw.index("tree STATE_")]
            trees=[read(head+line+"\nEnd;") for line in raw.splitlines() if line.startswith("tree STATE_")]
            check(len(trees)==201 and meta["samples"]==200 and all(t.keys()==trees[0].keys() for t in trees),
                  "CA-to-mean secondary oracle requires identical clade membership and equal sample counts")
            check("RESULT\tcomplete=true" in diagnostics(indirect),
                  "parallel CA secondary GUI run did not complete")
        elif case.id=="FX-LOW-SHORT":
            check("NoSuchElementException" in logs and "MemoryFriendlyTreeSet.getIndexedTranslationMapOrigin" in logs,
                  "did not reproduce compact Translate defect")
            prior=Path(case.input).read_text()
            normalized=Path(indirect["equivalent_input"]).read_text()
            body=r"(?m)^tree STATE_.*;"
            check(re.findall(body,prior)==re.findall(body,normalized),"canonical tree records differ")
            translation=r"(?is)translate\s+(.+?);"
            compact=lambda s:re.sub(r"\s+","",re.search(translation,s)[1])
            check(compact(prior)==compact(normalized),"canonical translation mapping differs")
        elif case.id=="FX-GUI-TARGET":
            check("PICK\ttargetTreeFile" in logs and "SET\ttreeType\tUser target tree" in logs and
                  "No user target tree specified." in logs and "RESULT\tcomplete=false" in logs,
                  "did not reproduce GUI target service defect")
        else:
            raise ValueError("unregistered secondary reference")
        check(not indirect["timeout"] and indirect["returncode"]==0,"secondary release oracle failed")
        ref_path=folder/"verified-release.tree"
    else:
        if not ref_path.exists() or not ref_path.stat().st_size:
            raise ValueError("no release tree to compare")
        check(source["returncode"]==0, "release execution failed")
        if case.gui:
            check("RESULT\tcomplete=true" in logs, "GUI did not complete")
    record["retained"]=meta["chains"]
    record["effective"]=meta["settings"]
    result=(split_tie(case,record,folder,meta) if case.kind=="split-tie"
            else compare_tree(case,ref_path,output,meta,logs,folder))
    result["summary_sha256"]=sha(folder/"summary.json")
    result["posterior_samples"]=meta["samples"]
    if case.kind=="inactive":
        result["release_entry"]="UNREGISTERED_RELEASE_SPELLING"
    result.setdefault("release_entry","REPRODUCED_UPSTREAM_EXCEPTION" if indirect else "DIRECT")
    if indirect:
        result["numeric_oracle"]=indirect["basis"]
    return result


class Runner:
    def __init__(self, args):
        self.args=args
        self.refs=Path(relative(args.references))
        self.out=Path(relative(args.out))
        self.out.mkdir(parents=True, exist_ok=False)
        self.sophy=Path(relative(args.sophy))
        self.xjar=self.refs/"releases/BEASTv10.6.0/lib/beast.jar"
        self.fxjars=[self.refs/"launcher.jar",self.refs/"releases/app/lib/*",self.refs/"releases/base/lib/*"]
        self.xjdk=sorted(self.refs.glob("jdk-*/bin"))[0]
        self.fxjava=self.refs/"fx/beast/jre/bin/java"
        self.classes=self.out/"classes"
        self.cases=case_list(fixtures(self.out/"inputs"),self.refs)
        self.ids=defaultdict(list)
        with Path("docs/tree-matrix.tsv").open() as f:
            for row in csv.DictReader(f,delimiter="\t"):
                for key in row["case_ids"].split(","):
                    self.ids[key].append(row["id"])
        known={case.id for case in self.cases}
        check(len(known)==len(self.cases) and self.ids.keys()==known, "case matrix and script are out of sync")
        with Path("docs/tree-discovery.tsv").open() as f:
            discovery=list(csv.DictReader(f,delimiter="\t"))
        with Path("docs/tree-matrix.tsv").open() as f:
            matrix=list(csv.DictReader(f,delimiter="\t"))
        check(len(discovery)==len(matrix)==len({r["id"] for r in discovery}) and
              {r["id"]:r["entry"] for r in discovery}=={r["id"]:r["original_entry"] for r in matrix},
              "tree discovery and option matrix differ")
        check(all(row[k] for row in matrix for k in ("tui","prerequisites","boundaries","evidence")),
              "missing TUI, prerequisite, boundary or evidence mapping")
        files=[self.sophy,self.xjar,self.refs/"launcher.jar",self.refs/"beast2-app/version.xml",
               Path("tools/tree_cases.py"),Path("tools/tree_compare.py"),Path("tools/tree_validation.py"),
               Path("tools/tree_gui.java"),Path("tools/tree_tie.java"),Path("docs/tree-discovery.tsv"),Path("docs/tree-matrix.tsv"),Path("tests/fixtures/inputs/all.trees")]
        for path in self.fxjars[1:]:
            files += sorted(path.parent.glob("*.jar"))
        manifest={"sha256": {relative(p):sha(p) for p in files}}
        for label,java in [("x",self.xjdk/"java"),("fx",self.fxjava)]:
            manifest[label+"_java"]=run([java,"-version"],self.out/("java-"+label))
        if args.gui:
            self.classes.mkdir()
            manifest["compile_gui"]=run([self.xjdk/"javac","--release","17","-d",self.classes,
                                         "tools/tree_gui.java"], self.out/"compile")
            check(manifest["compile_gui"]["returncode"]==0,"could not compile GUI driver")
        if any(c.kind=="split-tie" and re.search(args.only,c.id) for c in self.cases):
            self.classes.mkdir(exist_ok=True)
            manifest["compile_ties"]=run([self.xjdk/"javac","-cp",self.xjar,"-d",self.classes,
                                          "tools/tree_tie.java"],self.out/"compile-ties")
            check(manifest["compile_ties"]["returncode"]==0,"could not compile tie driver")
        save(self.out/"manifest.json",manifest)

    def invoke(self,case):
        folder=self.out/case.id
        folder.mkdir()
        fx=case.id.startswith("FX-")
        deps=self.fxjars if fx else [self.xjar]
        java=[self.fxjava, "-Dbeast.user.package.dir="+str(self.refs/"packages")] if fx else [self.xjdk/"java"]
        java += ["-XX:ActiveProcessorCount=4","-Xmx768m","-Duser.language=en","-Duser.country=US"]
        cp=os.pathsep.join(map(str,([self.classes] if case.gui else [])+deps))
        upstream=[v.replace("@metrics",str(folder/"upstream.tsv")) for v in case.upstream]
        if case.gui:
            cmd=["xvfb-run","-a","-s","-screen 0 1400x1000x24 -nolisten tcp",*java,"-cp",cp,
                 "TreeGui","fx" if fx else "x",*upstream,"input="+str(case.input),"output="+str(folder/"upstream.tree")]
        else:
            command="beastfx.app.treeannotator.TreeAnnotator" if fx else "dr.app.tools.treeannotator.TreeAnnotator"
            # The X release submits one task per tree to a cached pool by
            # default. Preserve the default and dedicated concurrency cases,
            # then pin the other numerical references to deterministic order.
            if not fx and case.id not in ("X-DEFAULT","X-HELP","X-THREADS"):
                upstream=["-threads","1",*upstream]
            cmd=[*java,"-cp",cp,command,*upstream]
            if case.kind!="help":
                cmd.append(case.input)
                if case.kind!="stdout":
                    cmd.append(folder/"upstream.tree")
        source=run(cmd,folder/"release")
        record={"id":case.id,"discovery_ids":self.ids[case.id],"kind":case.kind,"gui":case.gui,
                "reference":source, "note":case.note, "inputs":[],"argv":[],"sophy_argv":[],"output":None,
                "auxiliary":[]}
        if case.kind=="split-tie":
            seeded=[*java,"-cp",os.pathsep.join(map(str,[self.classes,self.xjar])),"TreeTie"]
            record["seeded_releases"]={}
            for seed in ("1","2","3","4","5","6"):
                root=folder/("seed-"+seed)
                record["seeded_releases"][seed]=run(
                    [*seeded,seed,*upstream,case.input,root.with_suffix(".tree")],root)
        if case.id=="X-GUI-KDE" and not (folder/"upstream.tree").exists() and "ConcurrentModificationException" in diagnostics(source):
            alternate=["height=mean" if v=="height=ca" else "output="+str(folder/"verified-release.tree")
                       if str(v).startswith("output=") else v for v in cmd]
            rerun=run(alternate,folder/"secondary")
            record["independent_release"]={**rerun,"equivalent_input":str(case.input),
                "basis":"same X GUI, same posterior and levels, CA equals conditional heights on every verified fixed branch"}
        if case.kind=="inactive":
            alternate={"X-DISABLED-FORCE":["-type","mcc"],
                       "X-LEGACY-LIMIT":["-type","mcc","-limitFrequency","0.7"],
                       "X-HEIGHT-MRCA":["-type","mcc","-heights","ca"],
                       "X-HELP-TF":["-tt",*case.extra]}[case.id]
            basis="same unmodified X release with the registered option spelling or built-in integer treatment"
            rerun=run([*java,"-cp",cp,command,"-threads","1",*alternate,case.input,
                       folder/"verified-release.tree"],folder/"secondary")
            record["independent_release"]={**rerun,"basis":basis,"equivalent_input":str(case.input)}
        if case.id in ("FX-GUI-TARGET","FX-LOW-SHORT") and not (folder/"upstream.tree").exists():
            command="beastfx.app.treeannotator.TreeAnnotator"
            equivalent=case.input
            if case.id=="FX-LOW-SHORT":
                alternate=["-lowMem","true"]
                equivalent=self.out/"inputs/canonical.trees"
                basis="same FX -lowMem on equivalent multiline Translate and byte-identical tree rows"
            else:
                alternate=["-topology","target","-target",case.extra[0],"-height","keep"]
                basis="FX CLI with the same keep service and the exact GUI-selected target file"
            rerun=run([*java,"-cp",os.pathsep.join(map(str,self.fxjars)),command,*alternate,
                       equivalent,folder/"verified-release.tree"],folder/"secondary")
            record["independent_release"]={**rerun,"basis":basis,"equivalent_input":str(equivalent)}
        if case.kind not in ("quit","empty"):
            compat="beast2" if fx else "beastx"
            cmd=["annotate","--compat",compat,"--format","native"]
            if case.kind=="help":
                cmd=["annotate","--help"]
            else:
                summary=folder/"summary.json"
                output=folder/"sophy.tree"
                record["inputs"]=[relative(p) for p in [case.input,*case.extra]]
                record["input_sha256"]={p:sha(p) for p in record["inputs"]}
                record["output"]=relative(output)
                record["auxiliary"]=[relative(summary)]
                for option in case.options:
                    if option in ("@metrics","@report"):
                        option=str(folder/("sophy.tsv" if option=="@metrics" else "clades.tsv"))
                        record["auxiliary"].append(option)
                    cmd.append(option)
                cmd.extend(["--tree-summary",str(summary),str(case.input),"-o",str(output)])
            record["argv"]=record["sophy_argv"]=cmd
            record["sophy"]=run([self.sophy,*cmd],folder/"candidate")
        try:
            result=evaluate(case,record,folder)
        except (ValueError,KeyError,IndexError,TypeError,OSError) as err:
            result={"status":"FAIL","error":sanitize(str(err))}
        record["comparison"]=result
        save(folder/"result.json",record)
        print(case.id,result["status"],result.get("error",result.get("mismatches","")),flush=True)
        return record

    def execute(self):
        records=[]
        for case in self.cases:
            if case.gui and not self.args.gui:
                continue
            if not re.search(self.args.only,case.id):
                continue
            records.append(self.invoke(case))
            save(self.out/"cases.json",records)
        check(records,"selection included no cases")
        totals=Counter(r["comparison"]["status"] for r in records)
        totals["reproduced_upstream_exceptions"]=sum(
            r["comparison"].get("release_entry")=="REPRODUCED_UPSTREAM_EXCEPTION" for r in records)
        totals["random_split_ties"]=sum(
            r["comparison"].get("release_entry")=="REPRODUCED_RANDOM_SPLIT_TIE" for r in records)
        totals["unregistered_spellings"]=sum(
            r["comparison"].get("release_entry")=="UNREGISTERED_RELEASE_SPELLING" for r in records)
        save(self.out/"totals.json",totals)
        print(json.dumps(totals),flush=True)
        return int(bool(totals["FAIL"]))


if __name__ == "__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--sophy",type=Path,default=Path("target/release/sophy"))
    parser.add_argument("--references",type=Path,default=Path("references"))
    parser.add_argument("--out",type=Path,required=True)
    parser.add_argument("--gui",action="store_true",help="also drive the two original desktop applications")
    parser.add_argument("--only",default=".",help="regex to select diagnostic reruns")
    sys.exit(Runner(parser.parse_args()).execute())
