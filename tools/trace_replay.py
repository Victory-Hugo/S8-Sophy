#!/usr/bin/env python3
"""Run the discoverable trace command matrix against the two synthetic oracle folders.

Each numerical row records its actual CLI argument vector, a saved request for
the TUI, and fresh paths for TUI exports. Shell commands in the matrix are
parsed as tokens and never executed by a shell. Only synthetic inputs are used.
"""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import shlex
import subprocess

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--trace",type=Path,required=True)
    parser.add_argument("--history",type=Path,required=True)
    parser.add_argument("--output",type=Path,required=True)
    parser.add_argument("--exe",type=Path,default=Path("target/release/sophy"))
    args=parser.parse_args()
    inputs={"history.log":args.history/"history.log","history.trees":args.history/"history.trees",
            "first.log":args.trace/"nonzero.log","second.log":args.trace/"nested/a.log",
            "categorical.log":args.trace/"categorical.log","nonzero.log":args.trace/"nonzero.log","ui.log":args.trace/"ui.log",
            "directory/":args.trace/"nested"}
    if not all(path.exists() for path in inputs.values()):
        parser.error("supply outputs of trace_check.py and trace_history.py")
    with Path("docs/trace-matrix.tsv").open(encoding="utf8") as f:
        matrix=list(csv.DictReader(f,delimiter="\t"))
    with Path("docs/trace-discovery.tsv").open(encoding="utf8") as f:
        discovery=list(csv.DictReader(f,delimiter="\t"))
    assert [d["id"] for d in discovery]==[d["id"] for d in matrix]
    target=args.output
    target.mkdir(parents=True,exist_ok=False)
    table=[]
    with (target/"cases.jsonl").open("x") as evidence:
        for row in matrix:
            key=row["id"]
            folder=target/key
            folder.mkdir()
            tokens=shlex.split(row["cli"])
            assert tokens[0]=="sophy" and tokens[1] in ("trace","analyse","demography","tui")
            args_in=tokens[1:]
            if args_in[0]=="tui":
                args_in=["tui","--help"]
            argv=[str(args.exe)]
            for tok in args_in:
                if tok in inputs:
                    tok=str(inputs[tok])
                elif tok.endswith((".txt",".tsv",".pdf",".svg")):
                    assert Path(tok).name==tok
                    tok=str(folder/tok)
                argv.append(tok)
            saved=folder/"request.json"
            if "--help" not in argv:
                argv+=["--save-config",str(saved)]
            command=subprocess.run(argv,capture_output=True,timeout=60,check=False)
            for suffix,data in [("out",command.stdout),("err",command.stderr)]:
                (folder/("cli."+suffix)).write_bytes(data.replace(str(Path.cwd()).encode(),b".").replace(str(Path.home()).encode(),b"~"))
            tui=None
            if saved.exists():
                params=json.loads(saved.read_text())
                if params.get("output"):
                    params["output"]=str(folder/"tui-output.txt")
                for k in ("pdf","svg","panel-data","raw-trace","selected-trace"):
                    if k in params["options"]:
                        params["options"][k]=str(folder/("tui-"+Path(params["options"][k]).name))
                cfg=folder/"tui.json"
                cfg.write_text(json.dumps(params,indent=2,ensure_ascii=False)+"\n")
                tui=[str(args.exe),"tui","--config",str(cfg)]
            success=command.returncode==0 and ("--help" in argv or saved.exists())
            if not success:
                print(key, command.stderr.decode(errors="replace")[:200])
            files={path.name:digest(path) for path in sorted(folder.iterdir())}
            record=dict(argv=argv,discovery_ids=[key],tests=row["tests"].split(","),
                        tui_argv=tui,cli_status=command.returncode,files=files,
                        scope="CLI invocation and TUI input generation")
            evidence.write(json.dumps(record,ensure_ascii=False)+"\n")
            table.append([key,shlex.join(argv),command.returncode,shlex.join(tui) if tui else row["tui"],files["cli.out"],files["cli.err"],"PASS" if success else "FAIL"])
    with (target/"commands.tsv").open("x") as f:
        t=csv.writer(f,delimiter="\t",lineterminator="\n")
        t.writerow(["id","command","exit","tui","stdout_sha256","stderr_sha256","cli_status"])
        t.writerows(table)
    failures=sum(v[-1]=="FAIL" for v in table)
    print(len(table),"mapped commands,",failures,"CLI errors")
    if failures:
        raise SystemExit(1)

if __name__=="__main__":
    main()
