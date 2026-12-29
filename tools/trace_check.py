#!/usr/bin/env python3
"""Differential reference runs on synthetic logs only. Run from the repository root."""
from __future__ import annotations
import argparse, csv, hashlib, json, math, os, pathlib, random, re, shlex, subprocess, sys, zipfile
from collections import Counter
from datetime import datetime, timezone
from statistics import mean
from xml.etree import ElementTree as ET
P=pathlib.Path
FIX=P("tests/fixtures/inputs")
KEYS="mean mcse sd median hpd95.0 hpd95.1 act ess geometric_mean variance hpd50.0 hpd50.1 min max q1 q3 cpd95.0 cpd95.1".split()
MODERN="rhat rhat_rank rhat_folded ess_bulk ess_tail ess_mean mcse_mean".split()
SEED=20261229
MASK=2**64-1
PANEL_LABELS={
    "kde":("Kernel density","Value","Density"),
    "histogram":("Histogram","Value","Density"),
    "violin":("Violin","Parameter or group","Value"),
    "bar":("Bar","category","Probability"),
    "trace":("Trace","Original state","Value"),
    "scatter":("Scatter","theta","beta"),
    "bubble":("Bubble","integer","category"),
}

def digest(path):
    return hashlib.sha256(P(path).read_bytes()).hexdigest()

def indices(n):
    state=SEED
    while True:
        state=(state+0x9e3779b97f4a7c15)&MASK
        x=state
        x=((x^(x>>30))*0xbf58476d1ce4e5b9)&MASK
        x=((x^(x>>27))*0x94d049bb133111eb)&MASK
        x^=x>>31
        if x>=(2**64)%n:
            yield x%n

def write_tsv(path,header,rows):
    with open(path,"x",encoding="utf-8",newline="") as f:
        w=csv.writer(f,delimiter="\t",lineterminator="\n")
        w.writerow(header)
        w.writerows(rows)

def make_gui(path):
    rng=random.Random(SEED)
    header=("state theta beta rootHeight n0 growthRate skyline.popSize1 skyline.popSize2 "
            "skyline.groupSize1 skyline.groupSize2 skyride.logPopSize1 skyride.logPopSize2 "
            "skygrid.logPopSize1 skygrid.logPopSize2 skygrid.cutOff integer category").split()
    rows=[]
    for i in range(90):
        rows.append((i*1000,25+rng.gauss(0,2),5+math.sin(i)*2,8+rng.random(),90+rng.random()*12,
                     0.01+rng.random()/10,20+rng.random(),50+rng.random(),1,1,3+rng.random(),
                     3.5+rng.random(),4+rng.random(),4.5+rng.random(),2.0,i%4,['red','blue','green'][i%3]))
    write_tsv(path,header,rows)

def make_logs(root):
    rng=random.Random(SEED)
    paths=[]
    for n in (4,6,7,12,45,100,297,4097):
        group=[]
        for chain in range(3):
            path=root/f"n{n}-{chain}.log"
            z=0.0
            samples=[]
            for i in range(n):
                z=.985*z+rng.gauss(0,0.2)
                samples.append([1000*i,rng.gauss(0,1),float(i%4),(-1.)**i*i,z,
                              chain*1.5+rng.gauss(0,1),rng.gauss(0,0.5+chain),rng.gauss(0,1)/max(1e-6,rng.random()),(-1)**chain*3+rng.gauss(0,1)])
            write_tsv(path,["state","normal","tied","negative","ar","shift","scale","heavy","multimodal"],samples)
            group.append(path)
        paths.append(group)
    return paths

def select(x,path):
    for k in path.split('.'):
        x=x[int(k)] if k.isdigit() else x[k]
    return x

class Check:
    def __init__(self,opts):
        refs=opts.refs
        self.exe=opts.exe
        self.root=opts.output
        self.root.mkdir(parents=True,exist_ok=False)
        self.launcher=refs/"launcher.jar"
        self.tracer=refs/"releases/lib/tracer.jar"
        self.x=refs/"releases/BEASTv10.6.0/lib/beast.jar"
        self.fx=[refs/"releases/app/lib/BEAST.app.jar",refs/"releases/base/lib/BEAST.base.jar"]
        self.classes=self.root/"classes"
        self.classes.mkdir()
        self.jdk=next(refs.glob("jdk-21*/bin"))
        self.cmds=[]
        self.failures=[]
        self.diffs=[]
        self.observations=[]
        self.jars={p.name:digest(p) for p in [self.tracer,self.x,*self.fx,self.launcher]}
    def run(self,tag,args,allow_failure=False):
        args=list(map(str,args))
        stdout=self.root/(tag+".out");stderr=self.root/(tag+".err")
        try:
            p=subprocess.run(args,capture_output=True,timeout=120,check=False)
        except subprocess.TimeoutExpired as err:
            p=subprocess.CompletedProcess(args,124,err.stdout or b"",err.stderr or b"")
        for file,data in ((stdout,p.stdout),(stderr,p.stderr)):
            file.write_bytes(data.replace(str(P.cwd()).encode(),b".").replace(str(P.home()).encode(),b"~"))
        self.cmds.append([tag,shlex.join(args),p.returncode,digest(stdout),digest(stderr)])
        with (self.root/"commands.jsonl").open("a") as f:
            print(json.dumps({"case":tag,"argv":args,"exit":p.returncode,
                              "stdout_sha256":digest(stdout),"stderr_sha256":digest(stderr)},ensure_ascii=False),file=f)
        if p.returncode and not allow_failure:
            raise RuntimeError(f"{tag} exited {p.returncode}: see {stderr}")
        return stdout.read_text(encoding="utf-8",errors="replace")
    def java(self,tag,jars,main,*args,gui=False,allow_failure=False):
        cp=os.pathsep.join(map(str,[*jars,self.classes]))
        return self.run(tag,([ "xvfb-run","-a"] if gui else [])+[self.jdk/"java",
             "-Djava.util.prefs.userRoot="+str(self.root/"preferences"),"-Duser.timezone=UTC","-cp",cp,main,*args],allow_failure)
    def rust(self,tag,compat,paths,*args):
        data=self.run(tag,[self.exe,("trace" if compat=="tracer" else "analyse"),"--compat",compat,*args,*paths])
        return json.loads(data)
    def compare(self,case,field,actual,reference,exact=False):
        if reference is None or isinstance(reference,float) and not math.isfinite(reference):
            err=0 if actual is None else None
            threshold=0
        elif isinstance(reference,(str,bool)):
            err=0 if actual==reference else None
            threshold=0
        else:
            err=None if actual is None else abs(actual-reference)
            if exact:
                threshold=0
            elif field in MODERN+["act","ess","mcse","bootstrap_se","correlation"]:
                threshold=1e-6*abs(reference) if reference else 1e-10
            else:
                threshold=1e-10*max(1,abs(reference))
        good=err is not None and err<=threshold
        record=[case,field,actual,reference,err,threshold,"PASS" if good else "FAIL"]
        self.diffs.append(record)
        if not good:self.failures.append(record)
    def api(self):
        nonzero=self.root/"nonzero.log"
        write_tsv(nonzero,["state","alpha","beta"],((5000+i*1000,1.0+i%5,7.+math.cos(i)) for i in range(15)))
        fixed=self.root/"constant.log"
        write_tsv(fixed,["state","constant","zeros","near","permuted"],((1000*i,5.,0.,3.+1e-8*(i+1),float(i+1)) for i in range(4)))
        bootstrap=self.root/"bootstrap.tsv"
        idx=indices(4)
        bootstrap.write_text(''.join('\t'.join(str(next(idx)) for _ in range(4))+'\n' for _ in range(1000)))
        for compat,jars in (("tracer",[self.tracer]),("beastx",[self.x]),("beast2",self.fx)):
            fx=compat=="beast2"
            checks=[(f,0) for f in sorted(FIX.glob("stats*.log"))]+[(fixed,0),(nonzero,None),(nonzero,10 if fx else 2500),(self.root/"n4097-0.log",0)]
            for i,(path,burn) in enumerate(checks):
                tag=f"{compat}-{i}"
                probe_burn=burn if burn is not None else (10 if fx else -1)
                marginal=compat=="beastx" and path==FIX/"stats4.log"
                stdout=self.java(tag,jars,"TraceProbe",compat,path,probe_burn,*([bootstrap] if marginal else []))
                flags=[] if burn is None else ["--burnin-percent" if fx else "--burnin-states",burn]
                if marginal:flags.extend(["--marginal","x","--seed",SEED])
                results=self.rust(tag+"-rust",compat,[path],*flags)
                rows={r["column"]:r for r in results}
                for line in stdout.splitlines():
                    parts=line.split("\t")
                    if parts[0]=="INPUT":
                        self.compare(tag,"removed",results[0]["removed"],int(parts[2]),True)
                        self.compare(tag,"step",results[0]["input_step"],int(parts[3]),True)
                        self.compare(tag,"max_state",results[0]["raw_last_state"],int(parts[4]),True)
                    if parts[0]!="RESULT":continue
                    key=parts[1]
                    if key=="AICM":
                        row=rows["x"]["marginal"]
                        self.compare(tag,"replicates",row["replicates"],int(parts[2]),True)
                        self.compare(tag,"aicm",row["aicm"],float(parts[3]))
                        self.compare(tag,"bootstrap_se",row["bootstrap_se"],float(parts[4]))
                        continue
                    r=rows[key]
                    self.compare(tag+"."+key,"count",r["count"],int(parts[2]),True)
                    for k,value in zip(KEYS,parts[3:]):
                        self.compare(tag+"."+key,k,select(r,k),float(value))
    def cli(self):
        source=self.root/"nonzero.log"
        for tag,jars,entry,flags,rflags in [
            ("x-full",[self.x],"dr.app.tools.LogAnalyser",["-burnin","2500"],["--burnin-states","2500"]),
            ("x-short",[self.x],"dr.app.tools.LogAnalyser",["-short","-stdErr","-hpd","-ess"],["--short","--std-err","--hpd","--ess"]),
            ("fx-full",self.fx,"beastfx.app.tools.LogAnalyser",["-quiet","-b","10"],["--burnin-percent","10"]),
            ("fx-one",self.fx,"beastfx.app.tools.LogAnalyser",["-quiet","-oneline","-threads","2","-tag","beta"],["--oneline","--threads","2","--tag","beta"])
        ]:
            x=tag.startswith("x")
            out=self.java(tag,jars,entry,*flags,source)
            sophy=self.run(tag+"-rust",[self.exe,"analyse","--compat","beastx" if x else "beast2","--format","native",*rflags,source])
            refrows=out.splitlines()
            for line in sophy.splitlines():
                if not line.strip() or line.startswith(" * WARNING"):continue
                if line in refrows:self.compare(tag,"native",line,line);continue
                match=next((s for s in refrows if s and line and s.split()[:1]==line.split()[:1]),None)
                self.compare(tag,"native",line,match or "NO MATCH")
        err=self.java("fx-short-label",self.fx,"beastfx.app.tools.LogAnalyser","-b",0,FIX/"stats4.log",allow_failure=True)
        if "StringIndexOutOfBoundsException" in (self.root/"fx-short-label.err").read_text()+err:
            self.observations.append("BEAST.app full-format label length <4 triggers StringIndexOutOfBoundsException; TraceProbe records pre-format values.")
        self.java("x-marginal",[self.x],"dr.app.tools.LogAnalyser","-marginal","alpha",source)
        self.java("x-marginal-missing",[self.x],"dr.app.tools.LogAnalyser","-marginal","missing",source,allow_failure=True)
        self.java("x-help",[self.x],"dr.app.tools.LogAnalyser","-help")
        self.java("fx-help",self.fx,"beastfx.app.tools.LogAnalyser","-help")
    def aliases(self):
        x="dr.app.tools.LogAnalyser"
        fx="beastfx.app.tools.LogAnalyser"
        p=self.root/"nonzero.log"
        jar=self.run("jar-access",[self.jdk/"javap","-classpath",self.tracer,"-p","-c",
            "tracer.application.AnalysisMenuFactory","tracer.application.TracerApp","tracer.analysis.TemporalAnalysisFrame"])
        self.compare("jar-access","extended skyline menu","getExtendedBayesianSkylineAction" in jar,False)
        self.compare("jar-access","trait menu","getTraitThroughTimeAction" in jar,False)
        self.compare("jar-access","temporal addition","getAddBayesianSkylineAction" in jar,True)
        self.run("compile-chooser",[self.jdk/"javac","-d",self.classes,"tools/trace_Chooser.java"])
        for tag,jars,entry in [("x",[self.x],x),("fx",self.fx,fx)]:
            key=tag+"-chooser"
            text=self.java(key,jars+([self.launcher] if tag=="fx" else []),"TraceChooser",entry,p,gui=True)
            self.compare(key,"file picker","CHOOSER" in text+(self.root/(key+".err")).read_text(),True)
            if "alpha" not in text:self.observations.append(key+" opened native picker, no report returned")
            for name,opt in [("help","-help"),("long-help","--help"),("h","-h")]:
                key=tag+"-opt-"+name
                text=self.java(key,jars,entry,opt)
                self.compare(key,"usage","burnin" in text,True)
        for key,opt in [("burnin","-burnin"),("long-burnin","--burnin"),("b","-b")]:
            case="x-burn-"+key
            out=self.java(case,[self.x],x,opt,2500,p)
            self.compare(case,"burn states","burnIn   <= 2500" in out,True)
            case="fx-opt-"+key
            out=self.java(case,self.fx,fx,opt,10,p)
            self.compare(case,"burn percent",out,(self.root/"fx-full.out").read_text())
        for key,opt in [("t","-t"),("tag","-tag"),("long-tag","--tag")]:
            case="fx-opt-"+key
            out=self.java(case,self.fx,fx,opt,"beta,alpha","-oneline",p)
            self.compare(case,"file order",out.startswith("sample\tfilename\talpha.mean"),True)
        for key,opt in [("short","-short"),("long-short","--short")]:
            case="x-short-"+key
            out=self.java(case,[self.x],x,opt,p)
            self.compare(case,"header","file\talpha\tbeta\tminESS\tchainLength" in out,True)
        for key,opt,word in [("stderr","-stdErr","alpha stdErr"),("long-stderr","--stdErr","alpha stdErr"),
                            ("ess","-ess","alpha ESS"),("e","-e","alpha ESS"),("long-ess","--ess","alpha ESS"),
                            ("hpd","-hpd","alpha hpdLower"),("long-hpd","--hpd","alpha hpdLower"),
                            ("m","-m","marginal likelihood"),("marginal","-marginal","marginal likelihood"),
                            ("long-marginal","--marginal","marginal likelihood")]:
            case="x-opt-"+key
            extra=["alpha"] if word=="marginal likelihood" else []
            out=self.java(case,[self.x],x,"-short",opt,*extra,p)
            self.compare(case,"header",word in out,True)
        for key,args,word in [("x-s-ambiguous",["-s"],"overlaps"),("x-s-qualified",["-short","-s"],"alpha stdErr"),
                              ("x-std-invalid",["-std"],"ArgumentException"),("x-burn-excess",["-b",500000],"Invalid index")]:
            out=self.java(key,[self.x],x,*args,p,allow_failure=True)
            self.compare(key,"response",word in out+(self.root/(key+".err")).read_text(),True)
        output=self.root/"native-x.txt"
        self.java("x-output",[self.x],x,p,output)
        self.compare("x-output","report","statistic\tmean\tstdErr" in output.read_text(),True)
        directory=self.root/"nested"
        (directory/"inner").mkdir(parents=True)
        (directory/"a.log").write_bytes(p.read_bytes())
        (directory/"inner/b.p").write_bytes(p.read_bytes())
        (directory/"ignore.txt").write_bytes(p.read_bytes())
        out=self.java("x-recursive",[self.x],x,"-short",directory)
        self.compare("x-recursive","reports",out.count("Loading log "),2,True)
        self.compare("x-recursive","headers",out.count("file\talpha"),1,True)
        for key,args,word in [("fx-zero-threads",["-oneline","-threads",0],"sample\tfilename"),
                              ("fx-tag-missing",["-oneline","-t","missing"],"sample\tfilename"),
                              ("fx-excess",["-b",110],"NegativeArraySizeException"),
                              ("fx-quiet",["-quiet"],"item ") ]:
            out=self.java(key,self.fx,fx,*args,p,allow_failure=True)
            self.compare(key,"response",word in out+(self.root/(key+".err")).read_text(),True)
        out=self.java("fx-multi",self.fx,fx,"-threads",2,"-oneline",p,directory/"a.log")
        self.compare("fx-multi","header",out.count("sample\tfilename"),1,True)
        self.compare("fx-multi","rows",sum(row.startswith(("0\t","1\t")) for row in out.splitlines()),2,True)
        categorical=self.root/"categorical.log"
        write_tsv(categorical,["state","boolean","category","theta"],((i*1000,["true","false"][i%2],["east","west","north"][i%3],i+0.5) for i in range(30)))
        out=self.java("fx-category",self.fx,fx,"-oneline",categorical)
        self.compare("fx-category","categorical","category.mean" in out,True)
    def posterior(self,groups):
        for i,paths in enumerate(groups):
            case="posterior-"+str(i)
            ref=self.run(case,["Rscript","--vanilla","tools/trace_posterior.R",*paths])
            rows=self.rust(case+"-rust","sophy",paths,"--burnin-samples","0")
            by_name={r["column"]:r["diagnostics"] for r in rows if r["chain"]==1}
            for line in ref.splitlines()[1:]:
                parts=line.split("\t")
                for metric,v in zip(MODERN,parts[1:]):
                    self.compare(case+"."+parts[0],metric,by_name[parts[0]][metric],float(v) if v!="NA" else None)
    def gui(self):
        log=self.root/"ui.log";make_gui(log)
        folder=self.root/"ui"
        self.java("gui",[self.tracer],"tracer.application.TraceDriver","gui",log,0,folder,gui=True)
        for default in (True,False):
            name="default" if default else "explicit"
            rows=self.rust("gui-"+name,"tracer",[log],*([] if default else ["--burnin-states","0"]))
            with open(folder/(name+".tsv")) as f:
                ref=list(csv.DictReader(f,delimiter="\t"))
            for row,t in zip(rows,ref):
                case="gui-"+name+"."+t["column"]
                self.compare(case,"column",row["column"],t["column"])
                if t["type"]!="real":continue
                self.compare(case,"count",row["count"],int(t["count"]),True)
                for k in KEYS:
                    key=k.replace(".0","_low").replace(".1","_high")
                    self.compare(case,k,select(row,k),float(t[key]))
        self.compare("gui","reload",digest(folder/"reloaded.tsv"),digest(folder/"explicit.tsv"))
        self.compare("gui","clear filters",digest(folder/"cleared.tsv"),digest(folder/"explicit.tsv"))
        self.compare("gui","clear categories",digest(folder/"cleared-category.tsv"),digest(folder/"explicit.tsv"))
        with log.open() as stream:
            original=list(csv.DictReader(stream,delimiter="\t"))
        for tag,query in [("filtered","theta=23..26"),("multi-numeric","theta=23..26;beta=3.1..5.8"),
                          ("multi-filter","theta=23..26;category=red|blue")]:
            selected=self.root/("gui-"+tag+".tsv")
            rows=self.rust("gui-"+tag,"tracer",[log],"--burnin-states","0","--filter",query,"--selected-trace",selected)
            expected=[r for r in original if 23<=float(r["theta"])<=26
                      and (tag!="multi-numeric" or 3.1<=float(r["beta"])<=5.8)
                      and (tag!="multi-filter" or r["category"] in ("red","blue"))]
            with selected.open() as stream:
                states=[r["state"] for r in csv.DictReader(stream,delimiter="\t")]
            self.compare("gui."+tag,"selected states",",".join(states),",".join(r["state"] for r in expected))
            error=folder/(tag+".error")
            if error.exists():
                self.observations.append("Tracer 1.7.2 "+tag+" "+error.read_text()+". Cached output kept separately. Numeric values verified using exact state intersection.")
                for row in rows:
                    if row["kind"]=="real":
                        self.compare("gui."+tag+"."+row["column"],"mean",row["mean"],sum(float(r[row["column"]]) for r in expected)/len(expected))
                continue
            with (folder/(tag+".tsv")).open() as stream:
                ref=list(csv.DictReader(stream,delimiter="\t"))
            self.compare("gui."+tag,"column count",len(rows),len(ref),True)
            for actual,reference in zip(rows,ref):
                if reference["type"]!="real":continue
                case="gui."+tag+"."+reference["column"]
                self.compare(case,"mean",actual["mean"],float(reference["mean"]))
                self.compare(case,"count",actual["count"],int(reference["count"]),True)
        self.compare("gui","trace table",digest(folder/"single-3.tsv"),digest(folder/"table.tsv"))
        with open(folder/"ui.tsv") as f:events=list(csv.DictReader(f,delimiter="\t"))
        for phase in ("single","paired","multiple","combined","temporal","removed","empty"):
            self.compare("gui."+phase,"menu",any(e["phase"]==phase and e["kind"]=="menu" for e in events),True)
        for phase,n in {"trace.legend":9,"density.legend":9,"trace.color":3,"density.color":3,
                        "estimates.bins":7,"estimates.display":2,"grouped.display":2,
                        "scatter":3,"matrix":1,"scatter.setup":1,"density.setup":1,
                        "estimates.setup":1,"grouped.setup":1}.items():
            self.compare("gui."+phase,"controls",sum(e["phase"]==phase and e["kind"]=="invoke" for e in events),n,True)
        for e in events:
            if e["kind"]=="export" and e["enabled"]=="false":
                self.observations.append(f'Tracer {e["phase"]} data-table export: {e["details"]}')
        raw=(folder/"raw.tsv").read_text().splitlines()
        if len(raw)!=91:self.observations.append(f"Tracer raw export retained {len(raw)-1} of 90 draws (step 1000).")
        for phase,name,enabled in [
                ("single","parameter name",True),("multiple","parameter name",False),
                ("combined","parameter name",True),("single","file burn-in",True),
                ("combined","combined burn-in",False),("multiple","combined burn-in",False)]:
            self.compare("gui."+phase,name,next(e["enabled"] for e in events if e["phase"]==phase and e["kind"]=="cell" and e["name"]==name),str(enabled).lower())
        for name in ["demographic","skyline","skyride","skygrid","lineages","density","conditional"]:
            msg=[e["value"] for e in events if e["name"]=="multiple-"+name and e["kind"]=="open"]
            self.compare("gui.multiple",name,msg[0],"Invalid Action" if name=="conditional" else "Unable to perform analysis")
            self.compare("gui.multiple",name+" dialogs",len(msg),2 if name in ("lineages","density") else 1,True)
        self.compare("gui.combined","conditional",next(e["value"] for e in events if e["kind"]=="message" and e["name"]=="combined-conditional"),"Combined Traces Detected")
        for edit in ("Cut","Paste","Delete","Select All","Find"):
            menus=[e["enabled"] for e in events if e["kind"]=="menu" and e["name"].startswith("Edit/"+edit)]
            self.compare("gui.edit",edit,",".join(menus),",".join(["false"]*7))
    def entrypoints(self):
        with zipfile.ZipFile(self.tracer) as jar:
            classes=sorted(n[:-6].replace("/",".") for n in jar.namelist() if n.startswith("tracer/") and n.endswith(".class"))
            self.compare("jar-access","classes",len(classes),181,True)
            self.compare("jar-access","services",sum(n.startswith("META-INF/services/") for n in jar.namelist()),0,True)
            self.compare("jar-access","main","Main-Class: tracer.application.TracerApp" in jar.read("META-INF/MANIFEST.MF").decode(),True)
        code=self.run("jar-all",[self.jdk/"javap","-classpath",self.tracer,"-p","-c",*classes])
        self.compare("jar-access","main methods",code.count("public static void main(java.lang.String[]);"),1,True)
        access=[]
        for method,n in [("getExtendedBayesianSkylineAction",0),("getAddExtendedBayesianSkylineAction",0),
                        ("getTraitThroughTimeAction",0),("getExportFullStatisticsAction",0),("getAddBayesianSkylineAction",2)]:
            calls=len(re.findall(r"\binvoke\w*\s+.*\b"+method+r"\b",code))
            self.compare("jar-access",method,calls,n,True)
            access.append([method,code.count(method+"();"),calls])
        write_tsv(self.root/"jar-entries.tsv",["method","declarations","calls"],access)
        log=self.root/"ui.log"
        for mode in ("argv","embedded","embedded-exit","rename"):
            target=self.root/(mode+".tsv")
            stdout=self.java(mode,[self.tracer],"tracer.application.TraceDriver",mode,log,0 if mode=="rename" else 2500,target,gui=True)
            if mode=="rename":
                self.compare(mode,"label","RENAME\tPosterior scale\t0" in stdout,True)
                if "IndexOutOfBoundsException" in stdout:
                    self.observations.append("Tracer 1.7.2 saved the changed name but FrequencyPanel failed on the stale index.")
                rows=self.rust(mode+"-rust","tracer",[log],"--burnin-states","0","--rename","theta=Posterior scale")
                self.compare(mode,"source",rows[0]["source_column"],"theta")
            else:
                self.compare(mode,"effective burn",f"LAUNCH\t{mode}\t8900\t8\t16" in stdout,True)
                if mode!="argv":
                    self.observations.append(mode+": the requested 2500 state burn-in was reset to 8900 during log loading.")
                rows=self.rust(mode+"-rust","tracer",[log])
            with target.open() as stream:
                ref=list(csv.DictReader(stream,delimiter="\t"))
            self.compare(mode,"columns",len(rows),len(ref),True)
            for row,t in zip(rows,ref):
                case=mode+"."+t["column"]
                self.compare(case,"column",row["column"],t["column"])
                if t["type"]!="real":continue
                self.compare(case,"count",row["count"],int(t["count"]),True)
                for k in KEYS:
                    key=k.replace(".0","_low").replace(".1","_high")
                    self.compare(case,k,select(row,k),float(t[key]))
    def panels(self):
        log=self.root/"ui.log"
        for panel,columns,file in [
            ("kde",["theta"],"single-1.tsv"),("histogram",["theta"],"Histogram-1.tsv"),
            ("violin",["theta"],"Violin-1.tsv"),("bar",["category"],"category-1.tsv"),
            ("trace",["theta"],"single-3.tsv"),("scatter",["theta","beta"],"paired-2.tsv"),
            ("bubble",["integer","category"],"discrete-2.tsv")]:
            tag="panel-"+panel
            dest=self.root/(tag+".tsv")
            flags=["--burnin-states","0","--panel",panel,"--panel-data",dest,
                   "--svg",self.root/(tag+".svg"),"--pdf",self.root/(tag+".pdf")]
            for c in columns:flags+=["--column",c]
            result=self.rust(tag,"tracer",[log],*flags)
            with (self.root/"ui"/file).open() as src:
                ref=list(csv.reader(src,delimiter="\t"))[1:]
            with dest.open() as src:
                actual=list(csv.DictReader(src,delimiter="\t"))
            if panel=="scatter":
                # Compare all rows after unchecking Sample only and ensure style
                # changes leave the paired data table untouched.
                for operation in ("Sample-only","Draw-as-points","Use-translucency"):
                    with (self.root/"ui"/("scatter-"+operation+"-2.tsv")).open() as stream:
                        full=list(csv.reader(stream,delimiter="\t"))[1:]
                    self.compare(tag,operation+".length",len(actual),len(full),True)
                    for i,(row,pair) in enumerate(zip(actual,full)):
                        for k,value in zip(["x","y"],pair):
                            self.compare(f"{tag}.{operation}.{i}",k,float(row[k]),float(value))
                full_result=self.rust("panel-scatter-full","tracer",[log],"--column","theta","--column","beta",
                                      "--burnin-states","0","--panel","scatter","--full-points")
                preview=full_result[0]["preview"][0]["points"]
                self.compare(tag,"full preview points",len(preview),len(full),True)
                for i,(row,pair) in enumerate(zip(preview,full)):
                    for k in range(2):
                        self.compare(f"{tag}.full.{i}",str(k),row[k],float(pair[k]))
                actual=[dict(zip(["x","y"],p)) for p in result[0]["preview"][0]["points"]]
            self.compare(tag,"points",len(actual),len(ref),True)
            for i,(row,pair) in enumerate(zip(actual,ref)):
                for k,value in zip(["x","y"],pair):
                    self.compare(f"{tag}.{i}",k,float(row[k]),float(value))
                if panel=="bubble":
                    a,b=map(float,pair)
                    exact=sum(i%4==a and i%3==b for i in range(90))
                    self.compare(f"{tag}.{i}","frequency",int(row["count"]),exact,True)
            # Keep both the default scientific title and the original Sophy text
            # probe. A brand name alone cannot prove that axis labels survived.
            title,x,y=PANEL_LABELS[panel]
            self.panel_text(tag,tag,title,x,y)
            named=tag+"-titled"
            named_title="Sophy · "+title
            named_flags=["--burnin-states","0","--panel",panel,"--title",named_title,
                         "--svg",self.root/(named+".svg"),"--pdf",self.root/(named+".pdf")]
            for c in columns:named_flags+=["--column",c]
            self.rust(named,"tracer",[log],*named_flags)
            extracted=self.panel_text(tag,named,named_title,x,y)
            self.compare(tag,"extractable text","Sophy" in extracted,True)
        self.joint_chains(log)
    def panel_text(self,tag,stem,title,x,y):
        pdf=self.root/(stem+".pdf")
        svg=ET.parse(self.root/(stem+".svg"))
        labels=[node.text for node in svg.findall(".//{*}text")]
        fonts=self.run(stem+"-fonts",["pdffonts",pdf]).splitlines()[2:]
        text=self.run(stem+"-text",["pdftotext",pdf,"-"])
        self.compare(tag,stem+" title",svg.findtext("{*}title"),title)
        self.compare(tag,stem+" axis labels",all(s in labels for s in (title,x,y)),True)
        self.compare(tag,stem+" PDF labels",all(s in text.splitlines() for s in (title,x,y)),True)
        self.compare(tag,stem+" embedded unicode",bool(fonts) and
                     all(line.split()[-5:-2]==["yes"]*3 for line in fonts),True)
        self.compare(tag,stem+" PDF words",Counter(text.split())==Counter(" ".join(labels).split()),True)
        return text
    def joint_chains(self,log):
        grid=self.run("jar-correlation",[self.jdk/"javap","-classpath",self.tracer,"-p","-c","dr.app.gui.chart.CorrelationPlot"])
        self.compare("jar-correlation","uses release covariance","dr/stats/DiscreteStatistics.covariance" in grid,True)
        for tag,files,columns in [("matrix",[log],["theta","beta","rootHeight"]),
                                   ("across-matrix",[log,log],["theta","beta"])]:
            dest=self.root/(tag+".tsv")
            flags=["--burnin-states","0","--panel","joint","--panel-data",dest,"--show-points","--pdf",self.root/(tag+".pdf")]
            for c in columns:flags+=["--column",c]
            self.rust(tag,"tracer",files,*flags)
            with dest.open() as src:
                values=list(csv.DictReader(src,delimiter="\t"))
            with (self.root/"ui"/(tag+"-plots.tsv")).open() as src:
                plots=list(csv.DictReader(src,delimiter="\t"))
            # Multi-file Tracer keeps a stale leading copy of the first matrix.
            # Compare the final complete grid by label, not HashMap iteration order.
            width=len(columns)*len(files)
            self.compare(tag,"rendered objects",len(plots),sum((k*len(columns))**2 for k in range(1,len(files)+1)),True)
            complete=plots[-width**2:]
            labels=[p["name"] for p in complete[:width]]
            if len(files)>1:
                labels=[str(int(n[0])+1)+" · "+n[2:] for n in labels]
            self.compare(tag,"cells",len(values),len(complete),True)
            for i,ref in enumerate(complete):
                x,y=labels[int(float(ref["x"]))],labels[int(float(ref["y"]))]
                row=next(v for v in values if v["x_label"]==x and v["y_label"]==y)
                self.compare(f"{tag}.{i}","count",int(row["count"]),int(ref["count"]),True)
                self.compare(f"{tag}.{i}","correlation",float(row["weight"]),float(ref["weight"]))
        result=self.rust("across","tracer",[log,log],"--column","theta","--burnin-states","0","--panel","joint","--full-points","--combined")
        with (self.root/"ui/across-2.tsv").open() as f:
            ref=list(csv.reader(f,delimiter="\t"))[1:]
        preview=result[0]["preview"][0]["points"]
        self.compare("across","paired states",len(preview),len(ref),True)
        for i,(row,pair) in enumerate(zip(preview,ref)):
            for k in range(2):
                self.compare(f"across.{i}",str(k),row[k],float(pair[k]))
        with (self.root/"ui/combined.tsv").open() as f:
            ref=next(csv.DictReader(f,delimiter="\t"))
        self.compare("across","combined draws",result[-1]["count"],int(ref["count"]),True)
        for k in KEYS:
            key=k.replace(".0","_low").replace(".1","_high")
            self.compare("across.combined",k,select(result[-1],k),float(ref[key]))
    def execute(self):
        self.run("compile-x",[self.jdk/"javac","-d",self.classes,"-cp",os.pathsep.join(map(str,[self.x,*self.fx])),"tools/trace_Probe.java"])
        self.run("compile-ui",[self.jdk/"javac","-d",self.classes,"-cp",self.tracer,"tools/trace_Tracer.java"])
        groups=make_logs(self.root)
        self.api()
        self.cli()
        self.aliases()
        self.posterior(groups)
        self.gui()
        self.entrypoints()
        self.panels()
    def save(self):
        write_tsv(self.root/"commands.tsv",["case","command","exit","stdout_sha256","stderr_sha256"],self.cmds)
        write_tsv(self.root/"differences.tsv",["case","field","sophy","reference","absolute_error","threshold","status"],self.diffs)
        summary={"jars":self.jars,"seed":SEED,"posterior":"1.8.1","commands":len(self.cmds),"compared":len(self.diffs),
             "failed":len(self.failures),"worst_absolute_error":max((row[4] or 0 for row in self.diffs),default=None),
             "first_differences":self.failures[:12],"observations":self.observations,
             "inputs":{str(p):digest(p) for p in sorted([*(self.root.glob("*.log")),*(FIX.glob("stats*.log"))])}}
        (self.root/"summary.json").write_text(json.dumps(summary,indent=2,ensure_ascii=False)+"\n")
        print("Trace reference comparisons:",len(self.diffs),"failed:",len(self.failures),"evidence:",self.root)
        for item in self.failures[:8]: print(item)
if __name__=="__main__":
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs",type=P,default=P("references"))
    parser.add_argument("--exe",type=P,default=P("target/release/sophy"))
    parser.add_argument("--output",type=P,default=P("reports")/datetime.now(timezone.utc).strftime("trace-%Y%m%dT%H%M%S"))
    checker=Check(parser.parse_args())
    try: checker.execute()
    finally:checker.save()
    sys.exit(int(bool(checker.failures)))
