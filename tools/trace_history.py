#!/usr/bin/env python3
"""Generate nonbiological test histories, run unchanged release and compare every grid cell."""
import argparse
import csv
import hashlib
import json
import math
import pathlib
import shlex
import subprocess

P = pathlib.Path
MODELS = ("constant exponential exponential-doubling logistic logistic-doubling expansion expansion-doubling "
          "constant-exponential constant-logistic constant-exponential-constant-size "
          "constant-exponential-constant-rate exponential-exponential exponential-logistic "
          "boom-bust two-epoch three-epoch skyline skyline-linear skyline-rate skyline-exponential "
          "skyline-exponential-rate skyride skygrid lineages time-density root-lower root-median root-mean "
          "root-upper root-fixed root-fixed-calendar root-fixed-calendar-manual root-fixed-manual root-fixed-offset").split()
MAPPING = ("n0=n0,proportion=proportion,rate=rate,doubling=doubling,shape=shape,spike=spike,"
           "spike-time=spikeTime,transition=transition,logistic-rate=logisticRate,n2=n2,"
           "rate2=rate2,ancestral=ancestral,duration=duration,ancestral-rate=ancestralRate,"
           "rate3=rate3,transition2=transition2")
HEADER = ("state n0 proportion rate doubling shape spike spikeTime transition logisticRate n2 rate2 "
          "ancestral duration ancestralRate rate3 transition2 rootHeight bPopSizes1 bPopSizes2 "
          "linearPop1 linearPop2 linearPop3 bGroupSizes1 bGroupSizes2 "
          "skyride.logPopSize1 skyride.logPopSize2 skyride.logPopSize3 "
          "skygrid.logPopSize1 skygrid.logPopSize2 skygrid.logPopSize3 skygrid.cutOff").split()

def fixtures(log, trees):
    with log.open("x") as out, trees.open("x") as tree:
        out.write("\t".join(HEADER)+"\n")
        tree.write("#NEXUS\nBegin trees;\n")
        for i in range(40):
            state = i*1000
            rate = .35+.001*i
            root = 8.25+.025*i
            pop = [12.+i/5, 17.+i*0.4, 8.+i*.5]
            if i == 39:
                pop[1] *= 37
            logpop = list(map(math.log,pop))
            vals = [state, 30.0+i*.2, .22+i*.001,rate,math.log(2.)/rate,3.3+i*.004,2.4+i*.01,
                    1.7+i*.003,2.+i*.004,.26+i*.001,.04+i*.0002,.06+i*.00001,5.+i*.1,2.9+i*.012,
                    .070+i*.0001,.09+i*.001,5.4+i*.008,root,*pop[:2],*pop,1.,2.,*logpop,*logpop,4.]
            assert len(vals)==len(HEADER)
            out.write("\t".join(map(str,vals))+"\n")
            a = 1.4+i*.003
            b = 3.1+i*.007
            tree.write(f"tree STATE_{state} = [&R] (((a:{a},b:{a}):{b-a},c:{b}):{root-b},d:{root});\n")
        tree.write("End;\n")

def command(exe, log, trees, model, compat="tracer"):
    name="exponential" if model.startswith("root-") else "skyline" if model.startswith("skyline") else model
    cmd = [exe,"demography","--compat",compat,"--burnin-states","0","--model",name,"--root-height","rootHeight"]
    if name in MODELS[:16]:
        cmd+=["--map", MAPPING]
    if model.startswith("root-"):
        cmd+=["--max-height","7.75" if "fixed" in model else model[5:],"--bins","21"]
        if "calendar" in model:
            cmd+=["--age-of-youngest","2025.5"]
        if "offset" in model:
            cmd+=["--age-of-youngest=-1.5"]
        if "manual" in model:
            cmd+=["--time-range","2016.5..2024" if "calendar" in model else "2..10"]
    elif model in MODELS[:16]+["time-density"] or model.startswith("skyline"):
        cmd+=["--time-range","0..8"]
    if model.startswith("skyline") or model in ("skyride","lineages"):
        cmd+=["--trees",trees]
    if model.startswith("skyline-"):
        cmd+=["--populations","linearPop","--change","exponential" if "exponential" in model else "linear"]
    if model in ("skyline-rate","skyline-exponential-rate"):
        cmd+=["--growth-rate"]
    if model=="time-density":
        cmd+=["--density-column","transition"]
    return [*cmd,log]

def compare(model,actual,reference):
    with reference.open() as src:
        rows=list(csv.DictReader(src,delimiter="\t"))
    yield [model,-1,"length",len(rows),len(actual),abs(len(rows)-len(actual)),len(rows)==len(actual)]
    for i,(a,b) in enumerate(zip(rows,actual)):
        for field,v in a.items():
            x=float(v)
            y=float(b[field]) if b[field] is not None else math.nan
            ok=math.isnan(x) and math.isnan(y) or abs(x-y)<=1e-10*max(1.,abs(x))
            yield [model,i,field,x,y,abs(x-y),ok]

def main():
    ap=argparse.ArgumentParser()
    ap.add_argument("--refs",type=P,default=P("references"))
    ap.add_argument("--exe",type=P,default=P("target/debug/sophy"))
    ap.add_argument("--output",type=P,required=True)
    ap.add_argument("--plots",action="store_true")
    args=ap.parse_args()
    out=args.output
    out.mkdir(parents=True,exist_ok=False)
    classes=out/"classes"
    classes.mkdir()
    log,trees=out/"history.log",out/"history.trees"
    fixtures(log,trees)
    release=args.refs/"releases/lib/tracer.jar"
    jdk=next(args.refs.glob("jdk-*/bin"))
    def invoke(cmd,key):
        cmd=list(map(str,cmd))
        with (out/"commands.txt").open("a") as f:
            print(shlex.join(cmd),file=f)
        with (out/"commands.jsonl").open("a") as stream:
            print(json.dumps({"case":key,"argv":cmd},ensure_ascii=False),file=stream)
        try:
            with (out/(key+".out")).open("xb") as stdout, (out/(key+".err")).open("xb") as stderr:
                subprocess.run(cmd,stdout=stdout,stderr=stderr,timeout=180,check=True)
        finally:
            for path in (out/(key+".out"),out/(key+".err")):
                text=path.read_bytes()
                private=text.replace(str(P.cwd()).encode(),b".").replace(str(P.home()).encode(),b"~")
                if private!=text:path.write_bytes(private)
    invoke([jdk/"javac","-cp",release,"-d",classes,"tools/trace_Tracer.java","tools/trace_History.java"],"compile")
    invoke(["xvfb-run","-a",jdk/"java",f"-Djava.util.prefs.userRoot={out}/prefs","-cp",f"{release}:{classes}",
            "tracer.application.HistoryDriver",log,trees,out/"release"],"gui")
    with (out/"release"/"analysis.tsv").open() as src:
        events=list(csv.DictReader(src,delimiter="\t"))
    release_dir=out/"release"
    def digest(path):
        return hashlib.sha256(path.read_bytes()).hexdigest()
    checks=[]
    def verify(case,actual,expected):
        checks.append((case,actual,expected,actual==expected))
    # The reference driver chooses column bindings only. Capture Tracer's
    # actual initial settings independently of the reconstruction results.
    skygrid = [e for e in events if e["phase"]=="skygrid.settings"]
    verify("skygrid.default-height",[e["name"] for e in skygrid
           if e["kind"]=="combo" and "Upper 95% HPD" in e["details"]],["Upper 95% HPD"])
    verify("skygrid.manual-range",[e["value"] for e in skygrid
           if e["kind"]=="button" and "manual range" in e["name"]],["false"])
    verify("skygrid.range-and-youngest",[(e["name"],e["enabled"]) for e in skygrid
           if e["kind"]=="text"],[("","false"),("","false"),("0.0","true")])
    for file in ("temporal-data.tsv","temporal-clipboard.tsv"):
        verify(file,digest(release_dir/file),digest(release_dir/"temporal.tsv"))
    verify("temporal-pdf",(release_dir/"temporal.pdf").read_bytes()[:5],b"%PDF-")
    verify("temporal.center",sum(e["kind"]=="invoke" and e["phase"]=="temporal.center" for e in events),2)
    verify("temporal.axes",sum(e["kind"]=="title" and e["phase"]=="temporal.axes" for e in events),1)
    verify("temporal.interval",sum(e["kind"]=="invoke" and e["phase"]=="temporal.interval" for e in events),1)
    verify("release EDT failures",(out/"gui.out").read_text().count('Exception in thread "AWT-'),0)
    differences=[]
    for model in MODELS:
        for action,expected in [("File/Export Raw Data...","false"),("File/Export PDF...","true"),("File/Export Data Table...","true")]:
            states=[e["enabled"] for e in events if e["phase"]==model+".window" and e["kind"]=="menu" and e["name"]==action]
            verify(model+" / "+action,states,[expected])
        for compat in ("tracer","sophy"):
            key=compat+"-"+model
            cmd=command(args.exe,log,trees,model,compat)
            if args.plots:
                cmd += ["--pdf",out/(key+".pdf"),"--panel-data",out/(key+".tsv")]
            invoke(cmd,key)
            data=json.loads((out/(key+".out")).read_text())[0]["points"]
            if args.plots:
                verify(key+" pdf",(out/(key+".pdf")).read_bytes()[:5],b"%PDF-")
                with (out/(key+".tsv")).open() as src:
                    table=list(csv.DictReader(src,delimiter="\t"))
                verify(key+" panel rows",len(table),len(data))
                for field in ("time","height","count","mean","median","lower","upper"):
                    valid=all(float(p[field])==v[field] if v[field] is not None else p[field]=="NA"
                              for p,v in zip(table,data))
                    verify(key+" panel "+field,valid,True)
            if compat=="tracer":
                differences.extend(compare(model,data,out/"release"/(model+".tsv")))
    with (out/"comparisons.tsv").open("x") as dest:
        tsv=csv.writer(dest,delimiter="\t",lineterminator="\n")
        tsv.writerow(["model","bin","field","reference","actual","absolute_error","pass"])
        tsv.writerows(differences)
    with (out/"checks.tsv").open("x") as dest:
        tsv=csv.writer(dest,delimiter="\t",lineterminator="\n")
        tsv.writerow(["case","actual","reference","pass"])
        tsv.writerows(checks)
    failed=sum(not row[-1] for row in differences)+sum(not row[-1] for row in checks)
    metadata={"profiles":MODELS,"comparisons":len(differences),"checks":len(checks),"failed":failed,
              "inputs":{p.name:digest(p) for p in (log,trees,release,args.exe)},
              "outputs":{str(p.relative_to(out)):digest(p) for p in sorted(out.rglob("*"))
                 if p.is_file() and p.suffix in {".tsv",".pdf",".out",".err",".txt",".jsonl"}}}
    (out/"summary.json").write_text(json.dumps(metadata,indent=2)+"\n")
    print(f"{len(MODELS)} profiles, {len(differences)} comparisons, {len(checks)} checks, {failed} mismatches")
    if failed:raise SystemExit(1)

if __name__=="__main__":
    main()
