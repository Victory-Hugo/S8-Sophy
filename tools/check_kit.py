#!/usr/bin/env python3
"""Offline preflight. This does not run Sophy or certify any upstream release."""
import csv
import hashlib
import re
import sys
from fractions import Fraction
from pathlib import Path
from statistics import mean

ROOT = Path(__file__).resolve().parent.parent
FIX = ROOT / "tests/fixtures"


def require(condition, message):
    if not condition:
        raise ValueError(message)


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as stream:
        for buf in iter(lambda: stream.read(1048576), b""):
            h.update(buf)
    return h.hexdigest()


def read_table(path, template=None):
    with path.open(encoding="utf-8-sig", newline="") as f:
        data = csv.DictReader(f, delimiter="\t", strict=True)
        fields = data.fieldnames
        require(fields and len(set(fields)) == len(fields), f"bad header {path}")
        if template:
            require(fields == template.read_text(encoding="utf-8").strip().split("\t"),
                    f"header must match {template}")
        rows = list(data)
    for i, row in enumerate(rows, 2):
        require(None not in row and all(v and v.strip() for v in row.values()),
                f"incomplete row {path} line {i}")
    return rows


def index(rows, key="id"):
    result = {}
    for row in rows:
        k = row[key]
        require(k not in result and k == k.strip(), f"duplicate or invalid {key} {k!r}")
        result[k] = row
    return result


def manifests():
    frozen = {}
    for line in (ROOT / "KIT.sha256").read_text(encoding="utf-8").splitlines():
        h, name = line.split("  ", 1)
        p = ROOT / name
        require(name not in frozen and ROOT in p.resolve().parents and not p.is_symlink(),
                f"manifest path {name}")
        require(p.is_file() and digest(p) == h, f"missing or changed {name}")
        frozen[name] = h
    required = {"README.md", "TASKS.md", "AGENTS.md", "START.txt", ".gitignore",
                "tools/check_kit.py", "tools/check_release.py", "specs/references.tsv",
                "specs/requirements.tsv", "specs/benchmarks.tsv"}
    require(required <= frozen.keys(), "incomplete kit manifest")
    for n in range(8):
        require(any(k.startswith(f"tasks/{n:02d}-") for k in frozen), f"missing task {n}")
    require(sum(k.startswith("tests/fixtures/") for k in frozen) == 15, "fixture count")
    return len(frozen)


def check_logs():
    stats = read_table(FIX / "expected-statistics.tsv")
    burn = read_table(FIX / "expected-burnin.tsv")
    require(len(stats) == 8 and len(burn) == 6, "log cases")
    for r in stats + burn:
        data = read_table(FIX / "inputs" / r["input"])
        x = [Fraction(t["x"]) for t in data]
        expected = r["profile"]
        require(expected in {"X", "FX"}, str(r))
        n = len(x)
        if "x_median" in r:
            x.sort()
            require(int(r["burnin_samples"]) == 0, "stat fixture burn-in")
            m = (n - 1) // 2 if expected == "X" else n // 2
            width = ((95 * n + 50) // 100 if expected == "X"
                     else (95 * (n - 1)) // 100 + 1)
            j = min(range(n - width + 1), key=lambda i: x[i + width - 1] - x[i])
            actual = x[m], x[j], x[j + width - 1]
            require(actual == tuple(Fraction(r[k]) for k in
                    ("x_median", "x_hpd95_low", "x_hpd95_high")), str(r))
        else:
            removed = (n * int(r["burnin_percent"]) + (50 if expected == "X" else 0)) // 100
            actual = n, removed, n - removed, int(data[removed]["state"])
            require(actual == tuple(int(r[k]) for k in
                    ("input_count", "removed_count", "retained_count", "first_source_state")), str(r))
    return len(stats) + len(burn)


def four_tip_trees(file):
    # Intentionally restricted to the supplied two-cherry, integer fixtures.
    s = (FIX / "inputs" / file).read_text(encoding="utf-8")
    names = dict(re.findall(r"(\d+) ([A-D])\b", s))
    pair = r"\((\d+):(\d+),(\d+):(\d+)\):(\d+)"
    pattern = r"tree STATE_(\d+) = \[&R\] \((" + pair + "),(" + pair + r")\);"
    rows = []
    for match in re.finditer(pattern, s):
        heights = {}
        roots = set()
        for i in (3, 9):
            a, h, b, h2, parent = match.group(*range(i, i + 5))
            require(h == h2, f"unequal tips {file}")
            heights["".join(sorted([names[a], names[b]]))] = int(h)
            roots.add(int(h) + int(parent))
        require(len(roots) == 1 and sorted("".join(heights)) == list("ABCD"), file)
        heights["ABCD"] = roots.pop()
        rows.append((int(match[1]), heights))
    require(len(rows) == s.count("tree STATE_"), f"unparsed tree {file}")
    return rows


def check_trees():
    trees = four_tip_trees("all.trees")
    split = four_tip_trees("part1.trees") + four_tip_trees("part2.trees")
    require(len(trees) == 5 and trees == split, "tree shards or labels")
    rows = read_table(FIX / "expected-trees.tsv")
    actual_clades = set().union(*(set(t) for _, t in trees))
    require(set(index(rows, "clade")) == actual_clades and len(rows) == 5, "tree clades")
    count = {c: sum(c in t for _, t in trees) for c in actual_clades}
    def score(row):
        result = 1
        for clade in row[1]:
            result *= count[clade]
        return result
    winner = max(trees, key=score)[1]
    for r in rows:
        c = r["clade"]
        cond = [Fraction(t[c]) for _, t in trees if c in t]
        ca = [Fraction(t.get(c, t["ABCD"])) for _, t in trees]
        actual = len(cond), len(trees), Fraction(len(cond), len(trees)), mean(cond), mean(ca), int(c in winner)
        require(actual == tuple(Fraction(r[k]) for k in
                ("count", "total", "support", "mean_height_when_present", "mean_mrca_all_trees", "on_mcc")), str(r))
    return len(rows)


def check():
    n = manifests()
    refs = index(read_table(ROOT / "specs/references.tsv"))
    require(len(refs) == 5 and all(re.fullmatch("[0-9a-f]{40}", r["commit"])
                                   for r in refs.values()), "reference commits")
    req = index(read_table(ROOT / "specs/requirements.tsv"))
    bench = index(read_table(ROOT / "specs/benchmarks.tsv"), "case")
    require(len(req) == 97 and len(bench) == 9, "seed specification count")
    cases = check_logs() + check_trees()
    print(f"KIT OK | {n} files | {len(refs)} references | {len(req)} requirements | "
          f"{len(bench)} benchmark groups | {cases} recomputed fixture rows")
    print("Kit integrity only. No Sophy implementation or upstream execution certified.")


if __name__ == "__main__":
    try:
        check()
    except (OSError, ValueError, KeyError, IndexError, csv.Error, ZeroDivisionError) as exc:
        sys.exit(f"KIT FAILED | {exc}")
