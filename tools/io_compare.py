#!/usr/bin/env python3
"""Repeat BEAST X and BEAST.app LogCombiner checks using synthetic inputs.

Run at a project root. Reads only the pinned reference installation and the
supplied / synthetic fixtures. Writes into a fresh directory under this project.
GUI control events and Robot keyboard input are confined to separate Xvfb
sessions with isolated HOME and preferences. The Java entry points are real,
without patched JARs, CLI substitutes or reimplementations of the UI.
"""
import argparse
import csv
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import platform
import shlex
import shutil
import subprocess as sp
import sys
import tempfile
import time
from io_cases import CASES, PRECISION
from io_oracle import check_membership,read_log,read_trees,require

ROOT=Path.cwd()
UTC=dt.timezone.utc
def now():
    return dt.datetime.now(UTC).isoformat()
def sha(data):
    return hashlib.sha256(data).hexdigest()
def rel(path):
    return os.path.relpath(path,ROOT)
def clean(value):
    return str(value).replace(str(ROOT),".").replace(str(Path.home()),"<home>")
def save_json(path,record):
    path.write_text(json.dumps(record,indent=2,ensure_ascii=False)+"\n",encoding="utf-8")

def catalogue():
    """Fail closed if a matrix entry, test, or reference mapping was removed."""
    def load(name):
        with (ROOT/"docs"/name).open(encoding="utf-8",newline="") as handle:
            rows=list(csv.DictReader(handle,delimiter="\t"))
        table={row["id"]:row for row in rows}
        require(len(rows)==len(table)>0,"duplicate or missing catalogue identifiers")
        return table
    discovery=load("io-discovery.tsv")
    matrix=load("io-matrix.tsv")
    require(matrix.keys()==discovery.keys(),"discovery and matrix identifiers differ")
    index={c.code:[] for c in CASES}
    for key,row in matrix.items():
        prefix=key.split("-")[1]
        require(discovery[key]["reference"]=={"X":"beastx-combine","FX":"beast2-combine"}[prefix],"wrong upstream")
        for code in row["tests"].split(","):
            require(code in index and code.startswith(prefix+"-"),"unknown test or wrong reference: "+code)
            index[code].append(key)
    require(all(index.values()),"test case missing from discovery matrix")
    return index

def fixtures(folder):
    folder.mkdir()
    base=ROOT/"tests/fixtures/inputs"
    for name in ["burn15.log","burn100.log","burn10005.log","part1.trees","part2.trees","all.trees"]:
        shutil.copyfile(base/name,folder/name)
    numeric="state\tclock.rate\tskyline.popSize1\ttreeModel.rootHeight\tuntouched\tsource_id\n"
    numeric+="".join(f"{i*1000}\t1.250E-3\t-4.0\t2.0\t1.23E-4\t{i}\n" for i in range(1,8))
    (folder/"source.log").write_text("# synthetic decimal control\n"+numeric)
    (folder/"precision.log").write_text(
        "state\tclock.rate\tsource_id\n"+
        "".join(f"{i*1000}\t{value}\t{i}\n" for i,value in enumerate(PRECISION)))
    (folder/"exponent.log").write_text("state\tclock.rate\tx\n0\t1.0e-3\t0\n1000\t1.0E+3\t1\n")
    (folder/"other15.log").write_text("state\tx\n"+"".join(f"{i*1000}\t{i+1000}.0\n" for i in range(15)))
    (folder/"single.log").write_text("state\tx\n0\t12.0\n")
    (folder/"empty.log").write_text("state\tx\n")
    (folder/"repeat.log").write_text("state\tx\n0\t12.0\n1000\t13.0\n1000\t14.0\n")
    text="#NEXUS\nBegin trees;\nTranslate 1 A, 2 B;\n"
    for i in range(4):
        text+=f"tree STATE_{i*1000} [&lnP=-0.{i+1}] = [&R] (1[&rate=2]:1.000E-3,2:0.001)[&root=3];\n"
    (folder/"source.trees").write_text(text+"End;\n")
    (folder/"one.trees").write_text("\n".join(text.splitlines()[:4])+"\nEnd;\n")
    for i,n in enumerate([15,100]):
        d=folder/"particles"/f"particle{i}"
        d.mkdir(parents=True)
        shutil.copyfile(folder/f"burn{n}.log",d/"chain.log")

class Releases:
    def __init__(self,ref,scratch):
        self.scratch=scratch
        self.jdk=next(ref.glob("jdk-*/bin"))
        self.fx=ref/"fx/beast/jre"
        self.home=scratch/"home"
        self.home.mkdir()
        self.env=os.environ.copy()
        self.env.update(HOME=str(self.home),LC_ALL="C.UTF-8",LANG="C.UTF-8",GSETTINGS_BACKEND="memory")
        self.classes=scratch/"classes"
        self.classes.mkdir()
        self.cp={"X":rel(ref/"releases/BEASTv10.6.0/lib/beast.jar"),
            "FX":os.pathsep.join([rel(ref/"launcher.jar"),rel(ref/"releases/app/lib/*"),rel(ref/"releases/base/lib/*")])}
        self.main={"X":"dr.app.tools.logcombiner.LogCombiner","FX":"beastfx.app.tools.LogCombiner"}
        common=["-Duser.language=en","-Duser.home="+rel(self.home),"-Djava.util.prefs.userRoot="+rel(self.home/"prefs")]
        self.java={"X":[rel(self.jdk/"java"),*common],"FX":[rel(self.fx/"bin/java"),*common,
             "-Dprism.order=sw","-Dbeast.user.package.dir="+str((ref/"packages").resolve())]}
        self.release={}
        for name,asset in [("x","BEASTv10.6.0/lib/beast.jar"),("app","app/lib/BEAST.app.jar"),("base","base/lib/BEAST.base.jar")]:
            self.release[name]=sha((ref/"releases"/asset).read_bytes())
        self.release["launcher"]=sha((ref/"launcher.jar").read_bytes())
        self.release["java"]={name:sp.run([cmd[0],"-version"],capture_output=True,text=True,check=True).stderr for name,cmd in self.java.items()}
        self.ready=set()
    def cli(self,source):
        return [*self.java[source],"-cp",self.cp[source],self.main[source]]
    def driver(self,source):
        name="SwingCombiner" if source=="X" else "FxCombiner"
        if source not in self.ready:
            cp=self.cp[source]
            if source=="FX":
                target=self.scratch/"jfx"
                sp.run([self.jdk/"jimage","extract","--include","glob:/javafx.*/**","--dir",target,self.fx/"lib/modules"],
                       check=True,env=self.env)
                cp+=os.pathsep+os.pathsep.join(rel(target/("javafx."+name)) for name in ("graphics","controls","base"))
            sp.run([self.jdk/"javac","--release","17","-cp",cp,"-d",self.classes,"tools/io_gui/"+name+".java"],
                   check=True,env=self.env)
            self.ready.add(source)
        return ["xvfb-run","-a","-s","-screen 0 1280x1024x24",
                *self.java[source],"-cp",self.cp[source]+os.pathsep+rel(self.classes),name]

def execute(command,folder,tag,env,stdin=None):
    start=time.monotonic()
    p=sp.run(command,capture_output=True,timeout=55,input=stdin,env=env)
    record={"argv":[clean(v) for v in command],"exit":p.returncode,"elapsed_s":time.monotonic()-start}
    for stream,data in [("stdout",p.stdout),("stderr",p.stderr)]:
        log=folder/(tag+"."+stream)
        text=clean(data.decode(errors="replace"))
        log.write_text(text)
        record[stream]={"path":rel(log),"original_sha256":sha(data),"redacted_sha256":sha(log.read_bytes())}
    return p,record

def replay_args(case,inputs,folder):
    args=["combine","--compat","beastx" if case.source=="X" else "beast2",*shlex.split(case.sophy)]
    if case.expect in ("particle","missing-particle"):
        args+=["--particle-dir",rel(inputs/"particles"),"chain.log"]
    elif case.expect=="pipe":
        args+=["-"]
    else:args+=[rel(inputs/name) for name in case.inputs]
    return args

def upstream_args(case,release,inputs,target):
    names=[rel(inputs/name) for name in case.inputs]
    if case.gui:return [*release.driver(case.source),rel(target),case.gui,*names]
    args=release.cli(case.source)+shlex.split(case.upstream)
    if case.expect=="help":return args
    if case.source=="X":return [*args,*names,rel(target)]
    if case.expect in ("particle","missing-particle"):args+=["-dir",rel(inputs/"particles"),"-log","chain.log"]
    elif case.expect=="single-log-flag":args+=["-log",*names]
    else:
        for name in names:args+=["-log",name]
    if case.expect!="stdout":args+=["-o",rel(target)]
    return args

def run_case(case,exe,inputs,folder,releases,record):
    folder.mkdir()
    tree=any(name.endswith(".trees") for name in case.inputs)
    extension=".trees" if tree else ".log"
    reference=folder/("reference"+extension)
    candidate=folder/("sophy"+extension)
    mapping=folder/"mapping.tsv"
    config=folder/"request.json"
    originals={name:(inputs/name).read_bytes() for name in case.inputs if (inputs/name).is_file()}
    record.update(case=case.code,source=case.source,expect=case.expect,gui=case.gui,
        input_sha256={name:sha(value) for name,value in originals.items()})
    command=upstream_args(case,releases,inputs,reference)
    ref,record["upstream"]=execute(command,folder,"reference",releases.env)
    if case.expect=="stdout":
        reference.write_bytes(ref.stdout)
    text=ref.stdout+ref.stderr
    if case.gui:
        require(ref.returncode==0,"GUI event driver failed")
        require(b"default file=log" in text,"GUI defaults not observed")
        if case.source=="FX":require(b"BEAST.base v2.7.8" in text and b"BEAST.app v2.7.8" in text,"wrong JavaFX packages")
        if case.expect=="cancel":
            require(not reference.exists() and (b"action Cancel" in text or b"action Quit" in text),"cancel did not exit cleanly")
            record.update(sophy_argv=[],interactive_only="TUI cancel",checked="original GUI closed, no output")
            return
        require(b"add/remove verified" in text,"no GUI add/remove")
        if case.gui=="drop":require(b"drop accepted" in text,"no drag and drop")
        if case.source=="FX" and len(case.inputs)>1:require(b"Fill down burnin=20 verified" in text,"Fill down did not work")
    argv=replay_args(case,inputs,folder)
    record["sophy_argv"]=argv
    argv=list(argv)
    if case.expect not in ("help","stdout","pipe"):
        argv+=["--output",rel(candidate)]
    if case.expect!="help":
        argv+=["--mapping",rel(mapping),"--save-config",rel(config)]
    stdin=originals[case.inputs[0]] if case.expect=="pipe" else None
    if stdin is not None:record["sophy_stdin"]=rel(inputs/case.inputs[0])
    actual,record["sophy"]=execute([rel(exe),*argv],folder,"sophy",releases.env,stdin)
    if case.expect in ("stdout","pipe"):
        candidate.write_bytes(actual.stdout)
    for output in (reference,candidate,mapping,config):
        if output.exists():record.setdefault("artifacts",{})[output.name]={"path":rel(output),"sha256":sha(output.read_bytes()),"bytes":output.stat().st_size}
    if case.expect=="help":
        require(ref.returncode==0 and b"ombiner" in text and b"burnin" in text,"reference help failed")
        require(actual.returncode==0 and b"--renumber" in actual.stdout and b"--burnin-percent" in actual.stdout,"Sophy help failed")
        record.update(checked="help available, numerical comparison not applicable")
        return
    if case.expect in ("empty","incompatible","conflict","missing-particle"):
        require(actual.returncode!=0 and not candidate.exists() and not mapping.exists(),"Sophy failed to reject unsafe output")
        if case.expect=="conflict":
            require(ref.returncode!=0 or b"Exception" in text or b"Error:" in text,"original did not flag bad arguments")
        if case.expect=="empty" and reference.exists() and reference.stat().st_size:
            require(not (read_trees if tree else read_log)(reference.read_bytes()),"reference unexpectedly retained input")
        if case.tag=="unsafe-exponent":
            bad=reference.read_bytes()
            require(b"5E-1e-3" in bad and b"5E-1E+3" in bad,"X exponent defect no longer reproduced")
            record["reference_anomaly"]="Legacy X scaling emitted adjacent exponents. Sophy rejects malformed output."
        if case.expect=="missing-particle":
            require(b"particle" in text.lower() and b"Exception" in text,"missing particle not reported")
        record.update(checked="recorded original outcome and verified Sophy rejection without committed data or mapping")
        return
    require(ref.returncode==0 and reference.is_file(),"reference output unavailable")
    require(actual.returncode==0 and candidate.is_file(),"Sophy output unavailable")
    left=reference.read_bytes()
    right=candidate.read_bytes()
    record["byte_equal"]=left==right
    if case.expect=="particle":
        record["particle_exception_after_output"]=b"NullPointerException" in text
    if case.expect!="translate-defect" and case.expect!="particle":
        require(b"Exception" not in text,"reference reported an exception")
    record.update(check_membership(case,[originals[name] for name in case.inputs],left,right,mapping.read_bytes(),tree))
    if case.tag=="per-file-round":
        # Two 15-row chains. Removing 10% once on all 30 would retain 27.
        require(record["retained"]==(26 if case.source=="X" else 28),"rounded pooled sample count")
        record["pooled_counterexample"]=27
    if case.expect=="translate-defect":
        record["reference_anomaly"]="Original raw line combiner reused the first translation on the second shard. Sophy matched each source tree."
    else:require(left==right,"correct retained semantics but native byte stream differs")
    if not case.gui:
        aliases=["combine","--compat","beastx" if case.source=="X" else "beast2"]
        if case.source=="X":
            aliases+=[*shlex.split(case.upstream),*[rel(inputs/name) for name in case.inputs]]
        elif case.expect=="particle":
            aliases+=[*shlex.split(case.upstream),"-dir",rel(inputs/"particles"),"-log","chain.log"]
        else:
            aliases+=shlex.split(case.upstream)
            if case.expect=="single-log-flag":aliases+=["-log",*[rel(inputs/name) for name in case.inputs]]
            else:
                for name in case.inputs:aliases+=["-log",rel(inputs/name)]
        alias_path=folder/("aliases"+extension)
        alias,record["compatibility_aliases"]=execute([rel(exe),*aliases,"-o",rel(alias_path)],folder,"aliases",releases.env)
        require(alias.returncode==0 and alias_path.is_file() and alias_path.read_bytes()==right,"CLI compatibility spelling mismatch")
        record["alias_sha256"]=sha(alias_path.read_bytes())
    readback=folder/("reread"+extension)
    read_cmd=releases.cli(case.source)
    if case.source=="FX":read_cmd+=["-log",rel(candidate),"-b","0","-o",rel(readback)]
    else:
        if tree:read_cmd+=["-trees"]
        read_cmd+=["-burnin","0",rel(candidate),rel(readback)]
    again,record["reread"]=execute(read_cmd,folder,"reread",releases.env)
    require(again.returncode==0 and readback.is_file() and b"Exception" not in again.stdout+again.stderr,"reference could not reread")
    parse=read_trees if tree else read_log
    require(parse(readback.read_bytes())==parse(right),"reference reread changed semantic output")
    record["reread_sha256"]=sha(readback.read_bytes())
    record["checked"]="source indices, states, output values or descendant sets, metadata and original reread"

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs",type=Path,default=Path("references"))
    parser.add_argument("--exe",type=Path,default=Path("target/release/sophy"))
    parser.add_argument("--out",type=Path,default=Path("reports/evidence/io-"+dt.datetime.now(UTC).strftime("%Y%m%d-%H%M%S")))
    parser.add_argument("--case",action="append",default=[])
    parser.add_argument("--scope",choices=("all","cli","gui"),default="all")
    args=parser.parse_args()
    jobs=[case for case in CASES if (not args.case or case.code in args.case) and
          (args.scope=="all" or (args.scope=="gui")==bool(case.gui))]
    require(jobs,"no matching test cases")
    require(ROOT in args.out.resolve().parents,"output must be local to the project")
    index=catalogue()
    exe=args.exe.resolve()
    require(exe.is_file(),"missing executable")
    out=args.out
    out.mkdir(parents=True,exist_ok=False)
    inputs=out/"inputs"
    fixtures(inputs)
    scratch=ROOT/"scratch"
    scratch.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="io-controls-",dir=scratch) as temp:
        releases=Releases(args.refs,Path(temp))
        environment={"start":now(),"platform":platform.platform(),"sophy_sha256":sha(exe.read_bytes()),"releases":releases.release,
                     "driver_sha256":{p.name:sha(p.read_bytes()) for p in [*Path("tools").glob("io_*.py"),*Path("tools/io_gui").glob("*.java"),*Path("docs").glob("io-*.tsv")]},
                     "suite":[c.code for c in jobs]}
        save_json(out/"environment.json",environment)
        done=[];failures=[]
        for n,case in enumerate(jobs,1):
            record={"started":now(),"discovery_ids":index[case.code],"replay":["python3","tools/io_compare.py","--case",case.code],
                    "environment_sha256":sha((out/"environment.json").read_bytes())}
            try:
                run_case(case,exe,inputs,out/case.code,releases,record)
                record["result"]="verified";done.append(case.code)
            except Exception as exc:
                record["result"]="mismatch";record["reason"]=clean(str(exc));failures.append(case.code)
            record["finished"]=now()
            save_json(out/(case.code+".json"),record)
            print(f"{n}/{len(jobs)} {case.code} {record['result']} {record.get('reason','')}",file=sys.stderr,flush=True)
    save_json(out/"summary.json",{"finish":now(),"verified":done,"mismatches":failures})
    print(rel(out),len(done),"verified",len(failures),"mismatches")
    return int(bool(failures))
if __name__=="__main__":sys.exit(main())
