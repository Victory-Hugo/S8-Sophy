"""Synthetic and frozen input plans for the TreeAnnotator differential runner."""
from dataclasses import dataclass, field
from pathlib import Path
import math
import re


@dataclass
class Case:
    id: str
    upstream: list[str]
    options: list[str]
    input: Path
    gui: bool = False
    kind: str = "tree"
    extra: list[Path] = field(default_factory=list)
    note: str = ""


def nexus(rows, labels="ABCD"):
    taxa = "\n".join(labels)
    translation = ",\n".join(f"{i} {v}" for i, v in enumerate(labels, 1))
    head = (f"#NEXUS\n\nBegin taxa;\nDimensions ntax={len(labels)};\nTaxlabels\n{taxa}\n;\nEnd;\n"
            f"Begin trees;\nTranslate\n{translation}\n;\n")
    return head + "".join(f"tree STATE_{1000*i} = [&R] {row};\n" for i, row in enumerate(rows)) + "End;\n"


def fixtures(folder):
    folder.mkdir(parents=True)
    original = Path("tests/fixtures/inputs/all.trees")
    source = original.read_text()
    rows = re.findall(r"(?m)^tree\s+STATE_\d+\s*=\s*\[&R\]\s*(.*);", source)
    if len(rows) != 5:
        raise ValueError("expected the five frozen posterior trees")
    result = {"fixture": original}

    def put(name, body, labels="ABCD"):
        path = folder/(name+".trees")
        path.write_text(nexus(body,labels))
        result[name] = path

    put("canonical", rows)
    put("tie", [rows[0], rows[2]])
    put("reverse", [rows[2], rows[0]])
    # P(AB)=.56, P(ABC)=.34 vs P(AC)=P(ACD)=.44. The second
    # candidate wins by product, the first by sum and strict majority.
    different = (["(((1:1,2:1):2,3:3):2,4:5)"]*17
                 + ["(((1:1,2:1):2,4:3):2,3:5)"]*6
                 + ["((1:1,2:1):4,(3:1,4:1):4)"]*5
                 + ["(((1:1,3:1):2,4:3):2,2:5)"]*22)
    put("different", different)
    put("different-reverse", reversed(different))
    # Neither AB nor DE exceeds half on its own. The two unique optimal
    # direct child splits are never present in the same input tree.
    put("recombine", [
        "(((1:1,2:1):2,3:3):2,((4:1,6:1):2,5:3):2)",
        "(((1:1,2:1):2,3:3):2,((5:1,6:1):2,4:3):2)",
        "(((1:1,3:1):2,2:3):2,((4:1,5:1):2,6:3):2)",
        "(((2:1,3:1):2,1:3):2,((4:1,5:1):2,6:3):2)",
    ], "ABCDEF")
    put("target", ["((1:3,4:3):2,(2:2,3:2):3)"])
    put("reference", [rows[2]])
    put("count", rows*4)
    put("sa", ["((1:0,2:1):4,(3:2,4:2):3)", "((1:0,2:3):2,(3:2,4:2):3)"])
    put("sa-mix", ["((1:0,2:1):4,(3:2,4:2):3)", "((1:1,2:0):4,(3:2,4:2):3)",
                   "((1:0,2:3):2,(3:2,4:2):3)"])
    put("traits", [
        f'((1[&s="{s}",b={b},i={i}]:{h},2:{h})[&rate={rate},dis="{label}",vec={{{h}.0,2.1}},bool={b}]:{5-h},(3:2,4:2):3)'
        for h, (s, b, i, rate, label) in enumerate([
            ("x","true",1,0.5,"A"), ("y","false",2,1.5,"B"), ("y","true",2,-2.2,"B")
        ], 1)])
    put("two-d", [
        "((1:1,2:1)[&loc={%.12f,%.12f}]:4,(3:2,4:2):3)"
        % ((-3 if i%2 else 3) + 0.3*math.sin(0.72*i),
           (-2 if i%2 else 2) + 0.45*math.cos(1.11*i))
        for i in range(120)])
    for n in [9,10,11,99,100,101,199,200,201]:
        put(f"n{n}", [
            f"((1:{i},2:{i}):{500-i},(3:2,4:2):498)"
            for i in range(1, n+1)])
    put("heterochronous", [
        "((1:1,2:2):3,(3:3,4:4):1)", "((2:3,1:2):3,(4:4,3:3):2)"])
    put("negative", ["((1:9,2:9):1,(3:1,4:1):9)", "((1:1,3:1):1,(2:1,4:1):1)"])
    put("missing", ["((1:1,2:1)[&v=1.25]:4,(3:2,4:2):3)", rows[1], rows[3]])
    put("tiny", ["((1:1,2:1):4,(3:2,4:2):3)",
                  "((1:1.000000001,2:1.000000001):3.999999999,(3:2,4:2):3)"])
    put("invalid-state", rows[:2])
    return result


def case_list(files, refs):
    cases = []

    def add(key, original=(), rust=(), data="canonical", *, extra=(), kind="tree", note="", gui=False):
        def args(v):
            return v.split() if isinstance(v,str) else [str(s) for s in v]
        cases.append(Case(key, args(original), args(rust), files[data], gui, kind, list(extra), note))

    t = files["target"]
    ref = files["reference"]
    add("X-DEFAULT")
    add("X-HELP", "-help", "--help", kind="help")
    add("X-HIPSTR", "-type hipstr", "--topology hipstr")
    add("X-MRHIPSTR", "-type mrhipstr", "--topology mrhipstr")
    add("X-MCC", "-type mcc -heights mean", "--topology mcc --heights mean", "fixture")
    for key, data in [("TIE","tie"), ("REVERSE","reverse"), ("MEDIAN","canonical"),
                      ("HETERO","heterochronous"), ("NEGATIVE","negative"), ("TINY","tiny")]:
        mode = "median" if key == "MEDIAN" else "mean"
        add("X-"+key, f"-t mcc -nh {mode}", f"--topology mcc --heights {mode}", data)
    for method in ("mcc", "hipstr", "mrhipstr"):
        for suffix in ("", "-reverse"):
            add(f"X-{method.upper()}-OPT{suffix.upper()}", f"-type {method}", f"--topology {method}",
                "different"+suffix)
        if method!="mcc":
            for key,data in [("TIE","tie"), ("REVERSE","reverse")]:
                add(f"X-{method.upper()}-{key}", f"-type {method}", f"--topology {method}", data,
                    kind="split-tie", note="X resolves equal split scores using a randomly fingerprinted HashSet.")
            add(f"X-{method.upper()}-NOVEL", f"-type {method}", f"--topology {method}", "recombine")
    add("X-CA", "-type mcc -heights ca", "--topology mcc --heights ca")
    add("X-CA-ALIAS", "-t mcc -ca", "--topology mcc --heights ca")
    add("X-BURN-STATES", "-type mcc -burnin 2000", "--topology mcc --burnin-states 2000")
    add("X-BURN-TREES", "-type mcc -burninTrees 2", "--topology mcc --burnin-trees 2")
    add("X-BURN-BOTH-TREES","-type mcc -b 1000 -bt 3","--topology mcc --burnin-states 1000 --burnin-trees 3")
    add("X-BURN-BOTH-STATES","-type mcc -b 3000 -bt 1","--topology mcc --burnin-states 3000 --burnin-trees 1")
    add("X-LIMIT-COUNT-ZERO","-t mcc -lc 0","--topology mcc --limit-count 0","traits")
    add("X-LIMIT-FREQUENCY", "-t mcc -lf 0.7", "--topology mcc --limit-frequency 0.7")
    add("X-LIMIT-COUNT", "-t mcc -lc 4", "--topology mcc --limit-count 4")
    add("X-HPD-CLI", "-type mcc -hpdIntervals 0.5,0.95,0.99", "--topology mcc --hpd-intervals 0.95",
        "n11", note="CLI reads a different option key and retains only 0.95. GUI cases verify multiple levels.")
    add("X-HPD-LIMIT", "-t mcc -hl 3", "--topology mcc --hpd-limit 3")
    for n in [9,10,11,99,100,101,199,200,201]:
        add(f"X-N{n}", "-t mcc -k", "--topology mcc --kde", f"n{n}")
    add("X-KDE-COUNT", "-t mcc -kc 3", "--topology mcc --kde-count 3", "n9")
    add("X-KDE-LIMIT", "-t mcc -kl 500", "--topology mcc --kde-limit 500", "n100")
    add("X-2D", "-t mcc -hpd2D 0.80", "--topology mcc --hpd2d 0.80", "two-d")
    add("X-2D-MULTI", "-t mcc -hpd2D 0.50,0.80", "--topology mcc --hpd2d 0.50,0.80", "two-d")
    add("X-2D-DEFAULT", "-t mcc", "--topology mcc", "two-d")
    add("X-THREADS", "-t mcc -nt 2", "--topology mcc --threads 2", "count")
    add("X-HEADER", "-t mcc -nx", "--topology mcc --nexus-header")
    add("X-REFERENCE", ["-t","mcc","-rt",ref], ["--topology","mcc","--reference",ref], extra=[ref])
    add("X-METRICS", "-t mcc -tm @metrics", "--topology mcc --metrics @metrics", "fixture")
    add("X-CREDIBILITY", "-type mcc", "--topology mcc --clade-report @report")
    add("X-TRAITS", "-type mcc", "--topology mcc", "traits")
    add("X-MISSING", "-type mcc", "--topology mcc", "missing")
    add("X-TARGET", ["-tt",t], ["--target",t], extra=[t])
    add("X-TARGET-CA", ["-target",t,"-heights","ca"], ["--target",t,"--heights","ca"], extra=[t])
    add("X-DISABLED", "-ccd0", "--topology CCD0", kind="reject")
    add("X-DISABLED-MIN", "-minCount 1", "--min-count 1", kind="reject")
    add("X-DISABLED-ESS", "-ess", "--ess", kind="reject")
    add("X-DISABLED-KDE", "-kdeIntervals 0.95", "--kde-intervals 0.95", kind="reject")
    add("X-DISABLED-FORCE", "-type mcc -forceDiscrete", "--topology mcc --force-discrete", "traits",kind="inactive")
    add("X-LEGACY-LIMIT", "-type mcc -limit 0.7", "--topology mcc --limit-frequency 0.7",kind="inactive")
    add("X-HELP-TF", ["-tf",t], ["--target",t],extra=[t],kind="inactive")
    add("X-HEIGHT-MRCA", "-type mcc -heights mrca", "--topology mcc --heights mrca",kind="inactive")
    add("X-MRC", "-type mrc", "--topology mrc", kind="reject")
    add("X-STDOUT", "-type mcc", "--topology mcc", kind="stdout")

    add("FX-DEFAULT", data="count")
    add("FX-HELP","-help","--help",kind="help")
    add("FX-MCC", "-topology MCC -height mean -burnin 0", "--topology mcc --heights mean --burnin-percent 0", "fixture")
    add("FX-MSCC", "-topology MSCC -height median", "--topology mscc --heights median")
    for method in ("mcc","mscc"):
        for suffix in ("", "-reverse"):
            add(f"FX-{method.upper()}-OPT{suffix.upper()}", f"-topology {method.upper()} -burnin 0 -height mean",
                f"--topology {method} --burnin-percent 0 --heights mean", "different"+suffix)
    for key, data in [("TIE","tie"),("REVERSE","reverse")]:
        add("FX-MSCC-"+key,"-topology MSCC -height mean","--topology mscc --heights mean",data)
    add("FX-TARGET", ["-topology","target","-target",t,"-height","mean"], ["--target",t,"--heights","mean"], extra=[t])
    for key, data in [("TIE","tie"), ("REVERSE","reverse"), ("HETERO","heterochronous"),
                      ("NEGATIVE","negative"), ("TINY","tiny")]:
        add("FX-"+key, "-height mean", "--heights mean", data)
    add("FX-CA", "-height CA", "--heights ca")
    add("FX-KEEP", "-height keep", "--heights keep")
    add("FX-BURN", "-burnin 41", "--burnin-percent 41", "count")
    add("FX-BURN-INVALID", "-burnin 100", "--burnin-percent 100", kind="reject")
    add("FX-LIMIT", "-limit 0.7", "--limit-frequency 0.7")
    add("FX-DISCRETE", "-forceDiscrete true -height mean", "--force-discrete --heights mean", "traits")
    add("FX-TRAITS", "-height mean", "--heights mean", "traits")
    add("FX-MISSING", "-height mean", "--heights mean", "missing")
    add("FX-LOW", "-lowMem true", "--low-memory")
    add("FX-LOW-SHORT", "-lowMem true", "--low-memory", "fixture",
        note="The FX low-memory reader may reject a one-line Translate statement.")
    add("FX-2D", "-hpd2D 0.80", "--hpd2d 0.80", "two-d")
    add("FX-2D-INVALID", "-hpd2D 1", "--hpd2d 1", "two-d", kind="reject")
    add("FX-NO2D", "-nohpd2D true", "--no-hpd2d", "two-d")
    add("FX-SA", "-height mean", "--heights mean", "sa")
    add("FX-SA-CA", "-height CA", "--heights ca", "sa", kind="reject")
    add("FX-NOSA", "-noSA true", "--no-sa", "sa")
    add("FX-SA-MIX", "-height mean", "--heights mean", "sa-mix")
    add("FX-NOSA-MIX", "-noSA true -height mean", "--no-sa --heights mean", "sa-mix")
    add("FX-DESCRIPTION", ["-topology","Maximum sum of clade credibilities","-height","Median heights"],
        ["--topology","Maximum sum of clade credibilities","--heights","Median heights"])
    add("FX-DESCRIPTION-MCC", ["-topology","Maximum clade credibility tree","-height","Mean heights"],
        ["--topology","Maximum clade credibility tree","--heights","Mean heights"])
    add("FX-DESCRIPTION-TARGET", ["-topology","User target tree","-target",t,"-height","Keep target heights"],
        ["--topology","User target tree","--target",t,"--heights","Keep target heights"],extra=[t])
    add("FX-DESCRIPTION-CA", ["-height","Common Ancestor heights"],["--heights","Common Ancestor heights"])
    add("FX-UNKNOWN", "-topology CCD1", "--topology CCD1", kind="reject")
    version = refs/"beast2-app/version.xml"
    add("FX-VERSION", ["-version_file",version,"-file"], ["--version-file",version], extra=[version])
    add("FX-STDOUT", "-file", [], kind="stdout")

    add("X-GUI-DEFAULT","drop=true","--topology hipstr --heights mean",gui=True)
    add("X-GUI-TREES","topology=mrhipstr height=median hpd=1 burn=2 trees=true limit=0.3",
        "--topology mrhipstr --heights median --hpd-intervals 0.95,0.99 --burnin-samples 2 --limit-frequency 0.3", "count",gui=True)
    add("X-GUI-CA","topology=mcc height=ca","--topology mcc --heights ca", "target",gui=True)
    add("X-GUI-KDE","topology=mcc height=ca hpd=2 burn=1000 kde=true",
        "--topology mcc --heights ca --hpd-intervals 0.5,0.95,0.99 --kde-count 200 --kde-limit 100 --burnin-states 1000", "n201",gui=True)
    add("X-GUI-TARGET",["topology=target",f"target={t}"],["--target",t],extra=[t],gui=True)
    add("X-GUI-MAJORITY","topology=majority","--topology majority",gui=True)
    add("X-GUI-HALF","topology=majority seed=1","--topology majority","tie",gui=True)
    add("X-GUI-EMPTY-TARGET","empty=true topology=target",[],kind="empty",gui=True)
    add("X-GUI-EMPTY-OUTPUT","nooutput=true",[],kind="empty",gui=True)
    add("X-GUI-EMPTY","empty=true",[],kind="empty",gui=True)
    add("X-GUI-QUIT","quit=true",[],kind="quit",gui=True)
    add("FX-GUI-DEFAULT",[],[], "count",gui=True)
    add("FX-GUI-MSCC","topology=mscc height=median burn=20 limit=0.3 low=true pick=true",
        "--topology mscc --heights median --burnin-percent 20 --limit-frequency 0.3 --low-memory", "count",gui=True)
    add("FX-GUI-MEAN","height=mean","--heights mean",gui=True)
    add("FX-GUI-TARGET",["topology=target","height=keep",f"target={t}","pick=true"],["--target",t,"--heights","keep"],extra=[t],gui=True)
    add("FX-GUI-NEGATIVE","burn=-2","--burnin-percent 0","count",gui=True)
    add("FX-GUI-MALFORMED","burn=bad limit=bad","--burnin-percent 10 --limit-frequency 0","count",gui=True)
    add("FX-GUI-INVALID","burn=100","--burnin-percent 100",kind="reject",gui=True)
    add("FX-GUI-QUIT","quit=true",[],kind="quit",gui=True)
    return cases
