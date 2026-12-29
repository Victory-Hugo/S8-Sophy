#!/usr/bin/env python3
"""Recompute the structural and numerical gates, not scientific correctness."""
import csv
import re
import subprocess
import sys
from decimal import Decimal, InvalidOperation
from fractions import Fraction
from statistics import median

from check_kit import ROOT, digest, index, read_table, require

SPECS = ROOT / "specs"
REPORT = ROOT / "reports"
SOURCES = {"tracer"} | {b + "-" + cmd for b in ("beastx", "beast2")
                        for cmd in ("analyse", "combine", "annotate")}


def git(*args):
    return subprocess.check_output(["git", "-C", str(ROOT), *args],
                                   text=True, stderr=subprocess.STDOUT).strip()


def snapshot():
    from pathlib import Path
    require(Path(git("rev-parse", "--show-toplevel")).resolve() == ROOT, "use a project Git root")
    head = git("rev-parse", "HEAD")
    require(re.fullmatch(r"[a-f0-9]{40}|[a-f0-9]{64}", head), "invalid Git HEAD")
    require(not git("status", "--porcelain", "--untracked-files=normal"),
            "candidate worktree contains changes")
    for name in ("Cargo.toml", "Cargo.lock"):
        require((ROOT / name).is_file() and git("ls-files", "--", name) == name,
                f"missing tracked {name}")
    for line in (ROOT / "KIT.sha256").read_text(encoding="utf-8").splitlines():
        h, path = line.split("  ", 1)
        if path.startswith(("specs/", "tools/", "tests/fixtures/", "tasks/")):
            require(digest(ROOT / path) == h, f"changed handoff baseline {path}")
    return head


def table(name):
    return read_table(REPORT / name, SPECS / "templates" / name)


def evidence(row, head, used):
    require(head == row["commit"], "candidate commit mismatch")
    rel = row["evidence"]
    path = ROOT / rel
    base = (REPORT / "evidence").resolve()
    require(rel.startswith("reports/evidence/") and ".." not in path.parts
            and base == ROOT / "reports/evidence" and base in path.resolve().parents
            and not path.is_symlink() and path.is_file() and path.stat().st_size > 0,
            f"invalid evidence {rel}")
    require(digest(path) == row["sha256"], f"evidence hash mismatch {rel}")
    require(row["sha256"] not in used, f"reused evidence {rel}")
    used.add(row["sha256"])


def positive(value):
    require(re.fullmatch(r"[0-9]+(?:\.[0-9]+)?(?:[Ee][+-]?[0-9]{1,3})?", value),
            f"invalid measurement {value!r}")
    x = Decimal(value)
    require(x.is_finite() and x > 0, f"measurement must be positive {value!r}")
    return Fraction(x)


def integer(value):
    require(re.fullmatch("[1-9][0-9]*", value), f"invalid count {value!r}")
    return int(value)


def coverage(head, used):
    seed = index(read_table(SPECS / "requirements.tsv"))
    expanded = index(table("discovery.tsv"))
    require(len(seed) == 97 and not (seed.keys() & expanded.keys()), "seed or discovery IDs")
    require(all(re.fullmatch(r"UP-[A-Za-z0-9_.-]+", k) for k in expanded), "invalid UP- ID")
    require({r["reference"] for r in expanded.values()} == SOURCES, "reference groups incomplete")
    keys = {(r["reference"], r["entry"], r["requirement"]) for r in expanded.values()}
    require(len(keys) == len(expanded), "duplicate discovery entry")
    for ref in sorted(SOURCES):
        require(sum(v["reference"] == ref for v in expanded.values()) > 1,
                f"expand individual options for {ref}")
    expected = seed.keys() | expanded.keys()
    got = index(table("coverage.tsv"))
    require(got.keys() == expected, f"coverage mismatch, missing {sorted(expected - got.keys())[:10]}, "
            f"unexpected {sorted(got.keys() - expected)[:10]}")
    for k, row in got.items():
        require(row["status"] == "PASS", f"{k} status {row['status']}")
        evidence(row, head, used)
    print(f"Coverage records checked | {len(seed)} seed + {len(expanded)} discovered")


def benchmarks(head, used):
    cases = index(read_table(SPECS / "benchmarks.tsv"), "case")
    require(len(cases) == 9, "benchmark registry incomplete")
    runs = {k: {} for k in cases}
    inputs = {}
    for row in table("benchmarks.tsv"):
        k = row["case"]
        require(k in cases and row["correct"] == "PASS", f"unknown or incorrect run {k}")
        trial = integer(row["trial"])
        require(trial not in runs[k], f"duplicate {k} trial {trial}")
        data = row["input_sha256"]
        require(re.fullmatch("[a-f0-9]{64}", data) and
                inputs.setdefault(cases[k]["workload"], data) == data, f"input mismatch {k}")
        evidence(row, head, used)
        runs[k][trial] = (positive(row["reference_s"]), positive(row["sophy_s"]),
                          integer(row["reference_rss_kib"]), integer(row["sophy_rss_kib"]))
    failed = []
    for k, case in cases.items():
        trials = runs[k]
        n = len(trials)
        require(n >= integer(case["min_trials"]) and sorted(trials) == list(range(1, n + 1)),
                f"missing trials for {k}")
        a, b, c, d = (median(list(map(Fraction, v))) for v in zip(*trials.values()))
        speed, rss = a / b, d / c
        ok = speed >= positive(case["min_speedup"]) and rss <= positive(case["max_rss_ratio"])
        print(f"{k} | pairs {n} | speedup {float(speed):.6g} | "
              f"RSS ratio {float(rss):.6g} | {'OK' if ok else 'FAIL'}")
        if not ok:
            failed.append(k)
    require(not failed, "thresholds failed " + ", ".join(failed))


def main():
    head = snapshot()
    used = set()
    coverage(head, used)
    benchmarks(head, used)
    print("RECORDS OK | " + head)
    print("This checks the submitted records only. Verify upstream completeness and raw evidence independently.")


if __name__ == "__main__":
    try:
        main()
    except subprocess.CalledProcessError as exc:
        sys.exit(f"RELEASE INCOMPLETE | {exc.output.strip()}")
    except (OSError, ValueError, KeyError, InvalidOperation, OverflowError, csv.Error) as exc:
        sys.exit(f"RELEASE INCOMPLETE | {exc}")
