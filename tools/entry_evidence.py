#!/usr/bin/env python3
"""Audit the seven frozen upstream entry groups. No program is run on user data.

The matrix names the expected cases. An oracle case and a terminal case must
independently claim the same discovery IDs. The verifier checks original streams,
independent comparisons, requests and all exports.
"""
import argparse
from collections import Counter, defaultdict
import csv
from functools import cache
import hashlib
import json
import math
import os
from pathlib import Path
import re
import shlex
import sys
import tempfile

from io_cases import CASES
from io_oracle import check_membership, read_log, read_trees
from tree_compare import compare as compare_tree


RELEASES = {"tracer"} | {b + "-" + cmd for b in ("beastx", "beast2")
                         for cmd in ("analyse", "combine", "annotate")}
DISCOVERY = ("id", "reference", "entry", "source", "requirement")
UNREACHABLE = ("id", "entry", "scope", "source", "reason", "verification", "alternate_search")
ENTRIES = ("id", "status", "commit", "evidence", "sha256", "reference", "version",
           "category", "entry", "source", "prerequisites", "default", "output", "cli", "tui",
           "tests", "boundary", "oracle_cases", "pty_cases", "exceptions", "failure")
OUTPUTS = {"mapping", "audit", "pdf", "svg", "selected-trace", "raw-trace", "panel-data",
           "tree-output", "clade-report", "tree-summary", "metrics", "matrix", "clade-sources"}
BAD_PATH = re.compile(r"(?<![A-Za-z0-9._/-])(?:/(?:home|Users|root)/|[A-Za-z]:[\\/]+Users[\\/]|~[/\\])")
LIMITS = {"exact": "state / index / labels / count / missing kind / clade identity",
          "numeric": "abs(s-r) <= 1e-10 * max(1, abs(r)), stricter fixture checks separately",
          "diagnostics": "relative <= 1e-6 or abs <= 1e-10 at zero",
          "export": "equal bytes on CLI, independent core host and real PTY x export"}
DIAGNOSTICS = {"act", "ess", "mcse", "bootstrap_se", "correlation", "rhat_rank", "rhat_folded",
               "rhat", "ess_bulk", "ess_tail", "ess_mean", "mcse_mean"}
IO_CASES = {c.code: c for c in CASES}


class Invalid(ValueError):
    pass


def require(ok, message):
    if not ok:
        raise Invalid(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def goodhash(text):
    return isinstance(text, str) and bool(re.fullmatch("[0-9a-f]{64}", text))


def encode(value):
    return json.dumps(value, ensure_ascii=False, allow_nan=False, sort_keys=True, indent=2) + "\n"


def read(path):
    return json.loads(path.read_text(encoding="utf-8"))


def jsonlines(path):
    with path.open(encoding="utf-8") as fd:
        for line in fd:
            yield json.loads(line)


def table(path, header=None):
    with path.open(encoding="utf-8", newline="") as fd:
        rows = csv.DictReader(fd, delimiter="\t", strict=True)
        require(header is None or list(header) == rows.fieldnames, f"unexpected header in {path.name}")
        for row in rows:
            require(None not in row and None not in row.values(), f"invalid column count in {path.name}")
            yield row


def index(rows, key="id"):
    out = {}
    for r in rows:
        k = r[key]
        require(k and k not in out, f"duplicate or blank {key}")
        out[k] = r
    require(out, f"no records indexed by {key}")
    return out


def write(path, text):
    """Write only generated records, never a raw oracle file or the target of a link."""
    require(not BAD_PATH.search(text), "non-portable or private path in evidence")
    path.parent.mkdir(parents=True, exist_ok=True)
    require(not path.is_symlink() and path.parent.resolve() == path.parent, "linked output path")
    with tempfile.NamedTemporaryFile(mode="w", encoding="utf-8", dir=path.parent, delete=False) as fd:
        fd.write(text)
    os.replace(fd.name, path)
    return sha(text.encode())


def write_table(path, columns, entries):
    def row(fields):
        require(all(isinstance(x, str) and x and not re.search(r"[\t\r\n]", x) for x in fields),
                f"incomplete row in {path.name}")
        return "\t".join(fields) + "\n"
    return write(path, row(columns) + "".join(row([entry[field] for field in columns]) for entry in entries))


def category(key):
    """Count interface-only tasks separately from analysis and graphical products."""
    name = key.removeprefix("UP-TRACER-")
    if re.search(r"-(?:HELP|LONG-HELP|H|CHOOSER|GUI-ACTION|GUI-QUIT|GUI-CANCEL)$", key) or name in {
            "NEW", "EXIT", "CUT", "COPY", "PASTE", "DELETE", "SELECT-ALL", "FIND", "PREFERENCES",
            "ABOUT", "WEBSITE", "PAGE", "EXTENDED", "ADD-EXTENDED", "TRAIT", "EMBEDDED-EXIT"}:
        return "interface"
    if "-COMB-" in key or name in {
            "IMPORT", "IMPORT-MULTI", "RELOAD", "REMOVE", "RAW-EXPORT", "TABLE", "TEMPORAL-TABLE", "ARGV",
            "EMBEDDED", "RENAME", "SKYLINE-TREES", "SKYRIDE-TREES", "LINEAGES-TREES"} or re.search(
            r"-(?:AN-(?:INPUT|OUTPUT|RECURSE)|TREE-(?:HEADER|FILE|GUI-FILES|STDOUT|VERSION))$", key):
        return "io"
    if name.startswith(("MARGINAL-", "JOINT-", "TRACE-", "COLOUR-", "LEGEND-", "TEMPORAL-")) or name in {
            "PRINT", "PDF", "TEMPORAL", "EST-INTERVAL", "EST-VIOLIN", "EST-FREQUENCY"}:
        return "visualization"
    return "analysis"


def catalogue(source):
    rows = {}
    seen = set()
    for tool in ("trace", "io", "tree"):
        origin = index(table(source / f"docs/{tool}-discovery.tsv", DISCOVERY))
        matrix = index(table(source / f"docs/{tool}-matrix.tsv"))
        require(origin.keys() == matrix.keys(), f"{tool} discovery/option IDs inconsistent")
        for key, d in origin.items():
            m = matrix[key]
            require(re.fullmatch("UP-[A-Za-z0-9_.-]+", key) and key not in rows, "invalid or duplicate discovery ID")
            require(all(d.values()) and all(m.values()) and d["reference"] in RELEASES, f"incomplete metadata {key}")
            require(m.get("original_entry", m.get("upstream")) == d["entry"], f"entry mismatch {key}")
            fingerprint = (d["reference"], d["entry"], d["requirement"])
            require(fingerprint not in seen, f"duplicate semantic entry {key}")
            seen.add(fingerprint)
            tests = m.get("tests", m.get("case_ids")).split(",")
            require(len(set(tests)) == len(tests) and all(tests), f"bad test identifiers {key}")
            rows[key] = dict(d, tool=tool, category=category(key), cli=m.get("sophy_cli", m.get("cli")),
                             tui=m["tui"], default=m["default"], tests=tests, output=m["output"],
                             prerequisites=m.get("prerequisites", ""), boundary=m.get("boundaries", ""))
    require({r["reference"] for r in rows.values()} == RELEASES, "incomplete release groups")
    return rows


def normalized_request(req, stdin=None):
    """Only export destinations and a byte-identical pipe substitute may differ."""
    req = json.loads(json.dumps(req))
    if stdin:
        req["inputs"] = ["-" if p == stdin else p for p in req["inputs"]]
    if req["output"]:
        req["output"] = Path(req["output"]).name
    for name in OUTPUTS & req["options"].keys():
        req["options"][name] = Path(req["options"][name]).name
    return req


class Audit:
    def __init__(self, source, root, entries, binaries=()):
        self.source = source
        self.root = root
        self.entries = entries
        self.releases = index(table(source / "specs/references.tsv"))
        self.lock = index(table(root / "upstream.lock.tsv"))
        runtime = read(root / "upstream-runtime.json")
        self.commit = runtime["git"]
        require(re.fullmatch("[a-f0-9]{40}|[a-f0-9]{64}", self.commit), "bad recorded commit")
        self.file(source / "Cargo.lock", runtime["cargo_lock"])
        self.build = read(root / "build.json")
        require(len(self.build) >= 2, "missing CLI / core build hashes")
        self.preserved = {self.file(p)["sha256"]: self.file(p) for p in binaries}
        for path, digest in self.build.items():
            self.binary(path, digest)
        self.env = {"runtime": self.file(root / "upstream-runtime.json"), "versions": self.file(root / "upstream.lock.tsv"),
                    "build": self.file(root / "build.json"), "binaries": self.build, "archived_binaries": self.preserved,
                    **{k: runtime[k] for k in ("architecture", "kernel", "rustc", "cargo", "cargo_lock")}}
        self.terminal = defaultdict(set)

    def binary(self, path, digest):
        if digest in self.preserved:
            return self.preserved[digest]
        return self.file(path, digest)

    def path(self, path):
        p = self.source / path
        require(p.is_relative_to(self.source) and ".." not in p.parts and p.resolve() == p,
                "unsafe or non-local evidence path")
        return p

    @cache
    def _file(self, p):
        require(p.is_file(), f"missing evidence file {p.name}")
        digest = hashlib.sha256()
        with p.open("rb") as fd:
            while part := fd.read(1 << 20):
                digest.update(part)
        return {"path": str(p.relative_to(self.source)), "sha256": digest.hexdigest(), "bytes": p.stat().st_size}

    def file(self, path, expected=None):
        result = self._file(self.path(path))
        if expected is not None:
            require(goodhash(expected) and result["sha256"] == expected, f"wrong SHA256 for {result['path']}")
        return result

    @cache
    def stage(self, name):
        path = self.root / "commands" / (name + ".json")
        run = read(path)
        require(run["commit"] == self.commit and run["exit"] == 0 and run["command"], f"{name} invocation failed")
        return dict(driver=run["command"], exit=run["exit"], started=run["start"], finished=run["finished"],
                    log=self.file(run["log"], run["sha256"]), record=self.file(path))

    @cache
    def reference(self, group, location):
        package = "tracer" if group == "tracer" else "beast2-app" if group.startswith("beast2") else "beastx"
        result = {}
        for key in ([package, "beast2-base"] if package == "beast2-app" else [package]):
            current, spec = self.lock[key], self.releases[key]
            require((current["commit"], current["version"]) == (spec["commit"], spec["version"]),
                    f"{key} release mismatch")
            result[key] = dict(commit=spec["commit"], version=spec["version"],
                               release=self.file(current["loaded_path"], current["loaded_sha256"]))
        info = result[package]
        if location.startswith("Tracer "):
            require(package == "tracer" and info["release"]["sha256"] in location, "unknown Tracer binary")
        else:
            pattern = r"(?:(?P<pkg>[a-z0-9-]+)@)?([a-f0-9]{40})[:/](src/[\w./-]+)(?:(?:#L|:)([\d,-]+))?"
            found = re.fullmatch(pattern, location)
            require(found and found[1] in (None, package) and found[2] == info["commit"],
                    "unverified reference revision or location")
            path = self.source / "references" / package / found[3]
            info["source"] = self.file(path)
            if found[4]:
                bound = len(path.read_bytes().splitlines())
                require(all(1 <= int(n) <= bound for n in re.split("[,-]", found[4])), "source line outside file")
        return result

    @cache
    def terminal_index(self):
        index_path = self.root / "pty/cases.jsonl"
        manifest = index(jsonlines(index_path))
        summary = read(self.root / "pty/summary.json")
        require(summary["checked"] == len(manifest), "inconsistent number of terminal cases")
        for case, row in manifest.items():
            for key in row["discovery_ids"]:
                if key.startswith("UP-"):
                    require(key in self.entries, f"unregistered PTY entry {key}")
                    self.terminal[key].add(case)
        return manifest

    @cache
    def pty(self, case):
        row = self.terminal_index()[case]
        base = self.root / "pty" / case
        path = base / "case.json"
        require(self.path(row["evidence"]) == path, f"incorrect PTY index path {case}")
        artifact = self.file(path, row["sha256"])
        r = read(path)
        require(r["id"] == case and row["discovery_ids"] == r["discovery_ids"], f"PTY identity {case}")
        require(row["status"] == r["status"] == "PASS" and r["terminal_restored"] and r["tui_exit"] == 0,
                f"failed PTY or terminal restore {case}")
        require(r["build"]["driver"] == self.file("tools/pty_matrix.py")["sha256"] and
                self.build[r["tui_argv"][0]] == r["build"]["exe"] and
                r["build"]["core"] in self.build.values(), f"PTY build mismatch {case}")
        require(goodhash(r["pty_sha256"]) and r["events"] and r["exit_key"] == "q", f"missing PTY session {case}")
        frames = []
        for event in r["events"]:
            f = base / event["frame"]
            frame = self.file(f, event["sha256"])
            require(event["match"] in f.read_text(encoding="utf-8"), f"unobserved terminal action {case}")
            frames.append({"keys": event["keys"], "matched": event["match"], **frame})
        require(frames[0]["matched"] == "Sophy", f"initial frame missing {case}")
        result = {"case": case, "record": artifact, "scope": r["scope"], "kind": r["kind"],
                  "terminal": r["terminal"], "keys": frames, "exit_key": r["exit_key"],
                  "terminal_restored": True, "tui_argv": r["tui_argv"], "tui_exit": 0,
                  "pty_sha256": r["pty_sha256"], "input_sha256": r.get("input_sha256", {})}
        for p, digest in result["input_sha256"].items():
            self.file(p, digest)
        if "stdin" in r:
            result["stdin"] = self.file(r["stdin"]["path"], r["stdin"]["sha256"])
        for channel in ("cli", "core"):
            if channel in r:
                meta = r[channel]
                require(self.build[meta["argv"][0]] == r["build"]["exe" if channel == "cli" else "core"],
                        f"{channel} binary mismatch {case}")
                result[channel] = {"argv": meta["argv"], "exit": meta["exit"],
                                   **{k: self.file(base / f"{channel}.{k}", meta[k]) for k in ("err", "out")}}
        if "request_sha256" not in r:
            if "cli" in r and r["kind"] == "help":
                require(b"Usage:" in (base / "cli.out").read_bytes(), f"CLI help missing {case}")
            require("core" not in r and "outputs" not in r and len(frames) >= 2, f"missing request {case}")
            if r["kind"] in ("reject", "empty"):
                require(frames[-1]["matched"] == "Error ·" and ("cli" not in r or r["cli"]["exit"] == 2),
                        f"missing guard for {case}")
            else:
                require(r["kind"] in ("help", "cancel", "quit") and ("cli" not in r or r["cli"]["exit"] == 0),
                        f"unverified interface action {case}")
            result["classification"] = "pre_request_guard" if r["kind"] == "reject" else "interface_only"
            return result
        rejected = r["kind"] == "reject"
        require(all((r[c]["exit"] != 0) == rejected for c in ("cli", "core")), f"process exit mismatch {case}")
        require(frames[-1]["matched"] == ("Error ·" if rejected else "Exported ·") and frames[-1]["keys"] == "x"
                and any(x["matched"] == "Replay ·" for x in frames), f"missing real x export event {case}")
        req = read(base / "cli.json")
        result["requests"] = {"cli": self.file(base / "cli.json", r["request_sha256"])}
        for host in ("tui", "core"):
            request = base / f"{host}.json"
            alt = read(request)
            stdin = r.get("stdin", {}).get("path") if host == "tui" else None
            require(normalized_request(req) == normalized_request(alt, stdin), f"non-equivalent request {case}")
            result["requests"][host] = self.file(request)
        outputs = {}
        for host in ("cli", "core", "tui"):
            folder = base / host
            actual = {f.name: self.file(f)["sha256"] for f in folder.iterdir()}
            require(actual == r["outputs"][host], f"{host} export mismatch {case}")
            outputs[host] = actual
        require(outputs["cli"] == outputs["core"] == outputs["tui"] and bool(outputs["cli"]) != rejected,
                f"host output equality failed {case}")
        for filename in outputs["cli"]:
            if filename.endswith(".pdf"):
                check = r["pdf"][filename]
                require(check["pages"] == len(check["pixels_sha256"]) > 0 and check["word_count"] > 0 and
                        goodhash(check["text_and_bboxes_sha256"]) and all(map(goodhash, check["pixels_sha256"])),
                        f"incomplete Poppler comparison {case}")
        result.update(outputs=outputs, classification="rejected_all_hosts" if rejected else "identical_exports",
                      pdf=r.get("pdf", {}))
        return result

    @cache
    def io_manifest(self):
        base = self.root / "io"
        inventory = read(self.root / "inventory.json")
        env = read(base / "environment.json")
        summary = read(base / "summary.json")
        require(not summary["mismatches"] and set(summary["verified"]) == set(IO_CASES)
                == set(inventory["comparison_sha256"]) and inventory["cases"] == len(IO_CASES),
                "incomplete IO case inventory")
        require(inventory["entries"] == sum(r["tool"] == "io" for r in self.entries.values()) and
                self.path(inventory["evidence"]) == base, "LogCombiner discovery count or path mismatch")
        require(env["sophy_sha256"] in self.build.values(), "IO binary not from this build")
        for name, digest in env["driver_sha256"].items():
            folder = "docs" if name.endswith(".tsv") else "tools/io_gui" if name.endswith(".java") else "tools"
            self.file(self.source / folder / name, digest)
        for ref in inventory["references"].values():
            require(ref["commit"] == self.lock[ref["reference"]]["commit"], "LogCombiner source mismatch")
            for name, digest in ref["source_sha256"].items():
                self.file(self.source / "references" / ref["reference"] / name, digest)
        return inventory

    def io_process(self, process):
        result = {"argv": process["argv"], "exit": process["exit"]}
        for k in ("stdout", "stderr"):
            log = process[k]
            result[k] = self.file(log["path"], log["redacted_sha256"])
            require(goodhash(log["original_sha256"]), "invalid original stream hash")
            result[k]["original_sha256"] = log["original_sha256"]
        return result

    @cache
    def decimal(self, profile):
        base = self.root / "decimal"
        report = read(base / "summary.json")
        require(report["verified"] and report["sophy_sha256"] in self.build.values(), "unverified decimal test")
        result = {"summary": self.file(base / "summary.json"),
                  "input": self.file(base / "synthetic.log", report["input_sha256"]), "trials": {}}
        for key, rec in report["trials"].items():
            if not key.startswith(profile + "-"):
                continue
            detail = rec["candidate"]
            require(detail["count"] == report["input_rows"] > 0 and detail["mismatches"] == 0
                    and float(detail["normalized_error_max"]) == 0, f"decimal serialization {key}")
            require(rec["upstream"]["exit"] == rec["candidate_process"]["exit"] == 0, "decimal process failure")
            reference = self.file(base / key / "reference.log", detail["reference_sha256"])
            observed = self.file(base / key / "candidate.log", detail["output_sha256"])
            require(reference["sha256"] == observed["sha256"], f"decimal native bytes {key}")
            result["trials"][key] = dict(count=detail["count"], reference=reference, candidate=observed,
                                          command=rec["upstream"]["argv"], actual=rec["candidate_process"]["argv"])
        require(len(result["trials"]) == (4 if profile == "X" else 1), "decimal boundary cases missing")
        return result

    @cache
    def io_case(self, case):
        base = self.root / "io"
        folder = base / case
        inv = self.io_manifest()
        f = base / (case + ".json")
        record = self.file(f, inv["comparison_sha256"][case])
        row = read(f)
        spec = IO_CASES[case]
        require(row["case"] == case and row["result"] == "verified" and row["checked"]
                and row["source"] == spec.source and row["expect"] == spec.expect, f"IO comparison failed {case}")
        env = self.file(base / "environment.json", row["environment_sha256"])
        inputs = {n: self.file(base / "inputs" / n, h) for n, h in row["input_sha256"].items()}
        artifacts = {name: self.file(obj["path"], obj["sha256"]) for name, obj in row.get("artifacts", {}).items()}
        processes = {name: self.io_process(row[name]) for name in ("upstream", "sophy", "reread", "compatibility_aliases")
                     if name in row}
        result = dict(case=case, record=record, environment=env, inputs=inputs, artifacts=artifacts, processes=processes,
                      expected=row["expect"], check=row["checked"], exceptions=[])
        text = "\n".join(self.path(row["upstream"][s]["path"]).read_text(errors="replace")
                         for s in ("stdout", "stderr"))
        if row["gui"]:
            require("default file=log" in text and row["upstream"]["exit"] == 0, "missing default LogCombiner screen")
            if spec.expect != "cancel":
                require("add/remove verified" in text, "GUI did not complete table editing")
        if spec.expect == "cancel":
            require(not row["sophy_argv"] and not artifacts and re.search("action (Quit|Cancel)", text),
                    "cancel did not exit safely")
        elif spec.expect == "help":
            require("burnin" in text and row["sophy"]["exit"] == row["upstream"]["exit"] == 0, "missing combiner usage")
        elif spec.expect in ("empty", "incompatible", "conflict", "missing-particle"):
            require(row["sophy"]["exit"] != 0 and not {"sophy.log", "sophy.trees", "mapping.tsv"} & artifacts.keys(),
                    "expected IO rejection without outputs")
            result["exceptions"].append("rejected_" + spec.expect)
        else:
            tree = any(name.endswith(".trees") for name in spec.inputs)
            suffix = ".trees" if tree else ".log"
            candidate = folder / ("sophy" + suffix)
            reference = folder / ("reference" + suffix)
            require(row["sophy"]["exit"] == row["upstream"]["exit"] == row["reread"]["exit"] == 0,
                    "LogCombiner input, output or reread failed")
            checked = check_membership(spec, [(base / "inputs" / n).read_bytes() for n in spec.inputs],
                                       reference.read_bytes(), candidate.read_bytes(), (folder / "mapping.tsv").read_bytes(), tree)
            require(all(row[k] == v for k, v in checked.items()), "source-state membership changed")
            require(row["byte_equal"] == (candidate.read_bytes() == reference.read_bytes())
                    and (row["byte_equal"] or spec.expect == "translate-defect"), "incorrect native bytes")
            reread = folder / ("reread" + suffix)
            artifacts[reread.name] = self.file(reread, row["reread_sha256"])
            parser = read_trees if tree else read_log
            require(parser(reread.read_bytes()) == parser(candidate.read_bytes()), "reread content changed")
            if not spec.gui:
                alias = folder / ("aliases" + suffix)
                artifacts[alias.name] = self.file(alias, row["alias_sha256"])
                require(row["alias_sha256"] == artifacts[candidate.name]["sha256"], "alias output differs")
            result["observed"] = {**checked, "byte_equal": row["byte_equal"], "reread_equal": True}
        if row.get("reference_anomaly"):
            result["exceptions"].append("translation_reuse" if spec.expect == "translate-defect" else "malformed_exponent")
            result["exception_basis"] = row["reference_anomaly"]
        if row.get("particle_exception_after_output"):
            require("NullPointerException" in text, "particle exception missing")
            result["exceptions"].append("upstream_exception_after_write")
        return row, result

    @cache
    def trees(self):
        folder = self.root / "tree-ref"
        manifest = read(folder / "manifest.json")
        for f, digest in manifest["sha256"].items():
            if f in self.build:
                require(self.build[f] == digest, "tree driver uses different build")
                self.binary(f, digest)
            else:
                self.file(f, digest)
        rows = index(read(folder / "cases.json"))
        require(rows.keys() == {case for e in self.entries.values() if e["tool"] == "tree" for case in e["tests"]},
                "unmapped TreeAnnotator cases")
        return rows

    @cache
    def tree_case(self, case):
        base = self.root / "tree-ref"
        row = self.trees()[case]
        folder = base / case
        score = row["comparison"]
        require(score["status"] == "PASS", f"tree differential failed {case}")
        require(set(row["inputs"]) <= row.get("input_sha256", {}).keys(), "unhashed tree input")
        inputs = [self.file(f, h) for f, h in row.get("input_sha256", {}).items()]
        runs = {k: row[k] for k in ("reference", "sophy", "independent_release") if k in row}
        runs.update({"seed_" + k: v for k, v in row.get("seeded_releases", {}).items()})
        commands = {}
        for label, p in runs.items():
            require(not p["timeout"], f"tree run timeout {case}")
            commands[label] = {"argv": p["argv"], "exit": p["returncode"],
                               **{s: self.file(p[s]) for s in ("stdout", "stderr")}}
        logs = "\n".join(self.path(row["reference"][s]).read_text(errors="replace") for s in ("stdout", "stderr"))
        if row["gui"]:
            require("WINDOW\t" in logs and "CLICK\t" in logs, "missing original window/action")
        result = {"case": case, "record": self.file(base / "cases.json"), "inputs": inputs,
                  "expected": row["kind"], "processes": commands, "comparison": score, "exceptions": []}
        if "check" in score:
            check = score["check"]
            if check == "both-rejected":
                require(row["sophy"]["returncode"] != 0 and not (folder / "sophy.tree").exists()
                        and not (folder / "upstream.tree").exists(), "expected annotation rejection")
                result["exceptions"].append("rejected_arguments")
            elif check == "usage":
                require(("-type" if case.startswith("X-") else "-topology") in logs, "missing annotation usage")
            elif check == "quit":
                require("CLICK\tQuit" in logs and not (folder / "upstream.tree").exists(), "quit not observed")
            else:
                require(check.startswith("empty-") and f"No {check[6:]} file specified" in logs, "missing empty-input guard")
                result["exceptions"].append(check)
            return row, result
        require(score["mismatches"] == score["missing_clades"] == score["extra_clades"] == 0
                and score["max_scaled"] <= 1e-10 and row["sophy"]["returncode"] == 0,
                f"tree comparison outside gate {case}")
        summary = self.file(folder / "summary.json", score["summary_sha256"])
        meta = read(folder / "summary.json")
        require(meta["settings"] == row["effective"] and meta["chains"] == row["retained"]
                and meta["samples"] == score["posterior_samples"] == sum(c["retained"] for c in row["retained"]),
                "tree membership or settings changed")
        basis = score["release_entry"]
        ref = folder / "upstream.tree"
        if "independent_release" in row:
            require(row["independent_release"]["returncode"] == 0 and score["numeric_oracle"],
                    "secondary oracle failed")
            ref = folder / "verified-release.tree"
        if "enumerated_reference" in score:
            ref = self.path(score["enumerated_reference"])
        if "observed_release_outcomes" in score:
            variants = score["observed_release_outcomes"]
            for item in variants.values():
                self.file(item["tree"], item["sha256"])
            require(len({o["topology"] for o in variants.values()}) == 2, "split-tie control missing")
            ref = self.path(score["numeric_oracle"])
        if basis != "DIRECT":
            result["exceptions"].append(basis.lower())
        candidate = self.path(row["output"])
        result.update(retained=row["retained"], settings=row["effective"], summary=summary,
                      reference=self.file(ref, score["reference_sha256"]),
                      observed=self.file(candidate, score["candidate_sha256"]))
        limit = 1e-12 if any(p.endswith("/all.trees") for p in row["inputs"]) else 1e-10
        fresh = compare_tree(ref, candidate, limit=limit, sampled_ancestors=score["check_sampled_ancestors"])
        require(all(score[k] == v for k, v in fresh.items()), "tree comparison not reproducible")
        if "distance_table" in score:
            result["metrics"] = [self.file(folder / name) for name in ("upstream.tsv", "sophy.tsv")]
        return row, result

    @cache
    def command_index(self, group):
        return index(jsonlines(self.root / group / "commands.jsonl"), key="case")

    @cache
    def process(self, group, name):
        rec = self.command_index(group)[name]
        out = {"case": name, "argv": rec["argv"]}
        if rec["argv"][1] in ("trace", "analyse", "demography"):
            require(rec["argv"][0] in self.build, f"different executable for {name}")
        if "exit" in rec:
            out["exit"] = rec["exit"]
        else:
            # The history driver records each command before subprocess.run(check=True).
            # A complete summary plus the successful driver exit prove completion.
            require(group == "history" and self.stage("history")["exit"] == 0, "unconfirmed process exit")
            out["exit_by_checked_driver"] = 0
        for stream in ("out", "err"):
            file = self.root / group / (name + "." + stream)
            out[stream] = self.file(file, rec.get("std" + stream + "_sha256"))
        return out

    @cache
    def traces(self):
        root = self.root / "trace-ref"
        metadata = read(root / "summary.json")
        for key in ("tracer", "beastx", "beast2-base", "beast2-app", "fx-launcher"):
            release = self.lock[key]
            require(release["loaded_sha256"] == metadata["jars"][Path(release["loaded_path"]).name],
                    f"trace oracle JAR mismatch for {key}")
        require(len(self.command_index("trace-ref")) == metadata["commands"], "incomplete trace command set")
        for path, digest in metadata["inputs"].items():
            self.file(path, digest)
        groups = defaultdict(list)
        for i, row in enumerate(table(root / "differences.tsv"), start=1):
            groups[row["case"].split(".", 1)[0]].append((i, row))
        require(metadata["compared"] == sum(map(len, groups.values())), "incomplete differences")
        run = index(table(self.root / "trace-replay/commands.tsv"))
        replay = {}
        for r in jsonlines(self.root / "trace-replay/cases.jsonl"):
            key, = r["discovery_ids"]
            require(key not in replay and r["tests"] == self.entries[key]["tests"], "trace cases and matrix differ")
            require(shlex.split(run[key]["command"]) == r["argv"] and r["cli_status"] == int(run[key]["exit"]),
                    f"trace command index mismatch {key}")
            replay[key] = r
        require(replay.keys() == run.keys() == {k for k, e in self.entries.items() if e["tool"] == "trace"},
                "unmapped trace replay")
        return groups, replay

    @cache
    def operands(self, tag):
        """Re-read unrounded operands. No value is inferred from a display string."""
        root = self.root / "trace-ref"
        gui = tag in {"gui-default", "gui-explicit", "argv", "embedded", "embedded-exit", "rename"}
        candidate = root / (tag + (".out" if tag.startswith("gui-") else "-rust.out"))
        results = read(candidate)
        actual = index(results, "column")
        fields = ("mean mcse sd median hpd95.0 hpd95.1 act ess geometric_mean variance hpd50.0 "
                  "hpd50.1 min max q1 q3 cpd95.0 cpd95.1").split()
        operands = {}

        def pair(column, key, left, right):
            if left is not None and not math.isfinite(left):
                require(right is None, "non-finite release result was not recorded as unavailable")
            elif key in {"count", "removed", "step", "max_state", "replicates"}:
                require(left == right, f"exact trace membership {tag}")
            else:
                limit = (1e-6*abs(left) if left else 1e-10) if key in DIAGNOSTICS else 1e-10 * max(1, abs(left))
                require(right is not None and abs(left-right) <= limit, f"trace oracle error {tag}.{key}")
            operands[column, key] = (left, right)

        def stats(column, count, values):
            item = actual[column]
            pair(column, "count", int(count), item["count"])
            require(len(values) == (9 if tag.startswith("beast2-") else len(fields)), "incomplete release fields")
            for k, value in zip(fields, values):
                name, _, pos = k.partition(".")
                measured = item.get(name)
                if pos and measured is not None:
                    measured = measured[int(pos)]
                pair(column, k, float(value), measured)

        if gui:
            source = root / ("ui/" + tag[4:] + ".tsv" if tag.startswith("gui-") else tag + ".tsv")
            released = list(table(source))
            require([r["column"] for r in released] == list(actual), "changed GUI parameter identity")
            for r in released:
                if r["type"] == "real":
                    stats(r["column"], r["count"], [r[k.replace(".0", "_low").replace(".1", "_high")] for k in fields])
        else:
            source = root / (tag + ".out")
            seen = []
            lines = source.read_text().splitlines()
            jar = {"tracer": "tracer.jar", "beastx": "beast.jar", "beast2": "BEAST.app.jar"}[tag.split("-")[0]]
            require("CLASS\t" + jar in lines, "wrong trace oracle class")
            for line in lines:
                f = line.split("\t")
                if f[0] == "INPUT":
                    for i, (key, target) in enumerate((("removed", "removed"), ("step", "input_step"),
                                                       ("max_state", "raw_last_state")), start=2):
                        pair("", key, int(f[i]), results[0][target])
                elif f[0] == "RESULT" and f[1] == "AICM":
                    for k, v in zip(("replicates", "aicm", "bootstrap_se"), f[2:], strict=True):
                        pair("", k, float(v), actual["x"]["marginal"][k])
                elif f[0] == "RESULT":
                    seen.append(f[1])
                    stats(f[1], f[2], f[3:])
            require(seen == list(actual), "changed parameter identity in unrounded oracle")
        audit = self.traces()[0][tag]
        for _, r in audit:
            key = (r["case"].partition(".")[2], r["field"])
            if key not in operands and gui and key[1] in ("column", "effective burn", "columns", "source", "label"):
                continue
            left, right = operands.pop(key)
            if math.isnan(left):
                require(r["reference"] == "nan" and not r["sophy"], "missing-value record differs")
            else:
                require(float(r["reference"]) == left and (float(r["sophy"]) if r["sophy"] else None) == right,
                        f"trace raw operands and difference record differ {tag}")
        require(not operands, f"unreported original fields {tag}")
        return {"reference": self.file(source), "candidate": self.file(candidate), "columns": len(actual)}

    @cache
    def panel_operands(self, tag):
        paths = {"kde": "single-1.tsv", "histogram": "Histogram-1.tsv", "violin": "Violin-1.tsv",
                 "bar": "category-1.tsv", "trace": "single-3.tsv", "bubble": "discrete-2.tsv",
                 "scatter": "paired-2.tsv"}
        kind = tag.removeprefix("panel-")
        root = self.root / "trace-ref"
        data = root / (tag + ".tsv")
        values = list(table(data))
        require(values and all(v["panel"] == kind for v in values), f"wrong panel type {kind}")
        sources = []

        def series(filename, points):
            source = root / "ui" / filename
            sources.append(self.file(source))
            with source.open(encoding="utf-8") as f:
                reader = csv.reader(f, delimiter="\t")
                require(len(next(reader)) == 2, "invalid Tracer data table")
                for pair, actual in zip(reader, points, strict=True):
                    for r, a in zip(pair, actual, strict=True):
                        require(abs(float(r)-float(a)) <= 1e-10 * max(1, abs(float(r))), "panel coordinates differ")

        pairs = [(r["x"], r["y"]) for r in values]
        if kind == "scatter":
            series(paths[kind], read(root / (tag + ".out"))[0]["preview"][0]["points"])
            for control in ("Sample-only", "Draw-as-points", "Use-translucency"):
                series("scatter-" + control + "-2.tsv", pairs)
            series("scatter-Sample-only-2.tsv", read(root / (tag + "-full.out"))[0]["preview"][0]["points"])
        else:
            series(paths[kind], pairs)
        if kind in ("bar", "bubble"):
            source = list(table(root / "ui.log"))
            counts = Counter((r["category"], r["integer"] if kind == "bubble" else "") for r in source)
            observed = {(v["y_label"], v["x_label"]) if kind == "bubble" else (v["x_label"], ""): int(v["count"])
                        for v in values}
            require(observed == counts, f"category names or frequencies differ {kind}")
        charts=[self.file(root/(stem+ext)) for stem in (tag,tag+"-titled") for ext in (".svg",".pdf")]
        return {"reference": sources, "candidate": self.file(data), "rows": len(pairs), "charts":charts}

    @cache
    def trace_difference(self, tag):
        rows = self.traces()[0][tag]
        require(rows, f"missing differential {tag}")
        kinds = Counter()
        worst = None
        for n, row in rows:
            reference, observed, field = row["reference"], row["sophy"], row["field"]
            error, allowed = float(row["absolute_error"]), float(row["threshold"])
            require(row["status"] == "PASS" and 0 <= error <= allowed and math.isfinite(allowed),
                    f"invalid comparison at differences.tsv record {n}")
            if not observed and reference.lower() in ("nan", "-inf", "inf", ""):
                require(error == 0, "missing result with nonzero error")
                kinds["unavailable_" + (reference.lower() or "null")] += 1
            elif allowed == 0 or field in ("count", "step", "max_state", "removed", "replicates"):
                require(reference == observed and error == 0, f"exact field changed at differences.tsv record {n}")
                kinds["exact"] += 1
            else:
                r, s = float(reference), float(observed)
                bound = (1e-6 * abs(r) if r else 1e-10) if field in DIAGNOSTICS else 1e-10 * max(1, abs(r))
                require(math.isfinite(s) and math.isfinite(r) and error == abs(s-r) <= bound and allowed <= bound,
                        f"recalculated gate failed at differences.tsv record {n}")
                kinds["diagnostic" if field in DIAGNOSTICS else "numeric"] += 1
            if worst is None or error > worst["absolute_error"]:
                # Long native lines and labels stay in the raw, hashed table.
                worst = dict(record=n, field=field, reference=reference[:96], observed=observed[:96],
                             absolute_error=error, threshold=allowed)
        summary = dict(case=tag, first_record=rows[0][0], last_record=rows[-1][0],
                       checks=len(rows), classes=dict(kinds), largest=worst)
        if tag.startswith("panel-"):
            summary["operands"] = self.panel_operands(tag)
        if re.fullmatch("(?:beastx|beast2|tracer)-[0-9]+|gui-default|gui-explicit|argv|embedded|embedded-exit|rename", tag):
            summary["operands"] = self.operands(tag)
        return summary

    @cache
    def history(self):
        base = self.root / "history"
        details = read(base / "summary.json")
        for name in ("history.log", "history.trees"):
            self.file(base / name, details["inputs"][name])
        require(details["inputs"]["tracer.jar"] == self.lock["tracer"]["loaded_sha256"] and
                any(h in self.build.values() for h in details["inputs"].values()), "history binary mismatch")
        for name, digest in details["outputs"].items():
            self.file(base / name, digest)
        checks = index(table(base / "checks.tsv"), "case")
        require(all(e["actual"] == e["reference"] and e["pass"] == "True" for e in checks.values())
                and len(checks) == details["checks"], "history control, export or panel check failed")
        groups = defaultdict(dict)
        for n, row in enumerate(table(base / "comparisons.tsv"), start=1):
            group = groups[row["model"]]
            key = (int(row["bin"]), row["field"])
            require(key not in group and row["pass"] == "True", "failed or duplicate history cell")
            group[key] = (n, row)
        require(groups.keys() == set(details["profiles"]) and sum(map(len, groups.values())) == details["comparisons"]
                and not details["failed"], "incomplete history comparison")
        return groups, checks

    @cache
    def history_profile(self, name):
        base = self.root / "history"
        ref = base / "release" / (name + ".tsv")
        actual = base / ("tracer-" + name + ".out")
        release = list(table(ref))
        candidate = read(actual)[0]["points"]
        rows = self.history()[0][name]
        count = rows[-1, "length"][1]
        require(int(count["reference"]) == int(count["actual"]) == len(candidate) == len(release) > 0
                and len(rows) == 1 + sum(map(len, release)), "history grid size changed")
        worst = None
        unavailable = 0
        for i, row in enumerate(release):
            for field, raw in row.items():
                n, record = rows[i, field]
                r, s = float(raw), candidate[i][field]
                if math.isnan(r):
                    require(s is None and record["reference"] == record["actual"] == "nan",
                            f"history missing-data type changed {name}")
                    unavailable += 1
                    continue
                require(math.isfinite(r) and s is not None and math.isfinite(s) and
                        float(record["reference"]) == r and float(record["actual"]) == s and
                        float(record["absolute_error"]) == abs(s-r) <= 1e-10 * max(1, abs(r)),
                        f"history raw cell mismatch {name}, record {n}")
                if worst is None or abs(s-r) > worst["absolute_error"]:
                    worst = dict(record=n, field=field, bin=i, reference=r, observed=s, absolute_error=abs(s-r))
        return {"case": name, "bins": len(candidate), "checks": len(rows), "unavailable": unavailable,
                "largest": worst, "reference": self.file(ref), "candidate": self.file(actual),
                "commands": [self.process("history", tag) for tag in ("gui", "tracer-" + name, "sophy-" + name)]}

    @cache
    def aux_tests(self):
        tests = {}
        for path in sorted((self.source / "crates/trace").rglob("*.rs")):
            content = path.read_text()
            for found in re.finditer(r"#\[test\]\s*fn\s+(\w+)\(", content):
                tests[found[1]] = str(path.relative_to(self.source)) + ":" + str(content[:found.start()].count("\n")+1)
        return tests

    def trace_replay(self, key):
        replay = self.traces()[1][key]
        base = self.root / "trace-replay" / key
        require(replay["cli_status"] == 0 and replay["argv"][0] in self.build, "trace invocation failed")
        actual = {f.name: self.file(f)["sha256"] for f in base.iterdir()}
        require(actual == replay["files"] and {"cli.out", "cli.err"} <= actual.keys(), "trace replay hashes changed")
        return replay

    @cache
    def trace_events(self):
        return list(table(self.root / "trace-ref/ui/ui.tsv"))

    def ui_controls(self, name, entry):
        """Find actual action records, retaining locations and enabled/disabled states."""
        matched = []
        path = self.root / "trace-ref/ui/ui.tsv"

        def event(kinds, phase=None, label=None, value=None, n=None):
            found = []
            for i, e in enumerate(self.trace_events(), start=1):
                if e["kind"] not in kinds or (phase and e["phase"] not in phase):
                    continue
                if label and label.lower() != e["name"].rstrip(".").lower():
                    continue
                if value and e["value"] != value:
                    continue
                found.append({"record": i, **{k: e[k] for k in ("phase", "name", "kind", "enabled", "value")}})
            require(found and (n is None or len(found) == n), f"no unique original action for {name}, {label}")
            matched.extend(found)
            return found

        if entry.startswith(("File / ", "Edit / ", "Help / ")):
            label = "/".join(entry.split(" / ")[:2])
            rows = event({"menu"}, label=label, n=7)
            if name in ("CUT", "PASTE", "DELETE", "SELECT-ALL", "FIND"):
                require(all(r["enabled"] == "false" for r in rows), f"disabled action became active {label}")
            else:
                require(any(r["enabled"] == "true" for r in rows), f"inactive {label}")
        types = dict(REAL="real", INT="integer", CATEGORY="categorical", TIME="temporal")
        invokes = {
            "EST-FREQUENCY": ("estimates.bins", "50"), "EST-INTERVAL": ("estimates.display", "box and whisker"),
            "EST-VIOLIN": ("estimates.display", "violin"), "MARGINAL-SETUP": ("density.setup", "Setup"),
            "JOINT-SETUP": ("scatter.setup", "Setup"), "JOINT-SAMPLE": ("scatter", "Sample only"),
            "JOINT-ALL": ("scatter", "Sample only"), "JOINT-POINTS": ("scatter", "Draw as points"),
            "JOINT-ALPHA": ("scatter", "Use translucency"), "JOINT-POINT-MATRIX": ("matrix", "Show points"),
            "JOINT-VIOLIN": ("grouped.display", "violin"), "JOINT-GROUP": ("grouped.display", "box and whisker")}
        exports = {"MARGINAL-KDE": "KDE", "MARGINAL-HIST": "Histogram", "MARGINAL-BOX": "Box-and-whisker",
                   "MARGINAL-VIOLIN": "Violin", "MARGINAL-BAR": "category", "MARGINAL-MULTI": "paired",
                   "JOINT-ACROSS": "across", "JOINT-GRID-ACROSS": "across-matrix", "JOINT-MATRIX": "matrix",
                   "JOINT-SCATTER": "paired", "JOINT-BUBBLE": "discrete", "TRACE-BURN": "Show-Burn-in",
                   "TRACE-LINES": "Draw-line-plot", "TRACE-SAMPLE": "Sample-only", "TRACE-STATES": "single"}
        if name in invokes:
            phase, label = invokes[name]
            event({"invoke"}, {phase}, label=label)
        elif name in exports:
            event({"export"}, {exports[name]})
        elif name.startswith("TYPE-"):
            event({"change"}, {"type"}, value=types[name[5:]])
        elif name.startswith("LEGEND-"):
            event({"invoke"}, {"trace.legend", "density.legend"}, name[7:], n=2)
        elif name.startswith("COLOUR-"):
            value = {"TRACE": "Trace", "FILE": "Trace file", "BOTH": "Trace and Trace File"}[name[7:]]
            event({"invoke"}, {"trace.color", "density.color"}, value, n=2)
        elif name in ("RAW-EXPORT", "TABLE", "PDF"):
            event({"file"}, {"single"}, name.split("-")[0])
        elif name in ("RENAME", "PER-CHAIN", "BURNIN", "COMBINED"):
            event({"cell"}, {"multiple", "combined", "single"})
        elif name.startswith("FILTER"):
            event({"action"}, {"conditional"}, "Remove All Filters" if name == "FILTER-CLEAR" else "Apply Filter Changes")
        elif name in ("TEMPORAL", "ADD-MODEL", "ADD-SKYLINE", "ADD-DENSITY", "PREFERENCES"):
            dialog = {"TEMPORAL": "temporal", "ADD-MODEL": "addDemographic", "ADD-SKYLINE": "addSkyline",
                      "ADD-DENSITY": "addDensity", "PREFERENCES": "preferences"}
            event({"open"}, {"dialog"}, dialog[name])
        elif name in ("ABOUT", "WEBSITE", "HELP"):
            event({"about"} if name == "ABOUT" else {"URL"}, {"help"}, None if name == "ABOUT" else name)
        elif name in ("REMOVE", "IMPORT-MULTI", "COLUMNS"):
            event({"cell"}, {{"REMOVE": "removed", "IMPORT-MULTI": "multiple", "COLUMNS": "paired"}[name]})
        elif name in ("EXTENDED", "ADD-EXTENDED", "TRAIT"):
            method = {"EXTENDED": "getExtendedBayesianSkylineAction", "ADD-EXTENDED": "getAddExtendedBayesianSkylineAction",
                      "TRAIT": "getTraitThroughTimeAction"}[name]
            report = path.parents[1] / "jar-entries.tsv"
            methods = index(table(report), "method")
            require(int(methods[method]["calls"]) == 0 < int(methods["getAddBayesianSkylineAction"]["calls"]),
                    "inactive control or positive control changed")
            require(all(e["kind"] != "menu" or entry.split(" / ")[-1] not in e["name"]
                        for e in self.trace_events()), "disabled menu is active")
            return {"index": self.file(report), "method": methods[method], "menu": self.file(path)}
        return {"audit": self.file(path), "matched": matched}

    def estimate(self, key, output):
        """Check the exact field with the actual burn-in used by the invocation."""
        root = self.root / "trace-ref"
        rows = list(table(output))
        require(len(rows) == 1, "expected a single selected statistic")
        stats = rows[0]
        if set(stats) & {"mode", "mode_frequency", "mode_probability", "unique", "frequencies", "credible95", "complement95"}:
            source = list(table(root / "ui.log"))
            removed = int(source[-1]["state"]) // 10 // (int(source[1]["state"]) - int(source[0]["state"]))
            values = [r["category"] for r in source[removed:]]
            counts = Counter(values)
            mode, maximum = counts.most_common(1)[0]
            cumulative = 0
            included, excluded = [], []
            for label, count in counts.most_common():
                (included if cumulative < 0.95 * len(values) else excluded).append(label)
                cumulative += count
            levels = dict.fromkeys(r["category"] for r in source)
            truth = dict(mode=mode, mode_frequency=maximum, mode_probability=maximum / len(values), unique=len(counts),
                         frequencies=[dict(label=v, frequency=counts[v], probability=counts[v]/len(values))
                                      for v in levels if counts[v]],
                         credible95=included, complement95=excluded)
            actual = {k: v if k == "mode" else json.loads(v) for k, v in stats.items()}
            require(all(truth[k] == v for k, v in actual.items()), f"category enumeration {key}")
            return dict(oracle="independent categorical enumeration", removed=removed, count=len(values),
                        reference={k: truth[k] for k in stats}, actual=actual, comparison="exact")
        source = root / "ui/default.tsv"
        summary = index(table(source), "column")["theta"]
        expected, actual = {}, {}
        for k, raw in stats.items():
            fields = [k + "_low", k + "_high"] if k == "hpd95" else [k]
            values = json.loads(raw) if k == "hpd95" else [float(raw)]
            require(len(values) == len(fields), "wrong interval endpoints")
            for field, value in zip(fields, values):
                r = float(summary[field])
                bound = 0 if k == "count" else (1e-6 * abs(r) if k in DIAGNOSTICS and r else 1e-10 * max(1, abs(r)))
                require(abs(value-r) <= bound, f"retained statistic differs {field}")
                expected[field] = r
                actual[field] = value
        return dict(oracle=self.file(source), count=int(summary["count"]), reference=expected, actual=actual)

    def trace_case(self, entry):
        key = entry["id"]
        name = key.removeprefix("UP-TRACER-")
        trace = self.root / "trace-ref"
        base = self.root / "trace-replay" / key
        replay = self.trace_replay(key)
        result = {"case": key, "record": self.file(self.root / "trace-replay/cases.jsonl"), "replay": replay,
                  "exceptions": [], "commands": [], "comparisons": [], "history": [], "rust_test_locations": {}}
        groups, _ = self.traces()
        cmd_index = self.command_index("trace-ref")
        tags = set()
        cmds = set()
        history = set()
        hist_checks = []
        if replay["argv"][1] == "demography":
            models, checks = self.history()
            history.update(k for k in entry["tests"] if k in models)
            hist_checks = [k for k in entry["tests"] if k in checks]
            if name == "SKYLINE-TREES":
                history.add("skyline")
            if not history or name.startswith(("TEMPORAL", "ADD-", "TIME-")):
                history.add("constant")
            result["history"] = [self.history_profile(k) for k in sorted(history)]
            result["controls"] = [checks[k] for k in hist_checks]
            result["records"] = [self.file(self.root / "history" / n) for n in
                                 ("checks.tsv", "comparisons.tsv", "release/analysis.tsv", "summary.json")]
            result["inputs"] = [self.file(self.root / "history" / n) for n in ("history.log", "history.trees")]
            # Explicit common grids and temporal overlays have the same time
            # coordinates as the individual release runs. Check all layers.
            if name.startswith(("MODEL-", "ADD-")) or name == "TEMPORAL":
                series = read(base / "cli.out")
                for layer in series:
                    model = layer["model"]
                    require(model in history, f"unmatched temporal overlay {key}")
                    release = read(self.root / "history" / ("tracer-" + model + ".out"))[0]["points"]
                    require(layer["points"] == release, "overlay or profile differs from the verified release grid")
                require(len(series) == len(history), "missing temporal overlay")
                result["matching_grids"] = [layer["model"] for layer in series]
        for test in entry["tests"]:
            if test in self.aux_tests():
                result["rust_test_locations"][test] = self.aux_tests()[test]
                continue
            if test in history or test in hist_checks:
                continue
            if test in cmd_index:
                cmds.add(test)
            case = test.removesuffix("-rust")
            if case.startswith(("gui.default", "gui.explicit")):
                case = "gui-" + case.split(".")[1]
            elif case.startswith(("gui.", "gui-filter", "gui-multi")):
                case = "gui"
            elif case == "panel-scatter-full":
                case = "panel-scatter"
            if case in groups:
                tags.add(case)
            elif case not in ("fx-short-label", "x-marginal-missing"):
                raise Invalid(f"no original evidence for {test}")
        if key.startswith(("UP-X-AN-", "UP-FX-AN-")) and "--help" not in replay["argv"]:
            # The native formatted table is rounded. Link the matching
            # nonzero-start API test as well as each literal option spelling.
            profile = "beastx" if key.startswith("UP-X-") else "beast2"
            tags.add(profile + ("-6" if "2500" in replay["argv"] else "-5"))
        if entry["reference"] == "tracer":
            result["ui"] = self.ui_controls(name, entry["entry"])
            if not history:
                cmds.add("gui")
                if "--help" not in replay["argv"]:
                    tags.add("gui-default")
                    if "first.log" in entry["cli"]:
                        tags.add("tracer-5")
                    if name in ("PER-CHAIN", "COMBINED"):
                        tags.add("across")
                    if name.startswith("EST-") and "--fields" in replay["argv"]:
                        result["selected_estimate"] = self.estimate(key, base / "cli.out")
                if name in ("EXTENDED", "ADD-EXTENDED", "TRAIT"):
                    cmds.add("jar-all")
                    result["exceptions"].append("unreachable_control")
                if name in ("CUT", "PASTE", "DELETE", "SELECT-ALL", "FIND"):
                    result["exceptions"].append("disabled_edit_action")
                files = {"RAW-EXPORT": ["raw.tsv"], "TABLE": ["table.tsv", "single-3.tsv"], "PDF": ["chart.pdf"],
                         "RELOAD": ["reloaded.tsv", "explicit.tsv"], "FILTER-CLEAR": ["cleared.tsv", "explicit.tsv"],
                         "COMBINED": ["combined.tsv"], "FILTER-AND": ["multi-filter.error", "multi-filter.stale.tsv"],
                         "FILTER-SET": ["multi-filter.error"], "MARGINAL-KDE": ["single-1.tsv"],
                         "MARGINAL-HIST": ["Histogram-1.tsv"], "MARGINAL-VIOLIN": ["Violin-1.tsv"],
                         "MARGINAL-BAR": ["category-1.tsv"], "JOINT-MATRIX": ["matrix-plots.tsv"],
                         "JOINT-GRID-ACROSS": ["across-matrix-plots.tsv"]}
                result["ui"]["files"] = [self.file(trace / "ui" / f) for f in files.get(name, [])]
                if name in ("RELOAD", "TABLE", "FILTER-CLEAR"):
                    require(len({r["sha256"] for r in result["ui"]["files"]}) == 1, "UI table equality changed")
                if name == "RENAME":
                    require(read(base / "cli.out")[0]["source_column"] == "theta", "missing source name")
                    if "IndexOutOfBoundsException" in (trace / "rename.out").read_text():
                        result["exceptions"].append("stale_panel_index")
                if name in ("EMBEDDED", "EMBEDDED-EXIT"):
                    result["exceptions"].append("embedded_burnin_reset")
                if name in ("MARGINAL-BOX", "JOINT-GROUP"):
                    require(any(e["phase"] == ("grouped" if name == "JOINT-GROUP" else "Box-and-whisker")
                                and "NullPointerException" in e["details"] for e in self.trace_events()),
                            "missing original table exception")
                    result["exceptions"].append("upstream_table_exception")
                if name == "RAW-EXPORT":
                    actual = list(table(trace / "ui/raw.tsv"))
                    original = list(table(trace / "ui.log"))
                    require(len(actual) == 1 and len(original) == 90, "original raw export behavior changed")
                    result["exceptions"].append("upstream_raw_truncation")
                if name in ("FILTER-SET", "FILTER-AND"):
                    result["exceptions"].append("upstream_filter_cache")
        for tag in sorted(tags):
            result["comparisons"].append(self.trace_difference(tag))
            cmds.update(k for k in (tag, tag + "-rust") if k in cmd_index)
            if tag.startswith("panel-"):
                cmds.update({tag + "-fonts", tag + "-text", "gui", tag + "-titled",
                             tag + "-titled-fonts", tag + "-titled-text"})
        if "fx-short-label" in cmds:
            require("StringIndexOutOfBoundsException" in (trace / "fx-short-label.err").read_text()
                    + (trace / "fx-short-label.out").read_text(), "short-label exception not reproduced")
            result["exceptions"].append("upstream_short_label")
        if "x-marginal-missing" in cmds:
            require("TraceException" in (trace / "x-marginal-missing.err").read_text(), "missing column not tested")
            result["exceptions"].append("missing_marginal_column")
        for tag, label in {"x-s-ambiguous": "ambiguous_short_option", "x-std-invalid": "unregistered_option",
                           "x-burn-excess": "burnin_exceeds_chain", "fx-excess": "burnin_exceeds_chain",
                           "fx-tag-missing": "missing_tag"}.items():
            if tag in cmds:
                result["exceptions"].append(label)
        if tags:
            result["differences"] = self.file(trace / "differences.tsv")
        if cmds:
            result["commands"] = [self.process("trace-ref", k) for k in sorted(cmds)]
            result["summary"] = self.file(trace / "summary.json")
            inputs = read(trace / "summary.json")["inputs"]
            used = {arg for cmd in result["commands"] for arg in cmd["argv"]} | set(replay["argv"])
            result.setdefault("inputs", []).extend(self.file(p, digest) for p, digest in inputs.items() if p in used)
            if "beastx-3" in cmds:
                result["bootstrap_indices"] = self.file(trace / "bootstrap.tsv")
        require(result["comparisons"] or result["history"], f"no release comparison {key}")
        return replay, result

    def bridge(self, tool, case, row, pty):
        """Connect the numerical oracle invocation to all three replay hosts."""
        base = self.root / "pty" / case
        rec = read(base / "case.json")
        if tool == "tree":
            source_args = row["sophy_argv"]
        elif tool == "io":
            source_args = row.get("sophy", {}).get("argv", [])[1:]
        else:
            source_args = row["argv"][1:]
        require(rec["source_arguments"] == source_args and row["discovery_ids"] == rec["discovery_ids"],
                f"terminal input differs from oracle {case}")
        if pty["classification"] != "identical_exports":
            require(not (pty.get("outputs") or {}).get("cli"), "unsafe partial output")
            return {"verified": pty["classification"]}
        exports = pty["outputs"]["cli"]
        if tool == "trace":
            expected = {name: digest for name, digest in row["files"].items()
                        if name not in ("request.json", "tui.json", "cli.err")
                        and digest != sha(b"")}
        elif tool == "tree":
            expected = {str(f): self.file(f)["sha256"] for f in [row["output"], *row["auxiliary"]]}
        else:
            expected = {item["path"]: item["sha256"] for name, item in row["artifacts"].items()
                        if name in ("sophy.log", "sophy.trees", "mapping.tsv")}
        require(expected and len(exports) == len(expected), f"unexpected host export count {case}")
        links = {}
        for name, digest in exports.items():
            matches = [k for k, v in expected.items() if v == digest]
            rule = "exact"
            if not matches and tool == "trace" and case.startswith("UP-X-AN-") and name == "main.out":
                # The CLI oracle redacts the project prefix in X native short reports.
                # Do not change any parameter, precision or other path component.
                raw = (base / "cli" / name).read_bytes()
                prefix = str(self.source).encode() + b"/"
                rows = raw.splitlines(keepends=True)
                redacted = b"".join(b"./" + line[len(prefix):] if line.startswith(prefix) else line for line in rows)
                require(raw != redacted and raw.startswith(b"file\t"), "unexpected path redaction")
                matches = [k for k, v in expected.items() if v == sha(redacted)]
                rule = "CLI stdout project prefix redaction only"
            require(bool(matches), f"oracle and host bytes differ {case}/{name}")
            actual = matches[0]
            links[name] = {"oracle_path": actual, "rule": rule, "sha256": expected.pop(actual)}
        require(not expected, "unmatched oracle output")
        return links

    def run_entry(self, entry, output):
        tool, key = entry["tool"], entry["id"]
        stages = ["sources", "pty"]
        if tool == "trace":
            stages.extend(["trace", "replay"])
            if entry["cli"].startswith("sophy demography"):
                stages.append("history")
        elif tool == "io":
            stages.extend(["io", "inventory"])
            output["inventory"] = self.file(self.root / "inventory.json")
            if key.endswith(("-DECIMAL", "-SCALE", "-SCALED", "-D")) or "--decimal" in entry["cli"]:
                stages.append("decimal")
                output["decimal"] = self.decimal(key.split("-")[1])
        else:
            stages.append("tree")
            output["manifest"] = self.file(self.root / "tree-ref/manifest.json")
        output["versions"] = self.reference(entry["reference"], entry["source"])
        output["drivers"] = {}
        output["oracles"] = {}
        output["hosts"] = {}
        output["oracle_to_hosts"] = {}
        cases = [key] if tool == "trace" else entry["tests"]
        for case in cases:
            if tool == "trace":
                row, evidence = self.trace_case(entry)
            elif tool == "io":
                row, evidence = self.io_case(case)
            else:
                row, evidence = self.tree_case(case)
            require(key in row["discovery_ids"], f"oracle does not claim {key} via {case}")
            output["oracles"][case] = evidence
            host = self.pty(case)
            output["hosts"][case] = host
            output["oracle_to_hosts"][case] = self.bridge(tool, case, row, host)
        require(self.terminal[key] == set(cases), f"extra or missing replay case for {key}")
        for label in stages:
            output["drivers"][label] = self.stage(label)
        output["exceptions"] = sorted({code for proof in output["oracles"].values() for code in proof["exceptions"]})
        return output


def conditions(entry):
    """Derive prerequisites and tested boundaries when the upstream matrix has no dedicated column."""
    key, tests = entry["id"], entry["tests"]
    if entry["tool"] == "io":
        cases = [IO_CASES[t] for t in tests]
        positive = [c for c in cases if c.expect not in ("empty", "incompatible", "conflict", "missing-particle")]
        types = {"NEXUS 后验树" if any(n.endswith(".trees") for n in c.inputs) else "参数日志"
                 for c in positive if c.expect not in ("help", "cancel")}
        entry["prerequisites"] = "、".join(sorted(types)) or "原版命令或空白窗口"
        entry["boundary"] = " / ".join(sorted({c.expect for c in cases})) + " / " + entry["default"]
    elif entry["tool"] == "trace":
        cli = entry["cli"]
        if "--help" in cli or cli.startswith("sophy tui"):
            pre = "可启动原版界面或查看帮助"
        elif cli.startswith("sophy demography"):
            pre = "匹配的参数列和相同原状态的后验树" if "--trees" in cli else "模型需要的参数列及时间范围"
        elif "second.log" in cli:
            pre = "两份日志，按输入文件和原状态区分"
        elif "directory/" in cli:
            pre = "可读的合成日志目录"
        elif "--column" in cli:
            args = shlex.split(cli)
            pre = "已导入日志，选择列 " + ", ".join(args[i + 1] for i, v in enumerate(args) if v == "--column")
        else:
            pre = "可读日志和有效采样状态"
        entry["prerequisites"] = pre
        if key.startswith("UP-TRACER-"):
            entry["boundary"] = ("时间网格首尾、空区间和有效样本" if cli.startswith("sophy demography") else
                                 "控件启用条件及实际选择状态" if entry["category"] == "interface" else
                                 "默认和显式烧入、参数类型或面板选择")
        else:
            entry["boundary"] = "参照命令拼写及返回行为" if "--help" in cli else "非零起始状态的取整及各版本原始结果"


def safe_failure(err, source):
    if isinstance(err, (OSError, Invalid, KeyError)):
        message = str(err).replace(str(source), ".").replace(str(Path.home()), "<home>")
    else:
        message = "invalid source record or inconsistent comparison"
    text = re.sub(r"[\n\t\r]+", " ", message)[:200]
    return type(err).__name__ + " " + ("unsafe path" if BAD_PATH.search(text) else text)


def unavailable(entries, source):
    rows = []
    for path in (source / "docs/trace-unreachable.tsv", Path(__file__).resolve().parents[1] / "docs/entry-unreachable.tsv"):
        for r in table(path, UNREACHABLE):
            require(r["id"] in entries and all(r.values()), "unmapped unavailable entry")
            rows.append(r)
    require(len(set((r["id"], r["entry"]) for r in rows)) == len(rows), "duplicate unavailable entry")
    return rows


def totals(rows, column):
    result = {}
    for key in sorted({r[column] for r in rows}):
        group = [r for r in rows if r[column] == key]
        result[key] = {"entries": len(group), "passed": sum(r["status"] == "PASS" for r in group),
                       "failed": sum(r["status"] != "PASS" for r in group)}
    return result


def compile_reports(source, root, reports, binaries=()):
    require(source in root.parents and root == root.resolve() and not reports.is_relative_to(root),
            "use a local oracle root distinct from generated reports")
    entries = catalogue(source)
    unavailable_rows = unavailable(entries, source)
    reports.mkdir(parents=True, exist_ok=True)
    discovery = write_table(reports / "discovery.tsv", DISCOVERY, entries.values())
    inactive = write_table(reports / "unreachable.tsv", UNREACHABLE, unavailable_rows)
    audit = None
    setup_error = None
    verifier = {"script": "tools/entry_evidence.py", "sha256": sha(Path(__file__).read_bytes()),
                "python": ".".join(map(str, sys.version_info[:3]))}
    try:
        audit = Audit(source, root, entries, binaries)
    except (OSError, ValueError, KeyError, TypeError, IndexError, csv.Error) as err:
        setup_error = safe_failure(err, source)
    commit = audit.commit if audit else "UNVERIFIED"
    index_rows = []
    failures = Counter()
    evidence_hashes = set()
    per_exception = Counter()
    scope_counts = Counter()
    keys_by_status = defaultdict(set)
    example_failures = {}
    for key, row in entries.items():
        conditions(row)
        record = {"id": key, "commit": commit, "entry": row, "verifier": verifier, "discovery_sha256": discovery, "criteria": LIMITS,
                  "environment": audit.env if audit else {}, "status": "FAIL",
                  "availability": [r for r in unavailable_rows if r["id"] == key],
                  "scope": "release interfaces, full precision or independent oracle, CLI, Rust core and PTY"}
        try:
            if setup_error:
                raise Invalid(setup_error)
            audit.run_entry(row, record)
            require(not BAD_PATH.search(encode(record)), "private path in evidence")
            record["status"] = "PASS"
        except (OSError, ValueError, KeyError, TypeError, IndexError, csv.Error, ArithmeticError) as err:
            failure = safe_failure(err, source)
            try:
                safe = not BAD_PATH.search(encode(record))
            except (ValueError, TypeError):
                safe = False
            if not safe:
                record = {"id": key, "commit": commit, "status": "FAIL", "reason": "non-portable evidence"}
            record["failure"] = failure
            failures[failure] += 1
            example_failures.setdefault(failure, key)
        path = reports / "evidence" / "entry" / (key + ".json")
        digest = write(path, encode(record))
        require(digest not in evidence_hashes, f"duplicate entry content {key}")
        evidence_hashes.add(digest)
        per_exception.update(record.get("exceptions", []))
        if record["status"] == "PASS":
            for case, host in record["hosts"].items():
                keys_by_status[host["classification"]].add(case)
        version = {"tracer": "tracer", "beast2": "beast2-app", "beastx": "beastx"}[row["reference"].split("-")[0]]
        scope_counts[record["status"]] += 1
        index_rows.append({**row, "tests": ",".join(row["tests"]), "status": record["status"], "commit": commit,
                           "version": audit.releases[version]["version"] if audit else "unverified",
                           "evidence": str(path.relative_to(source) if source in path.parents else path.relative_to(reports.parent)),
                           "sha256": digest, "oracle_cases": ",".join(record.get("oracles", {})) or "-",
                           "pty_cases": ",".join(record.get("hosts", {})) or "-",
                           "exceptions": ",".join(record.get("exceptions", [])) or "-", "failure": record.get("failure", "-")})
    matrix = write_table(reports / "entries.tsv", ENTRIES, index_rows)
    summary = {"commit": commit, "verifier": verifier, "status": "FAIL" if failures else "PASS", "total": len(index_rows),
               "passed": scope_counts["PASS"], "failed": scope_counts["FAIL"], "groups": totals(index_rows, "reference"),
               "categories": totals(index_rows, "category"), "unique_replay_cases": {k: len(v) for k, v in keys_by_status.items()},
               "scope": "discovered release entries only. Excludes the 97 seed IDs, GUI and engineering gates",
               "unavailable_annotations": dict(Counter(r["scope"] for r in unavailable_rows)),
               "entries_with_exception_by_type": dict(per_exception),
               "failures": {reason: {"entries": n, "first_id": example_failures[reason]} for reason, n in failures.items()},
               "discovery_sha256": discovery, "entries_sha256": matrix, "unreachable_sha256": inactive}
    write(reports / "entry-summary.json", encode(summary))
    return summary


def negative_controls(source, root, reports, binaries):
    """Feed a changed stream to one reader at a time. No file in the run is changed."""
    from io import BytesIO, StringIO
    from unittest.mock import patch

    def change_number(pattern):
        def edit(raw):
            modified = re.sub(pattern, lambda m: m[1] + b"999999.125", raw, count=1)
            require(raw != modified, "negative control could not locate its test field")
            return modified
        return edit

    def change_thin(raw):
        obj = json.loads(raw)
        obj["thin"] += 1
        return encode(obj).encode()

    tests = [
        ("UP-X-AN-DEFAULT", "trace-ref/beastx-5.out",
         change_number(rb"(?m)^(RESULT\t[^\t]+\t\d+\t)[^\t]+"), "trace oracle error"),
        ("UP-TRACER-MARGINAL-KDE", "trace-ref/panel-kde.tsv",
         change_number(rb"(?m)^((?:kde\t[^\n\t]*\t(?:[^\n\t]*\t){4}))[^\t]+"), "panel coordinates differ"),
        ("UP-X-AN-INPUT", "pty/UP-X-AN-INPUT/tui.json", change_thin, "non-equivalent request"),
        ("UP-X-AN-INPUT", "pty/UP-X-AN-INPUT/frame-00.txt", None, "wrong SHA256"),
        ("UP-TRACER-PDF", "pty/UP-TRACER-PDF/core/pdf.pdf", None, "core export mismatch"),
        ("UP-TRACER-MODEL-01", "history/tracer-constant.out", None, "wrong SHA256"),
        ("UP-X-COMB-CLI-INPUT", "io/X-pair/mapping.tsv", None, "wrong SHA256"),
        ("UP-X-TREE-DEFAULT", "tree-ref/X-DEFAULT/sophy.tree", None, "wrong SHA256"),
    ]
    entries = catalogue(source)
    original = Path.open
    controls = []
    for key, relative, edit, expected in tests:
        for method in vars(Audit).values():
            if hasattr(method, "cache_clear"):
                method.cache_clear()
        path = root / relative
        raw = path.read_bytes()
        modified = edit(raw) if edit is not None else raw + b"!"
        require(sha(raw) != sha(modified), "negative control must change the stream")

        def redirect(p, mode="r", *args, **kwargs):
            if p != path:
                return original(p, mode, *args, **kwargs)
            require(mode in ("rb", "r"), "attempt to write a raw artifact")
            return BytesIO(modified) if mode == "rb" else StringIO(modified.decode("utf-8"))

        with patch.object(Path, "open", redirect):
            try:
                Audit(source, root, entries, binaries).run_entry(entries[key], {})
            except Invalid as exc:
                require(expected in str(exc), f"wrong rejection for fault in {relative}")
            else:
                raise Invalid(f"fault not detected in {relative}")
        require(path.read_bytes() == raw, "original artifact modified during negative test")
        controls.append({"id": key, "artifact": relative, "expected_rejection": expected, "status": "detected",
                         "sha256": sha(raw), "mutated_sha256": sha(modified), "original_unchanged": True})
    write(reports / "entry-negative.json", encode({"status": "PASS", "cases": controls}))
    print(f"{len(controls)}/{len(tests)} corrupted streams rejected with original files unchanged")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=Path.cwd(), help="project containing inputs and frozen references")
    parser.add_argument("--root", type=Path, required=True, help="completed oracle run relative to --source")
    parser.add_argument("--reports", type=Path, default=Path("reports"), help="output directory relative to current working directory")
    parser.add_argument("--binary", type=Path, action="append", default=[],
                        help="preserved copy of a relocated executable, verified by its recorded SHA256")
    parser.add_argument("--negative-controls", action="store_true",
                        help="also inject eight faults into independent in-memory copies after a successful audit")
    args = parser.parse_args()
    source = args.source.resolve()
    results = compile_reports(source, source / args.root, args.reports.resolve(), args.binary)
    print(f"{results['passed']}/{results['total']} upstream entries, {results['failed']} failed")
    for error, detail in list(results["failures"].items())[:12]:
        print(f"{detail['entries']} failures, first {detail['first_id']} | {error}")
    if args.negative_controls and not results["failed"]:
        try:
            negative_controls(source, source / args.root, args.reports.resolve(), args.binary)
        except (OSError, ValueError, TypeError, IndexError, KeyError, csv.Error) as exc:
            results.update(status="FAIL", negative_controls=safe_failure(exc, source))
            write(args.reports.resolve() / "entry-summary.json", encode(results))
            return 1
        results["negative_controls"] = {"status": "PASS", "sha256": sha((args.reports / "entry-negative.json").read_bytes())}
        write(args.reports.resolve() / "entry-summary.json", encode(results))
    return int(bool(results["failed"]))


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError, TypeError, KeyError, csv.Error) as error:
        sys.exit("INCOMPLETE | " + safe_failure(error, Path.cwd()))
