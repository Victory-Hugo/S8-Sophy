"""Frozen LogCombiner cases. Only synthetic data and handoff fixtures."""
from dataclasses import dataclass

@dataclass(frozen=True)
class Case:
    tag: str
    source: str
    upstream: str
    sophy: str
    inputs: tuple[str, ...]
    expect: str = "exact"
    gui: str = ""
    @property
    def code(self):return self.source + "-" + self.tag

CASES = []
def case(source, tag, upstream="", sophy="", inputs=("source.log",), expect="exact", gui=""):
    CASES.append(Case(tag, source, upstream, sophy, inputs, expect, gui))

BOTH = ("burn15.log", "burn100.log")
TREES = ("source.trees",)
for name in ("X","FX"):
    x=name=="X"
    case(name,"default")
    case(name,"pair",inputs=BOTH)
    case(name,"single",inputs=("single.log",))
    case(name,"renumber","-renumber","--renumber")
    case(name,"resample","-resample 2000","--resample 2000")
    case(name,"resample-unit","-resample 2000 -renumber","--resample 2000 --renumber")
    case(name,"decimal","-decimal","--decimal")
    case(name,"tree","-trees" if x else "","--trees",TREES)
    case(name,"tree-decimal","-trees -decimal" if x else "-decimal","--trees --decimal",TREES)
    case(name,"tree-resample",("-trees " if x else "")+"-resample 2000 -renumber",
         "--trees --resample 2000 --renumber",TREES)
    case(name,"paired-tree",("-trees -burninPercent" if x else "-b")+" 10 -renumber",
         "--trees --burnin-percent 10 --renumber",("all.trees","all.trees"))
    case(name,"translate",("-trees " if x else "")+"-renumber",
         "--trees --renumber",("part1.trees","part2.trees"),"translate-defect")
    case(name,"discard-all","-burninPercent 100" if x else "-b 100","--burnin-percent 100",
         ("burn15.log",),"empty")
    case(name,"empty-input",inputs=("empty.log",),expect="empty")
    case(name,"mismatch",inputs=("burn15.log","source.log"),expect="incompatible")
    case(name,"missing",inputs=("missing.log",),expect="incompatible")
    case(name,"repeat",inputs=("repeat.log",),expect="incompatible")
    case(name,"help","-help","--help",(),"help")
    case(name,"short-help","-h","--help",(),"help")
    case(name,"per-file","-burninPercent 10" if x else "-b 10","--burnin-percent 10",BOTH)
    for n in (15,100,10005):
        case(name,"percent"+str(n),"-burninPercent 10" if x else "-b 10",
             "--burnin-percent 10",("burn"+str(n)+".log",))
    case(name,"dialog-drop","",("--chain-burnin 1:states:0" if x else
         "--chain-burnin 1:percent:10 --decimal --fx-gui-renumber"),("burn15.log",),gui="drop")
    case(name,"dialog-cancel",inputs=(),gui="quit",expect="cancel")
    case(name,"dialog-tree","",("--trees --burnin-samples 0 --decimal --resample 2000 "+
         ("--renumber" if x else "--fx-gui-renumber")),TREES,gui="tree")

for flag,tag,opt in [
    ("-b 1500","alias-b","--burnin-states 1500"),
    ("-burnin 1500","states","--burnin-states 1500"),
    ("-bt 3","alias-bt","--burnin-samples 3"),
    ("-burninTrees 2","samples","--burnin-samples 2"),
    ("-bp 10","alias-bp","--x-burnin-percent 10"),
    ("-burninPercent 14.5","fractional","--x-burnin-percent 14.5"),
    ("-d","alias-d","--decimal"),("-n","alias-n","--renumber"),
    ("-r 2000","alias-r","--resample 2000"),
    ("-s 2","alias-s","--scale 2"),("-scale 2","scale","--scale 2"),
    ("-scale 2 -decimal","scale-decimal","--scale 2 --decimal"),
]:
    case("X",tag,flag,opt)
for flag,tag,opt in [
    ("-t","alias-t","--trees"),("-trees -scale 2","tree-scale","--trees --scale 2"),
    ("-trees -strip","strip","--trees --strip"),
    ("-trees -strip -decimal","strip-decimal","--trees --strip --decimal"),
    ("-trees -burninTrees 1","tree-samples","--trees --burnin-samples 1"),
    ("-trees -burnin 1200","tree-states","--trees --burnin-states 1200"),
]:
    case("X",tag,flag,opt,TREES)
case("X","resample-invalid","-resample 1200","--resample 1200",expect="incompatible")
case("X","burnin-conflict","-burnin 1000 -bt 2","--burnin-states 1000 --burnin-samples 2",expect="conflict")
case("X","burnin-negative","-burninPercent -1","--x-burnin-percent -1",expect="conflict")
case("X","dialog-states","","--chain-burnin 1:states:1000 --chain-burnin 2:states:2000 --resample 2000 --renumber --decimal",BOTH,gui="states")
case("X","dialog-samples","","--chain-burnin 1:samples:1 --chain-burnin 2:samples:2",BOTH,gui="samples")
case("X","dialog-percent","","--chain-burnin 1:percent:10 --chain-burnin 2:percent:20",BOTH,gui="percent")
for flag,tag,opt in [
    ("-b 20","alias-b","--burnin-percent 20"),
    ("-burnin 20","burnin","--burnin-percent 20"),
    ("--burnin 20","double-burnin","--burnin-percent 20"),
    ("-includeEvery 2","every","--include-every 2"),
    ("-includeEvery 2 -renumber","every-unit","--include-every 2 --renumber"),
    ("-resample 1200","nonmultiple","--resample 1200"),
]:
    case("FX",tag,flag,opt)
case("FX","many-log",inputs=BOTH,expect="single-log-flag")
case("FX","stdout",inputs=("burn15.log",),expect="stdout")
case("FX","pipe",inputs=("burn15.log",),expect="pipe")
case("FX","tree-every","-includeEvery 2","--trees --include-every 2",TREES)
case("FX","particles","-n 2","--particles 2",BOTH,expect="particle")
case("FX","particle-missing","-n 3","--particles 3",BOTH,expect="missing-particle")
case("FX","burnin-negative","-b -1","--burnin-percent -1",expect="conflict")
case("FX","frequency-conflict","-includeEvery 3 -resample 1000","--include-every 3 --resample 1000",expect="conflict")
case("FX","double-help","--help","--help",(),"help")
for mode,options in [
    ("frequency","--decimal --fx-gui-renumber --resample 2000"),
    ("every","--include-every 2"),
    ("plain","--decimal --fx-gui-renumber"),
]:
    case("FX","dialog-"+mode,"","--chain-burnin 1:percent:10 --chain-burnin 2:percent:20 "+options,BOTH,gui=mode)
case("FX","particles-ignored","-n 2","--particles 2")
for m in ("X","FX"):
    case(m,"over100","-burninPercent 101" if m=="X" else "-b 101","--burnin-percent 101",expect="conflict")
    case(m,"unknown","-notAnOption","--notAnOption",expect="conflict")
    case(m,"burn-zero","-burnin 0" if m=="X" else "-b 0","--burnin-percent 0",BOTH)
    case(m,"zero-interval","-resample 0","--resample 0",expect="incompatible")
    case(m,"tree-single","-trees" if m=="X" else "","--trees",("one.trees",))
    case(m,"tree-empty","-trees -burninPercent 100" if m=="X" else "-b 100",
         "--trees --burnin-percent 100",TREES,expect="empty")
for m in ("X","FX"):
    case(m,"per-file-round","-burninPercent 10" if m=="X" else "-b 10",
         "--burnin-percent 10",("burn15.log","other15.log"))
    case(m,"single-pair",inputs=("single.log","single.log"),expect="incompatible")
case("X","unsafe-exponent","-scale 2","--scale 2",("exponent.log",),expect="incompatible")
case("X","scale-zero","-scale 0","--scale 0",expect="incompatible")
case("FX","every-zero","-includeEvery 0","--include-every 0",expect="incompatible")
# Include decimal ties, power-of-two boundaries, the signed-long switch,
# decimal carry and the smallest positive subnormal after scaling.
PRECISION = (
    "0.0", "-0.0", "1.2345678901235", "1.2345678901245",
    "9.881312916824930884E-324", "7.000000000000000001E-7",
    "2.700582186213237989E8", "6.021397220704590744E15",
    "6.405001653939598219E16", "3.817910368181116403E17",
    "1.2345678901234567E20", "5.902958103587056517E20",
    "1.0E23", "3.4628620480328935E25",
    "8.1899424413723382E25", "-1.0E100",
)
for source,tag,original,sophy in [
    ("X", "precision", "-decimal", "--decimal"),
    ("FX", "precision", "-b 0 -decimal", "--burnin-percent 0 --decimal"),
    ("X", "precision-scale", "-scale 3", "--scale 3"),
    ("X", "precision-both", "-scale 3 -decimal", "--scale 3 --decimal"),
]:
    case(source,tag,original,sophy,("precision.log",))
assert len({c.code for c in CASES})==len(CASES)
