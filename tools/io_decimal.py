#!/usr/bin/env python3
"""Audit decimal serialization against both release LogCombiners.

This offline verification utility generates only synthetic values. Every output
byte must agree, including the lexical sign of zero and the trailing tab of FX.
The independent Decimal diagnostic quantifies a mismatch without forgiving it.
"""

import argparse
import datetime as dt
import math
import platform
import random
import sys
from decimal import Decimal, localcontext
from itertools import zip_longest
from pathlib import Path

from io_cases import PRECISION
from io_compare import ROOT, UTC, Releases, execute, now, rel, save_json, sha
from io_oracle import require

SEED = 20261229
TRIALS = (
    ("X", "decimal", ["-decimal"]),
    ("FX", "decimal", ["-decimal"]),
    ("X", "scaled", ["-scale", "3"]),
    ("X", "both", ["-scale", "3", "-decimal"]),
    ("X", "subnormal", ["-scale", "1"]),
)


def spelling(value):
    return f"{value:.18E}".replace("E+", "E")


def corpus():
    yield from PRECISION
    rng = random.Random(SEED)
    for _ in range(4096):
        p = rng.choice([-15, -12, -4, 0, 0, 0, 2, 4, 6, 8, 10, 12, 14, 15, 16, 17, 19, 24,
                        rng.randrange(-270, 270)])
        sign = rng.choice(["", "-"])
        yield f"{sign}{rng.randrange(1, 10)}.{rng.randrange(10**18):018d}E{p}"
    for values in (map(lambda i: math.ldexp(1., i), range(-1074, 1022)),
                   map(lambda i: 10.**i, range(-323, 308))):
        for value in values:
            for x in (value, math.nextafter(value, 0), math.nextafter(value, math.inf)):
                yield spelling(x)
    for _ in range(4096):
        yield f"{(rng.randrange(10**15) + .5) * 1e-12:.13f}"
    for _ in range(8192):
        yield f"{rng.randrange(10**16, 10**17)}.0E{rng.randrange(-22, 15)}"
    for i in range(1, 2049):
        yield spelling(math.ldexp(i, -1074))
    # Vary the mantissa across the signed-integer and decimal carry ranges.
    rng = random.Random(SEED)
    for exponent in (84, 85):
        for _ in range(8192):
            yield spelling(math.ldexp(1. + rng.random(), exponent))
    rng = random.Random(SEED)
    for exponent in range(52, 87):
        for _ in range(512):
            yield spelling(math.ldexp(1. + rng.random(), exponent))
    for _ in range(32768):
        yield spelling(math.ldexp(1. + rng.random(), rng.randrange(-1074, 1022)))
    rng = random.Random(SEED)
    for exponent in range(-12, 11):
        for _ in range(2048):
            yield f"{rng.randrange(10**12 // 2, 10**13 // 2) * 2}.5E{exponent}"


def compare(source, reference, actual, detail):
    count = failed = 0
    first = worst = None
    maximum = Decimal(-1)
    with source.open("rb") as raw, reference.open("rb") as a, actual.open("rb") as b, localcontext() as ctx:
        ctx.prec = 760
        header = next(raw)
        require(next(a) == next(b), "header mismatch")
        for index, (original, expected, observed) in enumerate(zip_longest(raw, a, b)):
            require(None not in (original, expected, observed), "record count mismatch")
            count += 1
            data = original.split()
            target = expected.split()
            got = observed.split()
            require(len(data) == len(target) == len(got) == 3, "record width mismatch")
            require(data[::2] == target[::2] == got[::2], "source or state order mismatch")
            if expected == observed:
                continue
            failed += 1
            reference_value = Decimal(target[1].decode())
            difference = abs(reference_value - Decimal(got[1].decode())) / max(1, abs(reference_value))
            row = {"index": index, "source": data[1].decode(), "reference": target[1].decode(),
                   "candidate": got[1].decode(), "normalized_error": str(difference)}
            if not first:
                first = row
                detail.write_bytes(header + original)
            if difference > maximum:
                worst, maximum = row, difference
    return {"count": count, "mismatches": failed, "first": first, "largest": worst,
            "normalized_error_max": str(maximum if failed else Decimal(0)),
            "output_sha256": sha(actual.read_bytes()), "reference_sha256": sha(reference.read_bytes())}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs", type=Path, default=Path("references"))
    parser.add_argument("--exe", type=Path, default=Path("target/release/sophy"))
    parser.add_argument("--before", type=Path, help="Also diagnose an earlier binary.")
    parser.add_argument("--out", type=Path, default=Path("reports/evidence/io-decimal-" +
                                                       dt.datetime.now(UTC).strftime("%Y%m%d-%H%M%S")))
    args = parser.parse_args()
    out = args.out
    require(ROOT in out.resolve().parents, "results must stay in the project")
    require(args.exe.is_file() and (not args.before or args.before.is_file()), "missing executable")
    out.mkdir(parents=True, exist_ok=False)
    releases = Releases(args.refs, out)
    source = out / "synthetic.log"
    with source.open("w", encoding="ascii", newline="") as stream:
        stream.write("state\tclock.rate\tsource_id\n")
        for index, value in enumerate(corpus()):
            stream.write(f"{index * 1000}\t{value}\t{index}\n")
    report = {
        "started": now(), "seed": SEED, "python": platform.python_version(),
        "command": ["python3", "tools/io_decimal.py", "--refs", rel(args.refs), "--exe", rel(args.exe)],
        "reference_releases": releases.release, "input_sha256": sha(source.read_bytes()),
        "input_rows": index + 1, "sophy_sha256": sha(args.exe.read_bytes()),
        "tools_sha256": {name: sha((ROOT / "tools" / (name + ".py")).read_bytes())
                         for name in ["io_decimal", "io_cases", "io_compare", "io_oracle"]},
        "criterion": "byte equality for every native output", "trials": {},
    }
    binaries = {"candidate": args.exe}
    if args.before:
        report["before_sha256"] = sha(args.before.read_bytes())
        report["command"].extend(["--before", rel(args.before)])
        binaries["before"] = args.before
    failed = False
    for j, (profile, task, flags) in enumerate(TRIALS, 1):
        code = profile + "-" + task
        folder = out / code
        folder.mkdir()
        trial = report["trials"][code] = {}
        ref = folder / "reference.log"
        java = releases.cli(profile) + flags
        if profile == "X":
            java.extend([rel(source), rel(ref)])
        else:
            java.extend(["-b", "0", "-log", rel(source), "-o", rel(ref)])
        run, trial["upstream"] = execute(java, folder, "upstream", releases.env)
        require(run.returncode == 0 and ref.is_file() and b"Exception" not in run.stdout + run.stderr,
                "release execution failed")
        trial["sophy_argv"] = ["combine", "--compat", "beastx" if profile == "X" else "beast2",
                               "--burnin-samples", "0",
                               *[("-" + arg if arg.startswith("-") else arg) for arg in flags], rel(source)]
        for label, exe in binaries.items():
            dest = folder / (label + ".log")
            cmd = [rel(exe), *trial["sophy_argv"], "--output", rel(dest)]
            run, trial[label + "_process"] = execute(cmd, folder, label, releases.env)
            require(run.returncode == 0 and dest.is_file(), "candidate execution failed")
            trial[label] = compare(source, ref, dest, folder / (label + "-minimal.log"))
        mismatches = trial["candidate"]["mismatches"]
        failed |= mismatches > 0
        save_json(folder / "trial.json", trial)
        print(f"{j}/{len(TRIALS)} {code} mismatches={mismatches}", file=sys.stderr, flush=True)
    report.update(finished=now(), verified=not failed)
    save_json(out / "summary.json", report)
    print(f"{report['input_rows']} rows x {len(TRIALS)} profiles, verified={not failed}")
    return int(failed)


if __name__ == "__main__":
    sys.exit(main())
