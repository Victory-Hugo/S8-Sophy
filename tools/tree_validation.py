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
    result = compare(ref_path,candidate,limit=1e-12 if case.input.name=="all.trees" else 1e-10)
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


def evaluate(case, record, folder):
    source = record["reference"]
    logs=diagnostics(source)
    check(not source["timeout"],"release invocation timed out")
    if case.gui:
        check("WINDOW\t" in logs and "CLICK\t" in logs,"GUI did not reach the action button")
    if case.kind=="quit":
        check(source["returncode"]==0 and "CLICK\tQuit" in logs and not (folder/"upstream.tree").exists(),
              "GUI quit did not finish without output")
        return {"status":"PASS","check":"quit"}
    if case.kind=="empty":
        check("No input file specified" in logs and not (folder/"upstream.tree").exists(),
              "missing input was not rejected")
        return {"status":"PASS","check":"empty-input"}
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
    indirect = record.get("independent_release")
    if indirect is not None:
        # The original exception and its exact preconditions are part of
        # the regression. A missing or different diagnostic must still fail.
        check(not ref_path.exists(),"unexpected output from defective release entry")
        if case.id=="FX-LOW-SHORT":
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
    result=compare_tree(case,ref_path,output,meta,logs,folder)
    result["summary_sha256"]=sha(folder/"summary.json")
    result["posterior_samples"]=meta["samples"]
    result["release_entry"]="REPRODUCED_UPSTREAM_EXCEPTION" if indirect else "DIRECT"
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
        check(len(known)==len(self.cases) and not self.ids.keys()-known, "case matrix and script are out of sync")
        files=[self.sophy,self.xjar,self.refs/"launcher.jar",self.refs/"beast2-app/version.xml",
               Path("tools/tree_cases.py"),Path("tools/tree_compare.py"),Path("tools/tree_validation.py"),
               Path("tools/tree_gui.java"),Path("docs/tree-matrix.tsv"),Path("tests/fixtures/inputs/all.trees")]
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
