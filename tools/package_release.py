#!/usr/bin/env python3
"""Create deterministic local archives from a pinned clean candidate and its receipts."""
import argparse
import gzip
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import re
import shutil
import subprocess as sp
import tarfile
import tempfile
import time
import zipfile

from check_release import snapshot
from measure import save, sha

ROOT=Path(__file__).resolve().parents[1]
OUT=Path("dist")
PROOF=Path("reports/evidence")
LINUX={"sophy":Path("target/release/sophy"),
       "sophy-desktop":Path("apps/desktop/src-tauri/target/release/sophy-desktop")}
WINDOWS=("sophy.exe","sophy-desktop.exe","WebView2Loader.dll")
PRIVATE=tuple({name.encode(encoding) for p in (ROOT, Path.home()) if str(p)!="/"
              for name in (str(p),str(p).replace("/", "\\"),str(p).replace("/", "\\\\"))
              for encoding in ("utf-8","utf-16le")})
EXCLUDE={".git",".sophy",".java",".userPrefs","__pycache__","node_modules","reference","references","target","datasets",
         ".local",".env",".venv","Sophy-UI-Kit","scratch","worktrees"}


def require(ok,what):
    if not ok:
        raise RuntimeError(what)


def read(path):
    return json.loads(path.read_bytes())


def files(path):
    for file in sorted(path.rglob("*")):
        require(not file.is_symlink(),"unexpected link inside "+str(path))
        if file.is_file():
            yield file


def check_path(name):
    parts=PurePosixPath(name).parts
    require(name and not name.startswith("/") and name=="/".join(parts)
            and ".." not in parts and not EXCLUDE.intersection(parts)
            and name.isprintable() and "\\" not in name and ":" not in name,
            "unsafe member in local archive")


def contains_path(p):
    tail=b""
    with p.open("rb") as stream:
        while chunk:=stream.read(1<<20):
            buf=tail+chunk
            if any(pattern in buf for pattern in PRIVATE):
                return True
            tail=buf[-max(map(len,PRIVATE)):]
    return False


def publish(tmp,dest):
    require(not dest.exists() and not dest.is_symlink(), "already packaged "+str(dest))
    os.link(tmp,dest)
    tmp.unlink()


def receipt(path):
    return dict(bytes=path.stat().st_size,sha256=sha(path))


def archive(folder, members, epoch, windows=False):
    """Explicit file members, normalized modes and timestamps, no filesystem owner data."""
    require(members,"empty delivery")
    dest=OUT/(folder+(".zip" if windows else ".tar.gz"))
    with tempfile.TemporaryDirectory(dir=OUT) as tmp:
        path=Path(tmp)/"package"
        manifest={}
        for name,src in sorted(members.items()):
            check_path(name)
            require(src.is_file() and not src.is_symlink(),"not a regular member "+name)
            require(not contains_path(src),"private build path detected in "+name)
            manifest[name]=receipt(src)
        if windows:
            with zipfile.ZipFile(path,"x",compression=zipfile.ZIP_DEFLATED,compresslevel=6) as z:
                for name,src in sorted(members.items()):
                    f=zipfile.ZipInfo(folder+"/"+name,time.gmtime(epoch)[:6])
                    f.compress_type=zipfile.ZIP_DEFLATED
                    f.external_attr=0o100644<<16
                    with src.open("rb") as s, z.open(f,"w") as d:
                        shutil.copyfileobj(s,d,1<<20)
            with zipfile.ZipFile(path,"r") as z:
                listing=((n,z.open(n)) for n in z.namelist())
                verify(listing,folder,manifest)
        else:
            with path.open("xb") as raw, gzip.GzipFile(filename="",fileobj=raw,mode="wb",mtime=epoch,
                    compresslevel=5) as gz, tarfile.open(fileobj=gz,mode="w|",format=tarfile.PAX_FORMAT) as tar:
                for name,src in sorted(members.items()):
                    info=tarfile.TarInfo(folder+"/"+name)
                    info.mode=0o755 if name.startswith("bin/") or src.stat().st_mode&0o111 else 0o644
                    info.mtime=epoch
                    info.size=manifest[name]["bytes"]
                    with src.open("rb") as s:
                        tar.addfile(info,s)
            with tarfile.open(path,"r|gz") as tar:
                def listing():
                    for entry in tar:
                        require(entry.isfile() and not (entry.uid or entry.gid or entry.uname or entry.gname),
                                "unexpected member or owner")
                        yield entry.name,tar.extractfile(entry)
                verify(listing(),folder,manifest)
        publish(path,dest)
    print(dest,len(manifest),"members",dest.stat().st_size,"bytes",flush=True)
    return dict(name=dest.name,files=len(manifest),**receipt(dest))


def verify(listing,folder,manifest):
    found=set()
    for key,stream in listing:
        name=key.removeprefix(folder+"/")
        require(key==folder+"/"+name and name not in found and name in manifest,"unexpected archive member")
        digest=hashlib.sha256()
        size=0
        with stream:
            while b:=stream.read(1<<20):
                digest.update(b)
                size+=len(b)
        require(manifest[name]==dict(bytes=size,sha256=digest.hexdigest()),"extraction mismatch "+name)
        found.add(name)
    require(found==set(manifest),"incomplete archive")


def tracked():
    data=sp.check_output(["git","ls-files","-z"])
    return {p:Path(p) for p in data.decode().split("\0") if p}


def license_files(platform):
    root=PROOF/("licenses-"+platform)
    summary=read(root/"summary.json")
    require(summary["status"]=="PASS" and not summary["issues"],"license inventory failed")
    package=root/"package"
    require((package/"THIRD-PARTY-NOTICES.txt").is_file(),"missing notices")
    return {p.relative_to(package).as_posix():p for p in files(package)}


def programs(head,epoch,windows):
    built=read(PROOF/"platform.json")
    require(built["status"]=="PASS" and built["desktop"],"missing full Linux build")
    require(all(built["artifacts"][k]["sha256"]==sha(p) for k,p in LINUX.items()),"changed release binary")
    require(not (PROOF/"delivery.json").exists(),"choose an unused build directory")
    source=tracked()
    # Include the original checksum manifest and untracked task sheets only.
    # The local handoff README contains private paths and stays in the protected kit.
    for p in [Path("KIT.sha256"),Path("TASKS.md"),Path("START.txt"),*Path("tasks").glob("0[0-7]-*.md")]:
        source[p.as_posix()]=p
    common={k:p for k,p in source.items() if k=="LICENSE" or k.startswith(("docs/","tests/fixtures/"))}
    common.update({"UI-NOTICES.md":Path("apps/desktop/src/ui/NOTICES.md"),
        "Inter-OFL.txt":Path("apps/desktop/src/ui/assets/OFL.txt"),"NotoSans-OFL.txt":Path("crates/trace/assets/NotoSans-OFL.txt"),
        "SHADCN-LICENSE.md":Path("apps/desktop/SHADCN-LICENSE.md")})
    result={"commit":head,"archives":[],"artifacts":{k:receipt(v) for k,v in LINUX.items()}}
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        revision=Path(temp)/"REVISION"
        revision.write_text(head+"\n")
        common["REVISION"]=source["REVISION"]=revision
        # Relative links inside the copy at the application root must still
        # resolve to the original guides and machine-readable examples.
        def to_docs(match):
            path="docs/"+match[1]
            require(path in common,"dangling link in user manual "+path)
            return "]("+path+")"
        manual=Path(temp)/"README.md"
        body=Path("docs/README.md").read_text(encoding="utf-8")
        manual.write_text(re.sub(r"\]\((?![a-z]+:|#)([^)]+)\)",to_docs,body),encoding="utf-8")
        common["README.md"]=manual
        result["archives"].append(archive("sophy-source",source,epoch))
        runtime={**common,**license_files("linux"),**{"bin/"+k:v for k,v in LINUX.items()}}
        result["archives"].append(archive("sophy-linux-x86_64",runtime,epoch))
        if windows:
            win=Path("scratch/ship-windows")
            run=read(PROOF/"windows/verification.json")
            require(run["status"]=="PASS" and run["linux_worker_sha256"]==sha(LINUX["sophy"]),"Windows native validation missing")
            result["artifacts"].update({k:receipt(win/k) for k in WINDOWS})
            runtime={**common,**license_files("windows"),**{"bin/"+k:win/k for k in WINDOWS}}
            result["archives"].append(archive("sophy-windows-x86_64",runtime,epoch,True))
    result["status"]="PASS"
    save(PROOF/"delivery.json",result)


def checksums(results):
    lines=[]
    for record in results:
        path=OUT/record["name"]
        require(record["sha256"]==sha(path),"archive checksum changed")
        lines.append(record["sha256"]+"  "+path.name+"\n")
    with (OUT/"SHA256SUMS").open("x") as f:
        f.writelines(lines)
    sp.run(["sha256sum","-c","SHA256SUMS"],cwd=OUT,check=True)


def evidence(head,epoch):
    data=read(PROOF/"delivery.json")
    require(data["commit"]==head and data["status"]=="PASS","wrong packaged revision")
    require(read(Path("reports/check-release.json"))["exit"]==0,"missing release gate")
    members={}
    omitted=[]
    # Raw upstream streams sometimes include local working directories or
    # launcher diagnostics. Preserve the original locally and export its digest
    # only. Never rewrite evidence behind an existing checksum.
    for p in files(Path("reports")):
        name=p.as_posix()
        if name.startswith(("reports/private/","reports/build-cache/","reports/supervisor/")):
            continue
        # Runtime-created lock names under user preferences can themselves
        # contain the OS account name. Do not index or copy those paths.
        if {".java",".userPrefs","__pycache__","classes"}.intersection(p.parts) or p.suffix in (
                ".pyc",".class",".jar",".jmod",".dll",".exe"):
            continue
        if name in {"reports/STATE.md","reports/session.json"}:
            continue
        if contains_path(p):
            require(name not in {"reports/FINAL.md","reports/coverage.tsv","reports/benchmarks.tsv",
                                "reports/discovery.tsv","reports/gui.tsv"},"private metadata in required ledger")
            omitted.append(dict(path=name,reason="local path in raw diagnostic",**receipt(p)))
            continue
        members[name]=p
    for ledger in ("coverage","benchmarks","gui"):
        import csv
        with Path("reports",ledger+".tsv").open() as f:
            for row in csv.DictReader(f,delimiter="\t"):
                p=members[row["evidence"]]
                require(sha(p)==row["sha256"],"mutated receipt in "+ledger)
    with tempfile.TemporaryDirectory(dir=OUT) as temp:
        index=Path(temp)/"revision.json"
        save(index,dict(commit=head,archives=data["archives"],local_only=omitted))
        members["revision.json"]=index
        source=tracked()
        members.update({p:f for p,f in source.items() if p.startswith(("specs/","tools/","tests/fixtures/"))})
        members["KIT.sha256"]=Path("KIT.sha256")
        result=archive("sophy-evidence",members,epoch)
    checksums(data["archives"]+[result])


def main():
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument("mode",choices=("programs","evidence"))
    ap.add_argument("--windows",action="store_true")
    args=ap.parse_args()
    if not __debug__ or Path.cwd()!=ROOT:ap.error("use the repository root and enable assertions")
    head=snapshot()
    epoch=int(sp.check_output(["git","show","-s","--format=%ct",head]))
    OUT.mkdir(exist_ok=True)
    require(not OUT.is_symlink(),"invalid local destination")
    if args.mode=="programs":programs(head,epoch,args.windows)
    else:evidence(head,epoch)


if __name__=="__main__":main()
