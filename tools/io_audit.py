#!/usr/bin/env python3
"""Read only existing Delphy chain.log/chain.trees pairs. No sampler is started.

The public report has numeric IDs, cutoffs, counts and digests only. Snapshot
copies and native output stay inside a temporary directory with mode 0700.
Build the validation-only reader with
cargo build -p sophy-io --example audit_inputs --locked --offline --release
"""
import argparse
from collections import Counter
import csv
import datetime as dt
import hashlib
from io import StringIO
from itertools import zip_longest
import json
import mmap
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import traceback

from io_oracle import read_log, read_trees, require

PROJECT = Path.cwd()
SOURCE = Path.home() / "S6-Delphy-extension"
UTC = dt.timezone.utc


def now():
    return dt.datetime.now(UTC).isoformat()


def sha(raw):
    return hashlib.sha256(raw).hexdigest()


def pairs(root):
    """Never select files by content, follow output links, or scan raw inputs."""
    require(root.is_dir() and root.resolve().is_relative_to(SOURCE.resolve()), "bad source root")
    seen = set()
    for tree in sorted(root.rglob("chain.trees")):
        log = tree.with_name("chain.log")
        if not log.is_file() or not tree.is_file():
            continue
        for path in (tree, log):
            require(not path.is_symlink() and path.resolve().is_relative_to(root.resolve()),
                    "linked input")
        key = tuple((p.stat().st_dev, p.stat().st_ino) for p in (log, tree))
        require(key not in seen, "aliased pair")
        seen.add(key)
        yield log, tree


# New sampling runs may appear next to the version originally validated.
# Locate every member by content in manifest order, never by "first N".
REFERENCE = Path(__file__).resolve().parents[1]/'specs/reference-outputs.tsv'


def reference_rows():
    with REFERENCE.open() as stream:
        rows = list(csv.DictReader(stream, delimiter='\t'))
    require([r['id'] for r in rows] ==
            [f'MT{i:02d}' for i in range(1, 5)] + [f'Y{i:02d}' for i in range(1, 8)],
            'reference membership changed')
    require(len({r['log_sha'] for r in rows}) == len(rows), 'ambiguous reference logs')
    return rows


def digest_file(path):
    h = hashlib.sha256()
    with path.open('rb') as stream:
        while chunk := stream.read(1 << 20):
            h.update(chunk)
    return h.hexdigest()


def reference_pairs(root, *, group=None, logs_only=False):
    rows = [r for r in reference_rows() if group is None or r['id'].startswith(group)]
    want = {int(r['log_bytes']) for r in rows}
    by_hash = {r['log_sha']: r for r in rows}
    found = {}
    for log, tree in pairs(root):
        if log.stat().st_size not in want:
            continue
        entry = by_hash.get(digest_file(log))
        if entry is None:
            continue
        if not logs_only and (tree.stat().st_size != int(entry['tree_bytes']) or
                              digest_file(tree) != entry['tree_sha']):
            continue
        found.setdefault(entry['id'], (log, tree, entry))
    require(rows and len(found) == len(rows), 'missing or changed reference output pair')
    return [found[r['id']] for r in rows]


def check_reference(row, log, tree=None):
    require(log['sha256'] == row['log_sha'] and log['bytes'] == int(row['log_bytes']),
            'reference log changed during capture')
    if tree is not None:
        require(tree['sha256'] == row['tree_sha'] and tree['bytes'] == int(row['tree_bytes']),
                'reference trees changed during capture')


def snapshot(path, dest):
    def consume(source, size, output=None):
        digest = hashlib.sha256()
        while size:
            chunk = source.read(min(size, 1 << 20))
            require(chunk, "input shrank during capture")
            size -= len(chunk)
            digest.update(chunk)
            if output:
                output.write(chunk)
        return digest.hexdigest()

    with path.open("rb") as source:
        before = os.fstat(source.fileno())
        with dest.open("xb") as f:
            digest = consume(source, before.st_size, f)
        after = os.fstat(source.fileno())
        require(after.st_size >= before.st_size, "input shrank")
        if after.st_size != before.st_size or after.st_mtime_ns != before.st_mtime_ns:
            source.seek(0)
            require(consume(source, before.st_size) == digest, "input changed before cutoff")
        visible = path.stat()
        require((before.st_ino, before.st_dev) == (visible.st_ino, visible.st_dev),
                "input replacement")
    return {"bytes": before.st_size, "sha256": digest, "mtime_ns": before.st_mtime_ns,
            "captured": now(), "later_bytes": after.st_size-before.st_size}


def statements(raw):
    """Independent Delphy-specific lexer starting at the Translate declaration."""
    start = re.search(rb"(?im)^[ \t]*translate\s", raw)
    require(start is not None, "missing translation")
    at = start.start()
    depth = 0
    quote = None
    for match in re.compile(rb"""[\[\];'"]""").finditer(raw, at):
        tok = match[0]
        if quote is not None:
            if tok == quote and (tok != b'"' or raw[match.start()-1:match.start()] != b"\\"):
                quote = None
        elif tok in (b'"', b"'"):
            quote = tok
        elif tok == b"[":
            depth += 1
        elif tok == b"]":
            depth -= 1
            require(depth >= 0, "unbalanced comments")
        elif depth == 0:
            yield raw[at:match.end()].strip()
            at = match.end()
    require(not raw[at:].strip() and depth == 0 and quote is None, "uncommitted tree data")


def tree_statements(path):
    # Only map the private, immutable snapshot. Never map the growing source.
    with path.open('rb') as f, mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ) as data:
        yield from statements(data)


def trees(path):
    stream = tree_statements(path)
    prefix = next(stream) + b"\n"
    ended = False
    for stmt in stream:
        require(not ended, "data after trees block")
        if stmt.lower() in (b"end;", b"endblock;"):
            ended = True
            continue
        item = read_trees(prefix + stmt)
        require(len(item) == 1, "unexpected tree statement")
        yield item[0]
    require(ended, "block missing End")


def mapping(path, states):
    with path.open(encoding="utf-8") as stream:
        links = list(csv.DictReader(stream, delimiter="\t"))
    require(len(links) == len(states) and states, "incomplete source mapping")
    require(all(a < b for a,b in zip(states, states[1:])), "state order changed")
    previous = -1
    for index, (state,row) in enumerate(zip(states,links)):
        require(row["reason"] == "kept" and row["chain"] == row["segment"] == "1",
                "noncanonical segment")
        require(int(row["state"]) == state and int(row["byte"]) > previous and
                int(row["index"]) == int(row["output"]) == int(row["output_state"]) == index,
                "wrong source link")
        previous = int(row["byte"])


def command(argv):
    return subprocess.run(argv, capture_output=True, timeout=120)


class Check:
    def __init__(self, exe, reader, monitor):
        self.exe = exe
        self.reader = reader
        self.monitor = monitor

    def inspect(self, p, t):
        request = os.fsencode(p) + b"\0" + os.fsencode(t) + b"\0"
        r = subprocess.run([self.reader], input=request, capture_output=True, timeout=120)
        require(r.returncode == 0, "reader failed")
        rows = list(csv.DictReader(StringIO(r.stdout.decode()), delimiter="\t"))
        require(len(rows) == 2 and all(row["rows"].isdigit() for row in rows),
                "snapshot failed inspection")
        result = {}
        for row in rows:
            kind = row["kind"]
            result[kind] = {key: int(row[key]) for key in
                            ["rows","width","end","trailing","annotation_or_segments"]}
            result[kind]["open_trees"] = row["open_trees"] == "true"
        return result

    def combine(self, source, dest, links):
        args = [self.exe, "combine", "--input-format", "delphy", "--burnin-samples", "0",
                "--threads", "2"]
        if source.suffix == ".trees":
            args.append("--trees")
        run = command([*args, "--renumber", "--mapping", links, "-o", dest, source])
        require(run.returncode == 0 and not run.stdout, "combine failed")
        reread = command([*args, "--preview", dest])
        require(reread.returncode == 0, "native output rejected")
        return {"rows": json.loads(reread.stdout)["total"], "sha256": digest_file(dest),
                "mapping_sha256": digest_file(links), "exit": run.returncode,
                "stderr_sha256": sha(run.stderr), "reread_exit": reread.returncode,
                "preview_sha256": sha(reread.stdout)}

    def check(self, paths, root, result):
        self.stage = "capture"
        p, t = root/"chain.log", root/"chain.trees"
        for k, src, dest in zip(("log","tree"), paths, (p,t)):
            result[k] = snapshot(src,dest)
        self.stage = "snapshot validation"
        raw = self.inspect(p,t)
        for k in ("log","tree"):
            result[k].update(raw[k])
            require(raw[k]["end"] + raw[k]["trailing"] == result[k]["bytes"],
                    "unverified input tail")
        self.stage = "paired monitoring on the unmodified snapshot"
        monitoring = command([self.monitor, "monitor", p, "--trees", t, "--column", "numMuts",
                              "--burnin-samples", "0", "--input-format", "delphy", "--threads", "2"])
        require(monitoring.returncode == 0, "monitor failed")
        chain = json.loads(monitoring.stdout)["chains"][0]
        require(chain["tree_count"] == raw["tree"]["rows"], "monitor skipped committed trees")
        if raw["tree"]["open_trees"]:
            # The reader already verified that the last tree is complete.
            with t.open("ab") as f:
                f.write(b"\nEnd;\n")
        result["tree"]["static_copy_sha256"] = digest_file(t)
        self.stage = "log export and reread"
        log_out, log_map = root/"merged.log", root/"log.tsv"
        result["log_result"] = self.combine(p, log_out, log_map)
        logs = read_log(p.read_bytes())
        output = read_log(log_out.read_bytes())
        states = [state for state, _ in logs]
        require(len(output) == len(logs) == raw["log"]["rows"] == result["log_result"]["rows"],
                "wrong log count")
        require(raw["log"]["annotation_or_segments"] == 1, "ambiguous log segments")
        for i, ((_,values),(key,actual)) in enumerate(zip(logs,output)):
            require(i == key and values == actual and len(values)+1 == raw["log"]["width"],
                    "numeric log mismatch")
        mapping(log_map, states)
        intervals = Counter(b-a for a,b in zip(states,states[1:]))
        result["log"]["intervals"] = sorted(intervals.items())
        self.stage = "tree export and reread"
        tree_out, tree_map = root/"merged.trees", root/"tree.tsv"
        result["tree_result"] = self.combine(t, tree_out, tree_map)
        numbers = []
        edges = zero = clades = 0
        self.stage = "independent descendant sets and attributes"
        for i, (src,dest) in enumerate(zip_longest(trees(t),trees(tree_out))):
            require(src is not None and dest is not None and dest[0] == i and src[1] == dest[1],
                    "tree identity, length, topology or metadata mismatch")
            numbers.append(src[0])
            nodes = src[1][1]
            require(max(map(len,nodes)) == raw["tree"]["width"], "leaf count")
            clades += len(nodes)
            for _, edge, length in nodes.values():
                edges += bool(edge)
                zero += length == 0
        require(edges == raw["tree"]["annotation_or_segments"], "edge metadata moved")
        require(len(numbers) == raw["tree"]["rows"] == result["tree_result"]["rows"],
                "tree count mismatch")
        mapping(tree_map, numbers)
        result["tree"].update(verified_nodes=clades, zero_lengths=zero)
        self.stage = "pairing"
        common = set(states).intersection(numbers)
        result["pairing"] = {"keys": ["chain", "segment", "original_state"],
            "matched": len(common), "log_fraction": len(common)/len(states),
            "tree_fraction": len(common)/len(numbers),
            "first_unmatched_log": next((x for x in states if x not in common), None),
            "first_unmatched_tree": next((x for x in numbers if x not in common), None),
            "unmatched_log": len(states) - len(common), "unmatched_tree": len(numbers) - len(common)}
        check = ("matched", "unmatched_log", "unmatched_tree", "tree_fraction",
                 "first_unmatched_tree", "first_unmatched_log")
        require(all(chain["pairing"][k] == result["pairing"][k] for k in check),
                "monitor identity mismatch")
        result["monitor"] = {"exit": monitoring.returncode, "pairing_verified": True,
                             "stdout_sha256": sha(monitoring.stdout), "stderr_sha256": sha(monitoring.stderr)}
        result["verified"] = True


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--reference", action="store_true",help="Validate the complete frozen log and tree set")
    p.add_argument("--root", type=Path, default=SOURCE)
    p.add_argument("--exe", type=Path, default=Path("target/release/sophy"))
    p.add_argument("--monitor", type=Path, help="Defaults to the same Sophy executable.")
    p.add_argument("--reader", type=Path, default=Path("target/release/examples/audit_inputs"))
    p.add_argument("--out", type=Path, default=Path("reports/evidence/io-audit-"+
                   dt.datetime.now(UTC).strftime("%Y%m%d-%H%M%S")))
    args = p.parse_args()
    args.monitor = args.monitor or args.exe
    require(PROJECT in args.out.resolve().parents, "the report must stay in the project")
    inputs = (reference_pairs(args.root) if args.reference else
              [(p, t, None) for p, t in pairs(args.root)])
    require(inputs and args.exe.is_file() and args.reader.is_file() and args.monitor.is_file(), "missing audit dependency")
    args.out.mkdir(parents=True, exist_ok=False)
    scratch = PROJECT/"scratch"
    scratch.mkdir(exist_ok=True)
    require(scratch.resolve().parent == PROJECT, "external scratch directory")
    driver = Check(args.exe.resolve(), args.reader.resolve(), args.monitor.resolve())
    summary = {"started": now(), "source_pairs": len(inputs),
               "sophy_sha256": sha(args.exe.read_bytes()), "reader_sha256": sha(args.reader.read_bytes()),
               "monitor_sha256": sha(args.monitor.read_bytes()), "driver_sha256": sha(Path(__file__).read_bytes()),
               "oracle_sha256": sha(Path(__file__).with_name("io_oracle.py").read_bytes()),
               "command": ["python3","tools/io_audit.py"], "files": {}, "failed": []}
    if args.reference:
        summary['reference_sha256'] = digest_file(REFERENCE)
        summary['command'].append('--reference')
    totals = Counter()
    for i, (log, tree, ref) in enumerate(inputs, 1):
        key = f"D{i:03}"
        result = {"id": key, "verified": False}
        try:
            with tempfile.TemporaryDirectory(dir=scratch, prefix="io-private-") as temp:
                driver.check((log, tree), Path(temp), result)
                if ref is not None:
                    check_reference(ref, result['log'], result['tree'])
                    result['reference_id'] = ref['id']
            totals.update(log_rows=result["log"]["rows"], trees=result["tree"]["rows"],
                nodes=result["tree"]["verified_nodes"], annotated_edges=result["tree"]["annotation_or_segments"],
                open_blocks=int(result["tree"]["open_trees"]), matched=result["pairing"]["matched"],
                irregular=int(len(result["log"]["intervals"])>1))
        except Exception as e:
            # Never expose source paths, labels, input values or upstream stderr.
            result.update(error=type(e).__name__,stage=getattr(driver,"stage","preparation"),
                          lines=[f.lineno for f in traceback.extract_tb(e.__traceback__)])
            summary["failed"].append(key)
        report = args.out/(key+".json")
        report.write_text(json.dumps(result, indent=2)+"\n")
        summary["files"][key] = sha(report.read_bytes())
        print(f"{i}/{len(inputs)} {key} verified={result['verified']}", flush=True)
    summary.update(finished=now(),totals=dict(totals))
    (args.out/"summary.json").write_text(json.dumps(summary,indent=2)+"\n")
    print("totals", dict(totals), "failed", len(summary["failed"]))
    return int(bool(summary["failed"]))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        print("audit setup failure", type(error).__name__, file=sys.stderr)
        sys.exit(2)
