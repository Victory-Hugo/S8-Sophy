"""Small, public Delphy-style fixtures for the CLI, core and PTY validation sweep.

The two synthetic logs cover the field meanings documented in docs/io.md
and the Delphy 806e4fdc logger. Numeric spellings below are fixed inputs.
The oracle reconstructs expected calendar years from dates, compares the
actual tree bytes with an independent reader and joins original sample keys.
No external files are read and no reference implementation runs in production.
"""
import csv
from datetime import date, timedelta
from decimal import Decimal
import gzip
from hashlib import sha256
import json
import math
from pathlib import Path

from io_oracle import read_trees


STATES = (0, 41_700, 125_100)
DAYS = (365.1, 366.0, 731.25)
ROOT_HEIGHT = ("0.9972677595628415", "1", "2")
TIP_A_LENGTH = ("1.0002739726027399", "1.0027397260273974", "2.0034246575342465")
TIP_B_AGE = ("0.8360655737704918", "0.8387978142076502", "1.8387978142076502")
TOTAL_LENGTH = ("1.1639726027397261", "1.1664383561643836", "2.1671232876712327")
LOG_G = ("-11.5", "-15.5", "-12.25")


def columns(sample):
    # Two adjacent Skygrid values deliberately have different trajectories.
    common = [
        ("skygrid.isloglinear", "unknown", ("1", "1", "1")),
        ("skygrid.precision", "unknown", ("2", "3", "4")),
        ("skygrid.logPopSize1", "log_population_years", ("-1", "-2", "-3")),
        ("skygrid.logPopSize2", "log_population_years", ("5", "8", "13")),
        ("skygrid.cutOff", "duration_years", ("1", "2", "3")),
        ("extension_score", "unknown", ("10", "13", "16")),
    ]
    base = [
        ("Sample" if sample else "state", "state", STATES),
        ("numMuts", "count", ("2", "4", "3")),
        ("posterior_for_Delphy", "delphy_posterior", ("-13", "-17.5", "-15.25")),
    ]
    prior = ("prior_for_Delphy", "delphy_prior", ("-1.5", "-2", "-3"))
    likelihood = ("likelihood_really_logG", "log_g", LOG_G)
    if sample:
        return base + [
            likelihood, prior,
            ("treeLikelihood_really_logG", "log_g", LOG_G),
            ("TreeHeight", "relative_years", ROOT_HEIGHT),
            ("clockRate", "per_year", ("0.04", "0.03", "0.05")),
            ("ePopSize", "population_years", ("15", "20", "21")),
            ("growthRate", "per_year", ("-2", "0", "1")),
            ("height(A)", "calendar_year", ("2020.9972677595629", "2021", "2022")),
            ("height(B)", "calendar_year", ("2020.1612021857923",) * 3),
        ] + common
    return base + [
        prior, likelihood,
        ("rootHeight", "relative_years", ROOT_HEIGHT),
        ("treeModel.rootHeight", "relative_years", ROOT_HEIGHT),
        ("age(root)", "calendar_year", ("2020",) * 3),
        ("treeLength", "duration_years", TOTAL_LENGTH),
        ("clock.rate", "per_year", ("0.04", "0.03", "0.05")),
        ("apobec3.clock.rate", "per_year", ("0.07", "0.08", "0.09")),
        ("non_apobec3.clock.rate", "per_year", ("0.04", "0.03", "0.05")),
        ("exponential.popSize", "population_years", ("15", "20", "21")),
        ("exponential.growthRate", "per_year", ("-2", "0", "1")),
        ("age(B)", "relative_years", TIP_B_AGE),
    ] + common


def logger(sample):
    fields = columns(sample)
    labels = [name for name, _, _ in fields]
    rows = zip(*(values for _, _, values in fields))
    return "".join("\t".join(map(str, row)) + "\t\n" for row in [labels, *rows])


def dated_trees():
    lines = ["#NEXUS", "Begin trees;", "Translate 1 A, 2 B;"]
    for state, length in zip(STATES, TIP_A_LENGTH):
        lines.append(
            f"tree STATE_{state} [&lnP=-1] = [&R] "
            f"(1[&tip={{3,4}}]:[&mutations={{X1Y,0.5,Y2Z,1}}]{length},"
            "2:0.1636986301369863)[&rootTag=7]:0;"
        )
    return "\n".join([*lines, "End;", ""])


def paired(restart):
    if restart:
        # 83400 appears in BOTH files but in different restart segments.
        return [([0, 41700, 83400, 0, 41700], [0, 41700, 0, 83400])]
    return [
        (range(0, 20_000_001, 100_000), [0, 10_000_000, 20_000_000]),
        (range(0, 500_401, 41_700), [0, 250_200, 500_400]),
    ]


def large_log():
    return ("\ufeff# release fixture\r\nstate\tvalue\tlabel\tflag\tdate\tgap\r\n"
            "9007199254740993\t1.00000000000000001e-4\t\"A, B\"\ttrue\t2020-02-29\tNA\r\n"
            "9007199254740995\t-2.50\tC\tfalse\t2021-01-01\t?").encode()


def io_cases(folder):
    folder.mkdir(parents=True, exist_ok=False)

    def case(name, *args):
        argv = [*map(str, args), "--threads", "1", "--burnin-samples", "0"]
        return "IOX-" + name, [], argv, "io-extra", None

    def write(name, text):
        path = folder / name
        path.write_bytes(text.encode())
        return path

    for sample in (False, True):
        label = "SAMPLE" if sample else "STATE"
        path = write(label.lower() + ".log", logger(sample))
        yield case("HEADER-" + label, "combine", "--preview", path)
        yield case("TIME-" + label, "trace", "--panel", "trace", "--input-format", "delphy",
                   "--preview-width", 64, path)

    tree = write("dated.trees", dated_trees())
    yield case("EDGES", "combine", "--input-format", "delphy", "--trees", "--renumber",
               "--mapping", folder / "mapping.tsv", tree)

    for restart, tag in [(False, "FREQUENCY"), (True, "RESTART")]:
        logs, trees = [], []
        for chain, (states, samples) in enumerate(paired(restart), 1):
            name = f"{tag.lower()}-{chain}"
            log = "state\tnumMuts\tlikelihood_really_logG\trootHeight\n"
            log += "".join(f"{s}\t1\t-12.0\t{i+1}\n" for i, s in enumerate(states))
            tree = "#NEXUS\nBegin trees;\n"
            tree += "".join(f"tree STATE_{s} = [&R] ((A:2,B:2):2,C:3);\n" for s in samples)
            logs.append(write(name + ".log", log))
            trees.append(write(name + ".trees", tree + "End;\n"))
        yield case("PAIR-" + tag, "demography", "--model", "lineages", "--trees",
                   ",".join(map(str, trees)), "--input-format", "delphy",
                   "--bins", 4, "--pairing", "intersect", *logs)

    source = folder / "large-state.log.gz"
    source.write_bytes(gzip.compress(large_log(), mtime=0))
    yield case("GZIP", "combine", "--lossless", source)
    yield case("LARGE-STATE", "combine", "--renumber", "--mapping", folder / "large-state.tsv", source)


def year(day):
    current = date(2020, 1, 1) + timedelta(days=math.floor(day))
    january = date(current.year, 1, 1)
    span = (date(current.year + 1, 1, 1) - january).days
    return current.year + (current - january).days / span


def check_times(sample, output, record):
    rows = json.loads(output)
    latest = [year(day) for day in DAYS]
    height = [t - year(0) for t in latest]
    # Every extension column must survive in its original position. For
    # time columns, independently derive the values from the sampled days.
    expected = {name: list(map(float, values)) for name, _, values in columns(sample)[1:]}
    if sample:
        expected.update({
            "TreeHeight": height,
            "height(A)": latest,
            "height(B)": [year(59.75)] * 3,
        })
    else:
        expected.update({
            "rootHeight": height,
            "treeModel.rootHeight": height,
            "age(root)": [year(0)] * 3,
            "age(B)": [t - year(59.75) for t in latest],
            "treeLength": [(day + 59.75) / 365 for day in DAYS],
        })
    meanings = {name: meaning for name, meaning, _ in columns(sample)}
    series = rows[0]["preview"]
    assert len(series) == len(rows) == len(expected)
    assert [r["column"] for r in rows] == list(expected)
    record.update(expected=expected, actual={}, states=STATES)
    for row, layer in zip(rows, series):
        name = row["column"]
        assert row["input_format"] == "delphy" and row["delphy_meaning"] == meanings[name]
        assert layer["label"] == "1 · " + name and row["count"] == len(STATES)
        states, values = zip(*layer["points"])
        record["actual"][name] = values
        assert states == STATES
        for value, truth in zip(values, expected[name]):
            assert abs(value - truth) <= 1e-12, (name, value, truth)
        assert abs(row["mean"] - math.fsum(expected[name]) / len(STATES)) <= 1e-12


def check_mapping(cli, raw, states, prefix):
    with (cli / "mapping.tsv").open(encoding="utf-8") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    assert len(rows) == len(states)
    for i, (state, link) in enumerate(zip(states, rows)):
        offset = raw.index(prefix + str(state).encode())
        assert link == {
            "output": str(i), "chain": "1", "index": str(i), "state": str(state),
            "output_state": str(i), "segment": "1", "byte": str(offset), "reason": "kept",
        }, link
    return rows


def check_edges(cli, output, record):
    raw = dated_trees().encode()
    source = read_trees(raw)
    result = read_trees(output)
    assert [s for s, _ in source] == list(STATES)
    assert [s for s, _ in result] == [0, 1, 2]
    record["mapping"] = check_mapping(cli, raw, STATES, b"tree STATE_")
    record.update(expected=[], actual=[])
    for day, (_, before), (_, after) in zip(DAYS, source, result):
        # The independent parser keys node and incoming-edge attributes by
        # their descendant set. Moving a mutation to the parent must fail.
        assert before == after
        annotation, nodes = after
        assert annotation == "[&lnP=-1]"
        assert set(nodes) == {frozenset("A"), frozenset("B"), frozenset("AB")}
        assert nodes[frozenset("AB")] == (("[&rootTag=7]",), (), Decimal(0))
        (node,), (edge,), length = nodes[frozenset("A")]
        assert node == "[&tip={3,4}]" and edge == "[&mutations={X1Y,0.5,Y2Z,1}]"
        mutation_times = [float(t) for t in edge.split("{")[1].split("}")[0].split(",")[1::2]]
        actual = [float(length), float(nodes[frozenset("B")][2]), *mutation_times]
        expected = [day / 365, 59.75 / 365, 182.5 / 365, 365 / 365]
        record["actual"].append(actual)
        record["expected"].append(expected)
        assert len(actual) == 4 and all(abs(a - b) <= 1e-12 for a, b in zip(actual, expected))


def check_pairing(restart, output, record):
    rows = json.loads(output)
    pairs = paired(restart)
    assert len(rows) == len(pairs)
    record.update(expected=[], actual=[])
    for chain, ((states, samples), row) in enumerate(zip(pairs, rows), 1):
        # Write the restart keys by hand. A state-only join would incorrectly
        # include 83400 from the first segment of the log and the second tree segment.
        if restart:
            logs = [(1, 0), (1, 41700), (1, 83400), (2, 0), (2, 41700)]
            trees = [(1, 0), (1, 41700), (2, 0), (2, 83400)]
        else:
            logs = [(1, state) for state in states]
            trees = [(1, state) for state in samples]
        overlap = set(logs) & set(trees)
        indices = [i for i, key in enumerate(logs) if key in overlap]

        def missing(seq):
            return next((dict(chain=chain, segment=seg, state=state)
                         for seg, state in seq if (seg, state) not in overlap), None)

        expected = dict(
            matched=len(overlap), selected=len(indices), missing_logs=len(trees) - len(overlap),
            missing_trees=len(logs) - len(overlap), first_missing_log=missing(trees),
            first_missing_tree=missing(logs), segments=logs[-1][0],
            log_step=states[1] - states[0], tree_step=None if restart else samples[1] - samples[0],
        )
        root_mean = sum(i + 1 for i in indices) / len(indices)
        record["expected"].append(dict(pairing=expected, root_mean=root_mean))
        record["actual"].append(dict(pairing=row["pairing"], root_mean=row["root"]["mean"]))
        assert row["chain"] == chain and row["pairing"] == expected
        assert row["raw"] == len(states) and row["retained"] == row["root"]["count"] == len(indices)
        assert [row["first_state"], row["last_state"]] == [states[indices[0]], states[indices[-1]]]
        assert abs(row["root"]["mean"] - root_mean) <= 1e-12


def io_truth(case_id, root, record):
    cli = root / "cli"
    output = (cli / "main.out").read_bytes()
    record["oracle_sha256"] = sha256(Path(__file__).read_bytes()).hexdigest()
    sample = case_id.endswith("-SAMPLE")
    if case_id.startswith("IOX-HEADER-"):
        fields = columns(sample)
        obj = json.loads(output)
        chain, = obj["chains"]
        record.update(expected=[kind for _, kind, _ in fields], actual=chain["delphy_columns"],
                      columns=[name for name, _, _ in fields])
        assert record["actual"] == record["expected"]
        assert chain["source_width"] == chain["width"] == len(fields)
        assert chain["order"] == list(range(len(fields)))
        assert chain["interval_changes"] == 1 and chain["segments"] == 1
        assert obj["total"] == chain["retained"] == chain["input"] == 3
        assert any("logG" in message for message in chain["warnings"])
    elif case_id.startswith("IOX-TIME-"):
        check_times(sample, output, record)
    elif case_id == "IOX-EDGES":
        record["reader_sha256"] = sha256(Path(__file__).with_name("io_oracle.py").read_bytes()).hexdigest()
        check_edges(cli, output, record)
    elif case_id.startswith("IOX-PAIR-"):
        args = record["source_arguments"]
        files = args[args.index("--trees") + 1].split(",")
        for path in files:
            record["input_sha256"][path] = sha256(Path(path).read_bytes()).hexdigest()
        check_pairing(case_id.endswith("-RESTART"), output, record)
    elif case_id == "IOX-GZIP":
        raw = large_log()
        record.update(expected=sha256(raw).hexdigest(), actual=sha256(output).hexdigest())
        assert raw == output
    elif case_id == "IOX-LARGE-STATE":
        raw = large_log()
        data = raw.splitlines()[2:]
        states = [int(row.split(b"\t")[0]) for row in data]
        record["mapping"] = check_mapping(cli, raw, states, b"")
        expected = [str(i) + "\t" + row.split(b"\t", 1)[1].decode() for i, row in enumerate(data)]
        record.update(expected=expected, actual=output.decode().splitlines()[2:])
        assert record["actual"] == expected
    else:
        raise ValueError("Unsupported fixture " + case_id)
