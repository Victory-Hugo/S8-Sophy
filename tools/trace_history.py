#!/usr/bin/env python3
"""Generate nonbiological test histories, run unchanged release and compare every grid cell."""
import argparse
import csv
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
          "skyride skygrid lineages time-density").split()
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
    cmd = [exe,"demography","--compat",compat,"--burnin-states","0","--model",model.split("-")[0] if model.startswith("skyline") else model,"--root-height","rootHeight"]
    if model in MODELS[:16]:
        cmd+=["--map", MAPPING]
    if model in MODELS[:20]+["time-density"]:
        cmd+=["--time-range","0..8"]
    if model.startswith("skyline") or model in ("skyride","lineages"):
        cmd+=["--trees",trees]
    if model.startswith("skyline-"):
        cmd+=["--populations","linearPop","--change","exponential" if model.endswith("exponential") else "linear"]
    if model=="skyline-rate":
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
            ok=math.isnan(x) and math.isnan(y) or math.isclose(x,y,abs_tol=1e-10,rel_tol=1e-9)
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
        with (out/(key+".out")).open("xb") as stdout, (out/(key+".err")).open("xb") as stderr:
            subprocess.run(cmd,stdout=stdout,stderr=stderr,timeout=180,check=True)
    invoke([jdk/"javac","-cp",release,"-d",classes,"tools/trace_Tracer.java","tools/trace_History.java"],"compile")
    invoke(["xvfb-run","-a",jdk/"java",f"-Djava.util.prefs.userRoot={out}/prefs","-cp",f"{release}:{classes}",
            "tracer.application.HistoryDriver",log,trees,out/"release"],"gui")
    differences=[]
    for model in MODELS:
        for compat in ("tracer","sophy"):
            key=compat+"-"+model
            cmd=command(args.exe,log,trees,model,compat)
            if args.plots:
                cmd += ["--pdf",out/(key+".pdf"),"--panel-data",out/(key+".tsv")]
            invoke(cmd,key)
            data=json.loads((out/(key+".out")).read_text())[0]["points"]
            if compat=="tracer":
                differences.extend(compare(model,data,out/"release"/(model+".tsv")))
    with (out/"comparisons.tsv").open("x") as dest:
        tsv=csv.writer(dest,delimiter="\t",lineterminator="\n")
        tsv.writerow(["model","bin","field","reference","actual","absolute_error","pass"])
        tsv.writerows(differences)
    failed=sum(not row[-1] for row in differences)
    print(f"{len(MODELS)} profiles, {len(differences)} comparisons, {failed} mismatches")
    if failed:raise SystemExit(1)

if __name__=="__main__":
    main()
