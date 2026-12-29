#!/usr/bin/env python3
"""Offline contract checks against a built Sophy executable and synthetic fixtures."""

import argparse
import csv
import hashlib
import json
import math
import os
import subprocess
import sys
import traceback
from collections import Counter
from copy import deepcopy
from importlib.metadata import PackageNotFoundError, version
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]
SCHEMAS = Path("docs/schema")
EXAMPLES = Path("docs/examples")
INPUTS = Path("tests/fixtures/inputs")
ACTIONS = ("analyse", "annotate", "combine", "demography", "monitor", "trace", "treetrace")
DRAFT = "https://json-schema.org/draft/2020-12/schema"
SCALARS = ("count", "mean", "median", "sd", "mcse", "hpd95", "ess")


def require(ok, message):
    if not ok:
        raise ValueError(message)


def validator_runtime():
    packages = {}
    for package in ("jsonschema", "jsonschema-specifications", "referencing", "rpds-py", "attrs"):
        try:
            packages[package] = version(package)
        except PackageNotFoundError:
            pass
    return {"python": sys.version.split()[0], "isolated": bool(sys.flags.isolated),
            "draft": DRAFT, "packages": packages}


def unique(items):
    result = {}
    for key, value in items:
        require(key not in result, f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def invalid_constant(value):
    raise ValueError(f"non-JSON constant {value}")


def decode(data):
    return json.loads(data, object_pairs_hook=unique, parse_constant=invalid_constant)


def load(path):
    return decode(path.read_bytes())


def write(path, data):
    with path.open("x", encoding="utf-8") as file:
        json.dump(data, file, ensure_ascii=False, indent=2, allow_nan=False)
        file.write("\n")


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as file:
        for chunk in iter(lambda: file.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def stable(action, result):
    if action != "monitor":
        return result
    # Each fresh process measures its own duration. Keep generation, file times,
    # cutoff byte lengths and digests, history, previews and all statistics.
    return {k: v for k, v in result.items() if k != "observed_seconds"}


class Audit:
    def __init__(self, exe, out):
        self.exe = exe
        self.out = out
        self.validators = {}
        self.calls = []
        self.counts = Counter()
        self.results = {}
        self.report = {
            "status": "FAIL",
            "runtime": validator_runtime(),
            "checks": self.counts,
            "commands": self.calls,
            "examples": {},
            "replay_ignored": {"monitor": ["observed_seconds"]},
        }

    def setup(self):
        files = sorted(SCHEMAS.glob("*.schema.json"))
        inputs = [*files, SCHEMAS / "options-v1.tsv", *EXAMPLES.glob("*.json"),
                  EXAMPLES / "missing.tsv", Path("tools/check_schemas.py")]
        for example in EXAMPLES.glob("*.json"):
            for src in load(example)["inputs"]:
                path = Path(src)
                require(path.parent == INPUTS and not path.is_symlink(), "unexpected example input")
                inputs.append(path)
        self.report["executable_sha256"] = digest(self.exe)
        self.report["input_sha256"] = {str(p): digest(p) for p in sorted(set(inputs))}
        for path in files:
            self.report["checking_schema"] = path.name
            name = path.name.removesuffix("-v1.schema.json")
            doc = load(path)
            require(doc["$schema"] == DRAFT, f"wrong draft in {path}")
            require(doc["$id"] == f"urn:sophy:schema:{name}:v1", f"wrong ID in {path}")
            Draft202012Validator.check_schema(doc)
            self.validators[name] = Draft202012Validator(doc)
            self.counts["meta_schema"] += 1
        del self.report["checking_schema"]
        require(set(self.validators) == {"request", "progress", "timings", "result"},
                "missing or unexpected v1 schema")
        doc = self.validators["result"].schema
        require(doc["anyOf"] == [{"$ref": f"#/$defs/{a}"} for a in ACTIONS],
                "result union and public command set differ")
        for action in ACTIONS:
            specific = {**doc, "$ref": f"#/$defs/{action}"}
            del specific["anyOf"]
            self.validators[action] = Draft202012Validator(specific)

    def validate(self, schema, obj, label, valid=True):
        err = next(self.validators[schema].iter_errors(obj), None)
        if valid and err:
            while err.context:
                err = err.context[0]
            raise ValueError(f"{label} against {schema} at {err.json_path}: {err.message[:220]}")
        if not valid and err is None:
            raise ValueError(f"negative control {label} unexpectedly accepted by {schema}")
        self.counts[("accepted_" if valid else "rejected_") + schema] += 1

    def call(self, label, args, expected=0, stdin=b""):
        folder = self.out / label
        folder.mkdir()
        args = list(map(str, args))
        env = dict(os.environ, TMPDIR=".", TMP=".", TEMP=".", NO_COLOR="1")
        command = {"id": label, "argv": ["sophy", *args], "expected_exit": expected}
        self.calls.append(command)
        if stdin:
            (folder / "stdin").write_bytes(stdin)
        process = subprocess.run([self.exe, *args], input=stdin, capture_output=True,
                                 cwd=ROOT, env=env, timeout=30, check=False)
        command["exit"] = process.returncode
        for key, data in (("stdout", process.stdout), ("stderr", process.stderr)):
            path = folder / key
            path.write_bytes(data)
            command[key] = {"path": f"{label}/{key}", "sha256": digest(path), "bytes": len(data)}
        require(process.returncode == expected,
                f"{label} exited {process.returncode}, expected {expected}. See {label}/stderr")
        return process.stdout, process.stderr

    def catalog(self):
        out, err = self.call("catalog", ["worker", "--stdio"], stdin=b'{"op":"catalog"}\n')
        reply = decode(out)
        require(not err and reply["ok"] is True, "unexpected worker response")
        catalog = reply["result"]
        actions = catalog["actions"]
        require(catalog["protocol"] == 1 and sorted(actions) == list(ACTIONS),
                "unexpected worker protocol or action set")
        with (SCHEMAS / "options-v1.tsv").open(encoding="utf-8", newline="") as table:
            reader = csv.DictReader(table, delimiter="\t")
            require(reader.fieldnames == ["action", "name", "value", "help"], "option columns")
            rows = list(reader)
        expected = [{"action": a, **item} for a in ACTIONS for item in actions[a]]
        require(rows == expected, "options-v1.tsv differs from worker names, values, order or help")
        schema = self.validators["request"].schema
        require(set(catalog["defaults"]) == set(schema["properties"]), "request fields drift")
        for key, spec in schema["properties"].items():
            if "default" in spec:
                require(spec["default"] == catalog["defaults"][key], f"default drift for {key}")
        groups = {"analyse": "trace", "demography": "trace", "annotate": "tree",
                  "treetrace": "tree"}
        for action, items in actions.items():
            group = groups.get(action, action)
            fields = schema["$defs"][group + "Options"]["properties"]
            require(len(items) == len(fields) and {o["name"] for o in items} == set(fields),
                    f"unsupported or missing {action} option")
            for item in items:
                switch = fields[item["name"]] == {"$ref": "#/$defs/switch"}
                require(switch == (item["value"] == "") and item["help"],
                        f"invalid option {action}.{item['name']}")
        self.counts["catalog_rows"] = len(rows)
        self.report.update(version=catalog["version"], protocol=catalog["protocol"],
                           options={a: len(v) for a, v in actions.items()})
        self.defaults = catalog["defaults"]

    def run_json(self, name, action, *args, failed=False):
        argv = [action, *args, "--progress=json", "--timings"]
        out, err = self.call(name, argv, expected=3 if failed else 0)
        events, timings, messages = [], [], []
        for line in err.splitlines():
            if not line.startswith(b"{"):
                messages.append(line)
                continue
            data = decode(line)
            if "timings_ns" in data:
                self.validate("timings", data, name)
                timings.append(data)
            else:
                self.validate("progress", data, name)
                events.append(data)
        status = "failed" if failed else "complete"
        require(events and events[-1]["stage"] == status and events[-1]["unit"] == "tasks"
                and all(event["unit"] != "tasks" for event in events[:-1]),
                f"{name} needs exactly one final {status} event")
        require(len(timings) == 1 and timings[0]["success"] == (not failed),
                f"{name} missing or wrong timing status")
        marks = timings[0]["timings_ns"]
        require(marks and marks[0][0] == "load_start" and
                (failed or marks[-1][0] == "output_closed") and
                all(a[1] <= b[1] for a, b in zip(marks, marks[1:])),
                f"{name} incorrect timing sequence")
        if failed:
            require(b"missing value (absent cell)" in err and b"output may be partial" in err
                    and not out, "missing-value failure did not preserve its reason")
            return
        require(not messages, f"{name} unexpected text on stderr")
        if action == "monitor":
            require(len(out.splitlines()) == 1, "a single frame should be one JSON line")
        result = decode(out)
        self.validate(action, result, name)
        self.validate("result", result, name)
        if action in ("analyse", "trace", "demography"):
            for row in result:
                if "layers" in row:
                    self.layers(row, name)
        return result

    def layers(self, row, name):
        """Cross-array constraints that JSON Schema cannot express."""
        layers, preview = row["layers"], row["preview"]
        require(len(preview) == min(64, len(layers)) and
                row.get("preview_omitted_layers", 0) == len(layers) - len(preview),
                f"{name} incorrect preview layer count")
        for meta, view in zip(layers[:64], preview, strict=True):
            kind, cells, points = meta["kind"], view["cells"], view["points"]
            require(meta["label"] == view["label"] and len(points) <= meta["points"],
                    f"{name} preview label or point count")
            if kind in ("bubble", "correlation"):
                nx, ny = len(meta["x_labels"]), len(meta["y_labels"])
                require(nx * ny == meta["points"] and cells is not None and
                        len(cells) == len(points), f"{name} missing cell labels or colours")
                indices = [p[0] for p in points]
                require(indices == sorted(set(indices)) and indices[-1] < nx * ny,
                        f"{name} invalid cell offsets")
                if kind == "correlation":
                    require(meta["x_labels"] == meta["y_labels"], f"{name} asymmetric labels")
                else:
                    require(all(p[1] is not None and 0 <= p[1] <= 1 for p in points),
                            f"{name} invalid probability")
            else:
                require(cells is None, f"{name} unexpected cell paints on {kind}")
            self.counts["preview_layers"] += 1

    def examples(self):
        sources = sorted(EXAMPLES.glob("*.json"))
        require([p.stem for p in sources] == list(ACTIONS), "need one named example per action")
        for source in sources:
            action = source.stem
            request = load(source)
            self.validate("request", request, action)
            require(request["action"] == action and request["format"] == "json", f"bad {action}")
            first = self.out / action / "saved.json"
            second = self.out / (action + "-replay") / "saved.json"
            result = self.run_json(action, action, "--config", source, "--save-config", first)
            saved = load(first)
            self.validate("request", saved, str(first))
            require(saved == {**self.defaults, **request}, f"{action} effective configuration")
            again = self.run_json(action + "-replay", action,
                                  "--config", first, "--save-config", second)
            self.validate("request", load(second), str(second))
            require(first.read_bytes() == second.read_bytes(), f"{action} config round trip")
            require(stable(action, result) == stable(action, again), f"{action} replay drift")
            self.report["examples"][action] = {
                "source": str(source), "effective": f"{action}/saved.json",
                "saved_sha256": digest(first), "replay_sha256": digest(second),
                "replay_equal": True,
            }
            self.results[action] = result
            self.counts["configuration_replays"] += 1

    def known_values(self):
        analysis, = self.results["analyse"]
        require((analysis["median"], analysis["hpd95"], analysis["count"]) == (2, [1, 100], 4),
                "BEAST X statistics")
        require(analysis["diagnostics"]["rhat"] is None and
                analysis["diagnostics"]["reason"] == "at least two chains required" and
                "ESS below 100" in analysis["warnings"] and analysis["act_unit"] == "states",
                "single-chain diagnostic status")
        trace, = self.results["trace"]
        draws = [*range(1, 10), 100]
        require(trace["layers"][0]["points"] == len(draws) and
                trace["preview"][0]["points"] == [[i * 1000, x] for i, x in enumerate(draws)],
                "trace preview coordinates")
        preview = self.results["combine"]
        require(preview["total"] == 103 and
                [(c["burned"], c["retained"]) for c in preview["chains"]] == [(2, 13), (10, 90)],
                "per-chain percentage rounding")
        node, = [r for r in self.results["annotate"] if r["clade"] == ["A", "B"]]
        require([node[k] for k in ("count", "total", "support", "mean", "ca", "height")]
                == [3, 5, 0.6, 2, 3.2, 3.2], "clade support and common-ancestor height")
        rf = self.results["treetrace"]
        require(rf["pairs"] == 10 and [c["retained"] for c in rf["chains"]] == [3, 2]
                and rf["between"] == [{"chain_a": 1, "chain_b": 2, "pairs": 6,
                                       "rf": {"0": 3, "4": 3}}], "rooted RF pairs")
        population, = self.results["demography"]
        require(population["unit"] == "population" and len(population["points"]) == 7
                and all((p["count"], p["mean"], p["median"]) == (10, 14.5, 5.5)
                        for p in population["points"]), "constant population trajectory")
        monitor = self.results["monitor"]
        param, = monitor["parameters"]
        require(param["diagnostics"]["used"] == [10, 10] and
                param["diagnostics"]["discarded"] == [0, 10] and
                [p["state"] for p in param["history"]] == [4000, 9000] and
                [c["retained"] for c in monitor["chains"]] == [10, 20],
                "explicit common prefix and complete monitoring history")
        for name, item in zip(("stats10.log", "stats20.log"), monitor["cutoffs"], strict=True):
            file = INPUTS / name
            require(item == {"log": {"bytes": file.stat().st_size, "sha256": digest(file)},
                             "tree": None}, "monitor boundaries")
        self.counts["example_value_checks"] = len(ACTIONS)

    def migration(self):
        legacy = load(EXAMPLES / "combine.json")
        legacy["version"] = 0
        legacy["burnin_percent"] = legacy.pop("burnin")["percent"]
        self.validate("request", legacy, "v0 before migration", False)
        src = self.out / "legacy.json"
        write(src, legacy)
        dst = self.out / "migrate" / "saved.json"
        data = self.run_json("migrate", "combine", "--config", src, "--save-config", dst)
        self.validate("request", load(dst), "migrated config")
        require(load(dst) == load(self.out / "combine" / "saved.json") and
                data == self.results["combine"], "v0 migration drift")
        override = self.out / "override" / "saved.json"
        fx, = self.run_json("override", "analyse", "--config", EXAMPLES / "analyse.json",
                            "--compat", "beast2", "--save-config", override)
        self.validate("request", load(override), "override")
        require(fx["median"] == 3 and fx["hpd95"] == [1, 3] and
                load(override)["compat"] == "beast2", "CLI override of version-specific rules")
        preview = self.run_json("rounding", "combine", "--config", src, "--compat", "beast2")
        require(preview["total"] == 104 and preview["chains"][0]["burned"] == 1,
                "BEAST 2 burn-in rounding")
        decimal = self.out / "decimal" / "saved.json"
        rounded = self.run_json("decimal", "combine", "--compat", "beastx", "--preview",
                                "--x-burnin-percent", "14.5", INPUTS / "burn15.log",
                                "--save-config", decimal)
        saved = load(decimal)
        self.validate("request", saved, "decimal BEAST X percentage")
        require(saved["options"]["x-burnin-percent"] == "14.5" and
                rounded["chains"][0]["burnin"] == {"percent": 15} and rounded["total"] == 13,
                "two-stage percentage rounding")
        chain = self.out / "chain" / "saved.json"
        preview = self.run_json("chain", "combine", "--config", src, "--burnin-states", "2000",
                                "--chain-burnin", "2:samples:3", "--save-config", chain)
        self.validate("request", load(chain), "per-chain overrides")
        require(load(chain)["chain_burnin"] == {"2": {"samples": 3}}
                and load(chain)["burnin"] == {"states": 2000}
                and [c["retained"] for c in preview["chains"]] == [13, 97],
                "chain-specific burn-in")
        snap = self.out / "follow" / "snapshot.json"
        frame = self.run_json("follow", "monitor", "--config", EXAMPLES / "monitor.json",
                              "--follow", "--snapshots", "1", "--snapshot-config", snap)
        config = load(snap)
        self.validate("request", config, "monitor snapshot")
        require(decode(config["options"]["cutoffs"]) == frame["cutoffs"] and
                not {"follow", "snapshots", "snapshot-config"}.intersection(config["options"]),
                "monitor snapshot did not freeze its boundaries")
        frozen = self.run_json("snapshot", "monitor", "--config", snap)
        require(stable("monitor", frame) == stable("monitor", frozen), "monitor snapshot replay")
        self.counts["migration_override_snapshot"] = 6

    def variants(self):
        def run(name, action, *args):
            return self.run_json(name, action, "--threads", "1", "--format", "json",
                                 "--burnin-samples", "0", *args)

        missing = EXAMPLES / "missing.tsv"
        rows = {r["column"]: r for r in run("missing", "analyse", missing)}
        theta, flat, empty, group = (rows[k] for k in ("theta", "flat", "empty", "group"))
        require(theta["missing_reasons"] == {"absent": 1, "nan": 1, "positive_infinity": 1,
                                             "negative_infinity": 1} and theta["missing"] == 4 and
                theta["count"] == 4 and theta["mean"] == 0.625 and
                theta["geometric_mean"] is None and
                "geometric mean requires all positive draws" in theta["warnings"],
                "four distinct missing reasons and valid finite mean")
        require(flat["constant"] is True and flat["act"] is None and flat["ess"] is None and
                any("degenerate trace" in msg for msg in flat["warnings"]), "constant warnings")
        require(empty["count"] == 0 and empty["missing_reasons"]["absent"] == 8 and
                "mean" not in empty and empty["warnings"] == ["no finite observations"],
                "all-missing column")
        require(group["kind"] == "categorical" and group["unique"] == 2 and
                "ess" not in group and [s["frequency"] for s in group["frequencies"]] == [4, 4]
                and "categorical parameter: numerical ACT and ESS unavailable" in group["warnings"],
                "categorical frequencies and warning")
        self.results["missing"] = list(rows.values())
        self.run_json("missing-error", "analyse", "--missing", "error", missing, failed=True)

        x = INPUTS / "stats10.log"
        all_trees = INPUTS / "all.trees"
        acf, = run("acf", "trace", "--panel", "acf", "--lags", "3", "--marginal", "x",
                   "--seed", "9", x)
        require([v["pairs"] for v in acf["acf"]] == [10, 9, 8, 7] and
                (acf["marginal"]["seed"], acf["marginal"]["replicates"]) == (9, 1000),
                "ACF pair counts and bootstrap settings")
        combined = run("combined", "analyse", "--combined", "--common-prefix",
                       "--diagnostic-step", "3000", x, INPUTS / "stats20.log")
        require([p["state"] for p in combined[0]["diagnostic_series"]] == [0, 3000, 6000, 9000]
                and (combined[-1]["chain"], combined[-1]["count"]) == (0, 30), "pooled draws")
        trees = run("trees", "combine", "--trees", "--preview", INPUTS / "part1.trees",
                    INPUTS / "part2.trees")
        require(trees["kind"] == "tree" and trees["total"] == 5, "tree preview")
        services = run("services", "annotate", "--services", "--compat", "beast2")
        require(["topology", "MCC", "MCCTopologyService"] in services, "topology services")
        compact = run("compact", "annotate", "--compact-clades", all_trees)
        rf = run("compact-rf", "treetrace", "--compact-clades", all_trees)
        require(sorted(c["taxon"] for c in compact if "taxon" in c) == sorted(rf["taxa"])
                and len(rf["children"]) == len(compact), "compact tree identities")
        density, = run("density", "demography", "--model", "time-density", "--density-column",
                       "x", "--time-range", "0..100", "--bins", "11", x)
        points = density["points"]
        require(len(points) == 13 and points[0]["count"] == 0 and points[0]["mean"] == 0 and
                points[0]["median"] is None and points[1]["count"] == 9 and
                abs(sum(p["mean"] for p in points) * density["grid"]["spacing"] - 1) < 1e-12,
                "density zero pads and integral")
        paired = ("--trees", all_trees, INPUTS / "stats4.log")
        lineage, = run("lineages", "demography", "--model", "lineages", "--pairing",
                       "intersect", "--bins", "6", "--time-range", "0..5", *paired)
        frame = run("paired", "monitor", *paired)
        require(lineage["root"]["mean"] == 5 and lineage["pairing"]["matched"] == 4 and
                lineage["pairing"]["first_missing_log"] == {"chain": 1, "segment": 1,
                                                           "state": 4000} and
                frame["chains"][0]["pairing"]["first_unmatched_tree"] == 4000,
                "state-based tree intersection and monitor mismatch")
        self.counts["variant_values"] = 11

    def workspace(self):
        """Check snapshots and ESS projections independent of presentation clients."""
        opts = ["--threads", "1", "--burnin-samples", "0", "--common-prefix"]
        inputs = [INPUTS / "stats10.log", INPUTS / "stats20.log"]
        saved = self.out / "workspace" / "saved.json"
        rows = self.run_json("workspace", "trace", *opts, "--workspace", "--panel", "trace",
                             "--column", "x", "--preview-width", "4", "--save-config", saved,
                             *inputs)
        self.validate("request", load(saved), "workspace request")
        replay = self.run_json("workspace-replay", "trace", "--config", saved)
        require(replay == rows, "workspace replay drift")
        self.report["workspace_config_sha256"] = digest(saved)
        self.results["workspace"] = rows
        require(len(rows) == 2 and all("preview" not in row and "layers" not in row for row in rows),
                "workspace must not duplicate display series")
        a, b = [row["workspace"] for row in rows]
        summary = a["summary"]
        require("summary" not in b and "diagnostics" not in rows[1] and
                a["state_min"] == b["state_min"] == "0" and
                a["state_max"] == b["state_max"] == b["last_retained_state"] == "19000" and
                a["last_retained_state"] == "9000" and a["segments"][0][0] == ["0", 1] and
                a["segments"][0][-1] == ["9000", 100] and 0 < len(a["density"]) <= 512 and
                summary["count"] == 30 and summary["rhat"] == rows[0]["diagnostics"]["rhat"] and
                rows[0]["diagnostics"]["state_ranges"] == [["0", "9000"], ["0", "9000"]],
                "workspace state coordinates, short tail and diagnostic cutoff")
        table = self.run_json("workspace-index", "trace", *opts, "--workspace-index",
                              "--column", "x", *inputs)
        self.results["workspace-index"] = table
        require(len(table) == 1 and table[0]["column"] == "x" and
                all(table[0][k] == summary[k] for k in ("ess", "count", "ess_reason", "ess_method")),
                "classic ESS index and selected parameter must agree")
        self.same_summaries(rows, table)
        draws = [*range(1, 10), 100, *range(1, 20), 100]
        pooled_sd = math.sqrt(sum((v - 14.5) ** 2 for v in draws) / 29)
        pooled_mcse = math.hypot(rows[0]["mcse"] / 3, 2 * rows[1]["mcse"] / 3)
        require(summary["mean"] == 14.5 and summary["median"] == 8 and
                math.isclose(summary["sd"], pooled_sd, rel_tol=1e-14) and
                math.isclose(summary["mcse"], pooled_mcse, rel_tol=1e-14),
                "pooled sample SD or independently weighted Monte Carlo error")
        empty, = self.run_json("workspace-zero", "trace", "--threads", "1", "--workspace",
                               "--column", "x", "--burnin-percent", "100", inputs[0])
        self.results["workspace-zero"] = [empty]
        require(empty["removed"] == 10 and empty["retained"] == empty["count"] == 0 and
                empty["workspace"]["summary"]["mean"] is None and
                empty["workspace"]["summary"]["hpd95"] is None and
                empty["workspace"]["burnin_segments"][0][-1] == ["9000", 100] and
                empty["workspace"]["segments"] == [] and
                empty["workspace"]["density_reason"] == "no retained draws",
                "no retained observations must have an explicit reason")
        source = EXAMPLES / "missing.tsv"
        index = self.run_json("workspace-typed", "trace", "--threads", "1", "--workspace-index",
                              "--column-batch", "2", source)
        self.results["workspace-typed"] = index
        require([r["column"] for r in index] == ["theta", "flat", "empty", "group"],
                "projected workspace parameter ordering")
        for name, expected in zip(("theta", "flat", "empty", "group", "absent"),
                                  ("missing or non-finite retained draw", "constant draws",
                                   "no finite observations", "categorical parameter",
                                   "parameter absent from chain"), strict=True):
            result, = self.run_json("workspace-" + name, "trace", "--threads", "1", "--workspace",
                                    "--column", name, source)
            require(result["workspace"]["ess_reason"] == expected and result["ess"] is None,
                    f"missing workspace statistic for {name}")
            if name != "absent":
                self.same_summaries([result], [next(r for r in index if r["column"] == name)])
            if name == "theta":
                require(result["workspace"]["gaps"] == 1 and
                        len(result["workspace"]["segments"]) == 2, "missing values disconnect lines")
            elif name == "group":
                require(result["workspace"]["labels"] == ["alpha", "beta"],
                        "shared categorical codes")
            elif name == "absent":
                require(result["parameter_absent"] is True, "missing workspace parameter")
        request = load(EXAMPLES / "monitor.json")
        request["options"].pop("curve-every")
        request["options"]["curve-points"] = "3"
        self.validate("request", request, "bounded monitor")
        path = self.out / "monitor-bounded.json"
        write(path, request)
        frame = self.run_json("monitor-bounded", "monitor", "--config", path)
        require([point["state"] for point in frame["parameters"][0]["history"]] == [6000, 13000, 19000]
                and [c["retained"] for c in frame["chains"]] == [10, 20],
                "bounded history must include last state of the longest chain")
        for key, change, reason in [
                ("zero", {"curve-points": "0"}, "1..512"),
                ("over", {"curve-points": "513"}, "1..512"),
                ("mixed", {"curve-every": "1"}, "choose either")]:
            invalid = {**request, "options": {**request["options"], **change}}
            self.validate("request", invalid, key, False)
            path = self.out / ("invalid-curve-" + key + ".json")
            write(path, invalid)
            out, err = self.call("invalid-curve-" + key, ["monitor", "--config", path], expected=3)
            require(not out and reason in err.decode(), "invalid bounded monitor accepted")
        self.counts["workspace_variants"] = 10
        self.counts["workspace_replays"] = 1
        self.counts["bounded_monitor"] = 4

    def same_summaries(self, rows, table):
        """Validate parameter-major order, full precision, and per-file selection metadata."""
        pos = 0
        for item in table:
            column = item["column"]
            summary = rows[pos]["workspace"]["summary"]
            require(all(item[k] == summary[k] for k in (*SCALARS, "ess_method", "ess_reason")),
                    f"{column} pooled index differs from its workspace")
            for i, chain in enumerate(item["chains"], 1):
                row = rows[pos]
                require(chain["chain"] == i == row["chain"] and row["column"] == column and
                        all(chain[k] == row[k] for k in (*SCALARS, "removed", "retained", "burnin")) and
                        chain["raw_count"] == row["raw"] and
                        chain["raw_last_state"] == row["workspace"]["raw_last_state"] and
                        chain["ess_reason"] == row["workspace"]["ess_reason"],
                        f"{column} chain {i} index differs from its workspace")
                pos += 1
                self.counts["index_chain_comparisons"] += 1
        require(pos == len(rows), "workspace contains extra columns or chains")

    def window(self):
        # Exercise the old exact-state spike regression with both sides of
        # the burn-in boundary, a constant and two categorical coordinates.
        base = 1 << 99
        columns = ["x", "y", "flat", "g", "h", "a", "b", "c"]
        src = self.out / "trace-window.log"
        with src.open("x", encoding="utf-8", newline="") as stream:
            print("state", *columns, sep="\t", file=stream)
            for i in range(16):
                x = {5: -500, 7: 350, 13: 1_000_000}.get(i, i + 1)
                print(base + i, float(x), float(-x), 4.0, "A" if i < 8 else "B",
                      "L" if i < 4 else "R", i + 1, i + 2, i + 3, sep="\t", file=stream)
        self.report["input_sha256"][str(src)] = digest(src)
        self.window_input = src
        order = ["y", "x", *columns[2:]]
        args = ["--threads", "1", "--burnin-states", base + 2, "--chain-burnin", "2:samples:1",
                *(x for col in order for x in ("--column", col)), src, src]
        options = ["--workspace", "--workspace-columns", "--preview-width", "8"]
        full = self.run_json("workspace-eight", "trace", *options, *args)
        table = self.run_json("workspace-eight-index", "trace", "--workspace-index",
                              "--column-batch", "3", *args)
        require([r["column"] for r in table] == order and len(full) == 16,
                "eight-column projection must follow the request, not the file header")
        self.same_summaries(full, table)
        saved = self.out / "workspace-window" / "saved.json"
        bounds = f"{base + 1}..{base + 8}"
        zoom = self.run_json("workspace-window", "trace", *options, "--workspace-range", bounds,
                             "--save-config", saved, *args)
        self.validate("request", load(saved), "windowed workspace request")
        require(load(saved)["options"]["workspace-range"] == bounds and
                zoom == self.run_json("workspace-window-replay", "trace", "--config", saved),
                "exact window config replay drift")
        self.counts["workspace_replays"] += 1
        self.results["workspace-window"] = zoom
        self.same_summaries(zoom, table)
        for before, after in zip(full, zoom, strict=True):
            w = after["workspace"]
            require((w["state_min"], w["state_max"]) == (str(base), str(base + 15)),
                    "zoom changed the original state domain")
            kept = 2 if after["chain"] == 1 else 1
            require(after["burnin"] == ({"states": str(base + 2)} if kept == 2 else {"samples": 1})
                    and after["retained"] == 16 - kept and
                    [p[0] for seg in w["burnin_segments"] for p in seg] ==
                    [str(base + i) for i in range(1, kept)] and
                    [p[0] for seg in w["segments"] for p in seg] ==
                    [str(base + i) for i in range(kept, 9)], "inclusive zoom or burn-in window")
            if after["column"] in ("x", "y"):
                sign = 1 if after["column"] == "x" else -1
                points = dict(w["segments"][0])
                require(points[str(base + 5)] == -500 * sign and points[str(base + 7)] == 350 * sign,
                        "zoom lost a local extreme")
            expected = deepcopy(before)
            for key in ("burnin_segments", "segments"):
                expected["workspace"][key] = w[key]
            require(expected == after, "zoom changed a statistic, density or input record")
            self.counts["window_rows"] += 1
        single, = self.run_json("workspace-single-state", "trace", "--threads", "1",
                                "--workspace", "--column", "x", "--burnin-samples", "0",
                                "--workspace-range", f"{base + 5}..{base + 5}", src)
        require(single["workspace"]["segments"] == [[[str(base + 5), -500]]] and
                single["count"] == 16 and single["max"] == 1_000_000,
                "a one-state drawing window must preserve the offscreen maximum")
        signed, = self.run_json("workspace-signed", "trace", "--threads", "1", "--workspace",
                                "--column", "x", "--burnin-samples", "0",
                                "--workspace-range", "-1000..0", INPUTS / "stats10.log")
        require(signed["workspace"]["segments"] == [[["0", 1]]] and signed["count"] == 10,
                "a signed range must include state zero and retain the full sample count")

    def panels(self):
        """Compare screen projections, full precision estimates and vector colours."""
        def trace(label, *args):
            return self.run_json(label, "trace", "--threads", "1", "--burnin-samples", "0", *args)

        src = self.window_input
        inputs = [INPUTS / "stats10.log", INPUTS / "stats20.log"]
        slots = ["--plot-slots", "2,7"]
        chains = trace("trace-colours", "--panel", "trace", "--column", "x", *slots, *inputs)
        views = chains[0]["preview"]
        require([row["chain"] for row in chains] == [1, 2] and
                [v["label"] for v in views] == ["Chain 2 · x", "Chain 7 · x"] and
                [v["paint"] for v in views] == [
                    {"color": "#d55e00", "dash": "none", "alpha": 1},
                    {"color": "#0072b2", "dash": "7 3", "alpha": 1}],
                "persistent colour slots must preserve data chain numbers")
        # A discrete parameter remains discrete when requested as a smooth density.
        density = ["--column", "a", "--panel", "density", "--plot-slots", "7",
                   "--preview-width", "512", "--density-grid", "64", src]
        bars, = trace("trace-integer", *density)
        svg = self.out / "trace-integer-kde" / "curve.svg"
        curve, = trace("trace-integer-kde", "--numeric-kde", "--svg", svg, *density)
        work_svg = self.out / "workspace-integer-kde" / "curve.svg"
        work, = trace("workspace-integer-kde", "--numeric-kde", "--workspace",
                      "--svg", work_svg, *density)
        view, = curve["preview"]
        require(bars["kind"] == "integer" and bars["layers"][0]["kind"] == "bar" and
                curve["layers"][0]["kind"] == "kde" and
                view["paint"] == {"color": "#0072b2", "dash": "7 3", "alpha": 0.082} and
                view["points"] == work["workspace"]["density"] and view["points"] and
                all(bars[k] == curve[k] for k in bars if k not in ("layers", "preview")) and
                all(curve[k] == work[k] for k in (*SCALARS, "kind", "frequencies")),
                "numeric-kde changed statistics, types or the workspace curve")
        require(svg.read_bytes() == work_svg.read_bytes() and
                'stroke-dasharray="7 3"' in svg.read_text(encoding="utf-8") and
                'fill="#0072b2" fill-opacity="0.082"' in svg.read_text(encoding="utf-8"),
                "vector and preview density style differ")
        self.report["density_svg_sha256"] = digest(svg)

        full_page = ["--panel", "density", "--group-by", "both", "--column", "y",
                     "--column", "a", "--density-grid", "64", src, src]
        all_rows = trace("trace-all", "--plot-columns", "1/3", "--column", "x", *full_page)
        page = trace("trace-page", "--plot-columns", "2/3", *full_page)
        for i, j in enumerate((1, 2, 4, 5)):
            require(page[0]["preview"][i] == all_rows[0]["preview"][j] and
                    all(page[i][k] == all_rows[j][k] for k in (*SCALARS, "column", "chain")),
                    "changing the marginal page altered the plot or statistic")
            self.counts["paged_layers"] += 1
        pooled = trace("trace-pool", "--panel", "kde", "--pool-marginals", "--column", "x",
                       "--plot-columns", "14/17", *slots, "--common-prefix", *inputs)
        summary = self.results["workspace"][0]["workspace"]["summary"]
        combined = pooled[-1]
        layer, = pooled[0]["layers"]
        require([r["chain"] for r in pooled] == [1, 2, 0] and
                layer["chain"] == 0 and layer["count"] == combined["count"] == 30 and
                all(combined[k] == summary[k] for k in ("mean", "median", "sd", "hpd95")) and
                all(combined[k] is None for k in ("act", "ess", "mcse")) and
                any("ACT, ESS and MCSE are unavailable" in w for w in combined["warnings"]),
                "pooled marginals must not invent an ordered chain or its ESS")
        args = ["--panel", "estimates", "--pool-marginals", "--plot-columns", "14/17", *slots,
                "--column", "x", "--column", "a", src, src]
        saved = self.out / "trace-pool-page" / "saved.json"
        pooled_page = trace("trace-pool-page", "--save-config", saved, *args)
        self.validate("request", load(saved), "pooled marginal page")
        require(len(pooled_page) == 6 and [r["chain"] for r in pooled_page] == [1, 1, 2, 2, 0, 0]
                and len(pooled_page[0]["preview"]) == 2 and
                pooled_page == self.run_json("trace-pool-replay", "trace", "--config", saved) ==
                trace("trace-pool-batch", "--column-batch", "1", *args),
                "pooled marginal rows lost or changed between column batches or config replay")

        columns = ["--column", "x", "--column", "y", "--column", "flat"]
        corr = trace("trace-correlation", "--panel", "correlation", *columns, src)
        self.results["trace-correlation"] = corr
        layer, = corr[0]["layers"]
        matrix, = corr[0]["preview"]
        weights = dict(matrix["points"])
        require(layer["x_labels"] == layer["y_labels"] == ["x", "y", "flat"] and
                len(weights) == 9 and math.isclose(weights[1], -1, abs_tol=1e-14) and
                weights[1] == weights[3] and all(weights[i] is None for i in (2, 5, 6, 7, 8))
                and matrix["cells"][2] == ["#e1e5eb", "#000000"],
                "constant columns must have undefined correlations and neutral cell colours")
        joint = trace("trace-joint", "--panel", "joint", "--independent", *columns, src, src)
        require([v["chain"] for v in joint[0]["layers"]] == [1, 2] and
                all(v[k] == matrix[k] for v in joint[0]["preview"] for k in ("points", "cells")),
                "independent joint panels must compute one correlation matrix per file")
        bubble = trace("trace-bubble", "--panel", "bubble", "--column", "g", "--column", "h", src)
        self.results["trace-bubble"] = bubble
        layer, = bubble[0]["layers"]
        grid, = bubble[0]["preview"]
        require(layer["x_labels"] == ["A", "B"] and layer["y_labels"] == ["L", "R"] and
                grid["points"] == [[0, 0.25], [1, 0.25], [2, 0], [3, 0.5]] and
                grid["cells"][2][0] == "#0b0405" and grid["cells"][3][0] == "#def5e5",
                "contingency cells must follow the x-major order, retaining zero probability")
        omitted = trace("trace-omitted", "--panel", "trace", "--column", "x",
                        *([INPUTS / "stats4.log"] * 65))
        self.results["trace-omitted"] = omitted
        require(len(omitted) == len(omitted[0]["layers"]) == 65 and
                len(omitted[0]["preview"]) == 64 and omitted[0]["preview_omitted_layers"] == 1,
                "preview limit affected the number of chain reports or lacked metadata")
        demo, = self.run_json("demography-preview", "demography", "--config",
                              EXAMPLES / "demography.json", "--preview-width", "16")
        require(len(demo["preview"][0]["points"]) == 7 and demo["preview"][0]["cells"] is None
                and demo["preview"][0]["paint"]["alpha"] == 1, "demographic preview style")

    def invalid_requests(self):
        original = load(EXAMPLES / "analyse.json")
        def trace(options, columns=("x",)):
            return {"action": "trace", "columns": list(columns), "options": options}

        multiple = {"workspace": "true", "workspace-columns": "true"}
        pool = {"pool-marginals": "true", "panel": "density"}
        marginal_error = "pool-marginals requires an uncombined marginal chart"
        page_error = "plot-columns requires a marginal page within the full selection"
        # Each malformed portable request must fail both validation and CLI loading.
        cases = {
            "version": ({"version": 2}, "unsupported request version"),
            "legacy-conflict": ({"version": 0, "burnin_percent": 10}, "conflicting v0"),
            "unknown": ({"burnin_percent": 2}, "unknown field"),
            "percent": ({"burnin": {"percent": 101}}, "burnin outside"),
            "burn-pair": ({"burnin": {"states": 1, "samples": 1}}, "invalid config"),
            "chain-zero": ({"chain_burnin": {"0": {"states": 0}}}, "chain numbers"),
            "no-input": ({"inputs": []}, "supply one or more inputs"),
            "stdin": ({"inputs": ["-", "-"]}, "stdin can only be consumed once"),
            "monitor-stdin": ({"action": "monitor", "inputs": ["-"]}, "regular file"),
            "thin": ({"thin": 0}, "thin must be positive"),
            "threads": ({"threads": 1025}, "threads in 1..=1024"),
            "dialect": ({"input_format": "tracer"}, "unknown variant"),
            "profile": ({"action": "combine", "compat": "tracer"}, "tracer requires"),
            "x-percent-conflict": ({"action": "combine", "options": {"x-burnin-percent": "14.5"}},
                                   "requires beastx without another global burn-in"),
            "switch-type": ({"options": {"recursive": True}}, "expected a string"),
            "switch-value": ({"options": {"recursive": "yes"}}, "must be true or false"),
            "wrong-action": ({"options": {"renumber": "true"}}, "unsupported option"),
            "missing-policy": ({"options": {"missing": "zero"}}, "missing policy"),
            "runtime": ({"options": {"runtime-seconds": "1"}}, "runtime-source"),
            "workspace-action": ({"options": {"workspace": "true"}}, "workspace requires trace JSON"),
            "workspace-columns": ({"action": "trace", "columns": [],
                                    "options": {"workspace": "true"}}, "exactly one"),
            "workspace-width": ({"action": "trace", "columns": ["x"],
                                  "options": {"workspace": "true", "preview-width": "2049"}},
                                 "preview-width must be in 4..2048"),
            "workspace-index": ({"action": "trace", "options": {
                "workspace": "true", "workspace-index": "true"}}, "choose workspace or workspace-index"),
            "workspace-two": (trace({"workspace": "true"}, ("x", "y")), "exactly one"),
            "workspace-nine": (trace(multiple, [f"param{i}" for i in range(9)]), "one to eight"),
            "workspace-disabled": (trace({"workspace-columns": "true"}), "require --workspace"),
            "workspace-range": (trace({"workspace-range": "10..20"}), "require --workspace"),
            "workspace-invalid-bounds": (trace({**multiple, "workspace-range": "5:10"}),
                                         "expected integer START..END"),
            "workspace-multi-density": (trace({**multiple, "panel": "density"}, ("x", "y")),
                                        "single-column density"),
            "workspace-multi-rename": (trace({**multiple, "rename": "x=tag"}, ("x", "y")),
                                       "multi-column --rename"),
            "workspace-density-grid": (trace({**multiple, "density-grid": "100"}),
                                       "density-grid must be a power of two"),
            "workspace-index-density": (trace({"workspace-index": "true", "panel": "density"}),
                                        "single-column density"),
            "workspace-index-rename": (trace({"workspace-index": "true", "rename": "x=tag"}),
                                       "workspace-index does not accept --rename"),
            "pool-action": ({"options": pool}, marginal_error),
            "pool-panel": (trace({**pool, "panel": "trace"}), marginal_error),
            "pool-combined": (trace({**pool, "combined": "true"}), marginal_error),
            "pool-independent": (trace({**pool, "independent": "true"}), marginal_error),
            "pool-workspace": (trace({**pool, "workspace": "true"}), marginal_error),
            "style-zero": (trace({"plot-slots": "0"}), "unique positive integers"),
            "style-format": (trace({"plot-slots": "x"}), "positive integer chain identifiers"),
            "page-zero": (trace({"plot-columns": "0/1", "panel": "density"}), "starts at one"),
            "page-format": (trace({"plot-columns": "1", "panel": "density"}), "START/TOTAL"),
            "page-panel": (trace({"plot-columns": "1/1", "panel": "trace"}), page_error),
            "page-empty": (trace({"plot-columns": "1/2", "panel": "box"}, ()), page_error),
            "numeric-kde": (trace({"numeric-kde": "yes"}), "must be true or false"),
            "plot": ({"options": {"full-points": "true", "sample-only": "true"}},
                     "choose full-points or sample-only"),
        }
        for name, (change, reason) in cases.items():
            bad = {**original, **change}
            self.validate("request", bad, name, False)
            path = self.out / ("invalid-" + name + ".json")
            write(path, bad)
            out, err = self.call("invalid-" + name, [bad["action"], "--config", path], expected=2)
            require(not out and reason in err.decode(), f"{name} wrong rejection reason")
        # Cross-field relations and string arithmetic require runtime checks.
        runtime = [
            ("reversed-range", trace({**multiple, "workspace-range": "5..3"}), True, 2,
             "workspace range is reversed"),
            ("duplicate-slot", {**trace({"plot-slots": "2,2"}), "inputs": original["inputs"] * 2},
             True, 2, "unique positive integers"),
            ("extra-slot", trace({"plot-slots": "2,7"}), True, 2, "one identifier per input"),
            ("page-outside", trace({"panel": "box", "plot-columns": "14/13"}), True, 2, page_error),
            ("page-overlap", trace({"panel": "density", "plot-columns": "2/2"}, ("x", "y")),
             True, 2, page_error),
            ("empty-batch", trace({"workspace-index": "true", "column-batch": "0"}),
             False, 3, "column-batch must be positive"),
            ("duplicate-index", trace({"workspace-index": "true"}, ("x", "x")),
             False, 3, "duplicate workspace parameter"),
        ]
        for name, change, shape_valid, code, reason in runtime:
            request = {**original, **change}
            self.validate("request", request, name, shape_valid)
            path = self.out / ("invalid-" + name + ".json")
            write(path, request)
            out, err = self.call("invalid-" + name, ["trace", "--config", path], expected=code)
            require(not out and reason in err.decode(), f"{name} wrong rejection reason")
        tiny = {**original, "memory_limit": 65535}
        self.validate("request", tiny, "memory", False)
        path = self.out / "invalid-memory.json"
        write(path, tiny)
        out, err = self.call("invalid-memory", ["analyse", "--config", path], expected=4)
        require(not out and b"memory limit below minimum" in err, "incorrect budget error")
        self.counts["cli_rejections"] = len(cases) + len(runtime) + 1

    def invalid_results(self):
        absent = object()
        cases = [
            ("analyse", [0, "warnings"], None),
            ("analyse", [0, "diagnostics", "reason"], None),
            ("analyse", [0, "hpd95"], [1]),
            ("trace", [0, "preview", 0, "points", 0], [0, 1, 2]),
            ("trace", [0, "preview", 0, "points", 0, 1], None),
            ("trace", [0, "preview", 0, "cells"], absent),
            ("trace", [0, "preview", 0, "paint"], absent),
            ("trace", [0, "preview", 0, "paint", "alpha"], 1.01),
            ("trace", [0, "preview", 0, "paint", "color"], "navy"),
            ("trace", [0, "preview", 0, "paint", "dash"], "2 -1"),
            ("trace", [0, "preview", 0, "paint", "ink"], "#000000"),
            ("trace", [0, "layers", 0, "x_labels"], absent),
            ("trace", [0, "layers", 0, "y_labels"], [0]),
            ("trace", [0, "preview_omitted_layers"], 1),
            ("trace-omitted", [0, "preview_omitted_layers"], absent),
            ("trace-correlation", [0, "preview", 0, "cells"], None),
            ("trace-correlation", [0, "preview", 0, "cells", 0, 0], "#000"),
            ("trace-correlation", [0, "preview", 0, "cells", 0, 1], "#222222"),
            ("trace-correlation", [0, "preview", 0, "points", 0], [-1, 0.5]),
            ("trace-correlation", [0, "preview", 0, "points", 0], [0, 1.01]),
            ("trace-correlation", [0, "layers", 0, "x_labels"], ["only"]),
            ("trace-bubble", [0, "preview", 0, "points", 0], [0, None]),
            ("trace-bubble", [0, "preview", 0, "points", 0], [0, -0.1]),
            ("trace-bubble", [0, "layers", 0, "y_labels"], []),
            ("combine", ["chains", 0, "retained"], -1),
            ("annotate", [0, "support"], 1.01),
            ("treetrace", ["chains", 0, "first", "state"], 0.5),
            ("demography", [0, "points", 0, "count"], 0),
            ("monitor", ["cutoffs", 0, "log", "sha256"], "short"),
            ("monitor", ["parameters", 0, "chains", 0, "ess_per_hour"], 0),
            ("missing", [0, "missing_reasons"], None),
            ("missing", [0, "missing_reasons", "nan"], -1),
            ("missing", [1, "warnings"], []),
            ("missing", [2, "warnings"], ["unspecified"]),
            ("workspace", [0, "workspace", "state_min"], 0),
            ("workspace", [0, "workspace", "segments", 0, 0, 0], 0),
            ("workspace", [0, "workspace", "density_reason"], "not available"),
            ("workspace", [0, "workspace", "summary", "rhat_reason"], "unexpected"),
            ("workspace", [0, "workspace", "summary", "median"], absent),
            ("workspace", [0, "workspace", "summary", "sd"], -0.001),
            ("workspace", [0, "workspace", "summary", "mcse"], absent),
            ("workspace", [0, "diagnostics", "state_ranges", 1, 0], 0),
            ("workspace", [1, "workspace", "summary"], None),
            ("workspace-index", [0, "ess_reason"], "unexpected"),
            ("workspace-index", [0, "chains"], []),
            ("workspace-index", [0, "median"], absent),
            ("workspace-index", [0, "chains", 0, "raw_count"], -1),
            ("workspace-index", [0, "chains", 0, "raw_last_state"], 9000),
            ("workspace-index", [0, "chains", 1, "chain"], 1),
            ("workspace-index", [0, "chains", 0, "burnin"], absent),
            ("workspace-index", [0, "chains", 0, "retained"], 0),
            ("workspace-index", [0, "chains", 0, "mcse"], -0.5),
            ("workspace-index", [0, "chains", 0, "ess_reason"], "unexpected"),
            ("workspace-typed", [2, "hpd95"], [0, 0]),
            ("workspace-typed", [3, "chains", 0, "mean"], 1),
            ("workspace-window", [0, "workspace", "summary"], absent),
            ("workspace-window", [2, "diagnostics"], absent),
            ("workspace-zero", [0, "first_state"], 0),
            ("workspace-zero", [0, "workspace", "first_retained_state"], "0"),
            ("workspace-zero", [0, "workspace", "summary", "hpd95"], [1, 3]),
        ]
        for key, path, value in cases:
            obj = deepcopy(self.results[key])
            parent = obj
            for part in path[:-1]:
                parent = parent[part]
            if value is absent:
                del parent[path[-1]]
            else:
                parent[path[-1]] = value
            action = "analyse" if key == "missing" else key
            if key.startswith(("workspace", "trace-")):
                action = "trace"
            self.validate(action, obj, str(path), False)
            self.validate("result", obj, str(path), False)
        too_many = self.results["workspace-window"] + self.results["workspace"]
        self.validate("trace", too_many, "ninth workspace column", False)
        self.validate("result", too_many, "ninth workspace column", False)
        service = {"stage": "read rows", "done": 1, "total": None}
        self.validate("progress", service, "open-ended phase")
        self.validate("progress", {**service, "done": -1}, "negative counter", False)
        self.validate("progress", {**service, "unit": "rows"}, "missing elapsed time", False)
        terminal = {"stage": "complete", "unit": "tasks", "done": 1, "total": 1, "inputs": 1,
                    "failed": 0, "cancelled": 0, "skipped": 0, "elapsed_s": 0.01}
        self.validate("progress", {**terminal, "failed": 1}, "inconsistent final event", False)
        self.validate("progress", {**terminal, "stage": "cancelled", "done": 0,
                                   "cancelled": 1}, "cancellation")
        self.validate("timings", {"success": True, "timings_ns": [["load_start", -1]]},
                      "negative elapsed nanoseconds", False)

    def run(self):
        self.setup()
        self.catalog()
        self.examples()
        self.known_values()
        self.migration()
        self.variants()
        self.workspace()
        self.window()
        self.panels()
        self.invalid_requests()
        self.invalid_results()
        require(self.report["executable_sha256"] == digest(self.exe),
                "executable changed during verification")
        require(all(digest(Path(p)) == sha for p, sha in self.report["input_sha256"].items()),
                "a validation input changed during verification")
        self.report["status"] = "PASS"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=Path("target/release/sophy"))
    parser.add_argument("--out", type=Path, default=Path("reports/evidence/schema"))
    args = parser.parse_args()
    exe = args.exe.resolve()
    out = Path(os.path.relpath(args.out.resolve(), ROOT))
    os.chdir(ROOT)
    if not exe.is_file():
        parser.error("Sophy executable not found")
    if out.exists() and (not out.is_dir() or any(out.iterdir())):
        parser.error("choose a new or empty evidence directory")
    out.mkdir(parents=True, exist_ok=True)
    audit = Audit(exe, out)
    try:
        audit.run()
    except Exception as exc:
        # Keep a replayable frame sequence without exporting host paths or
        # including fixture values and file content in the stack trace.
        audit.report["stack"] = [
            [Path(frame.filename).name, frame.name, frame.lineno]
            for frame in traceback.extract_tb(exc.__traceback__)
        ]
        detail = str(exc).replace(str(ROOT), ".").replace(str(Path.home()), "~")
        audit.report["error"] = f"{type(exc).__name__}: {detail}"
        print(audit.report["error"], file=sys.stderr)
    write(out / "summary.json", audit.report)
    print(json.dumps({"status": audit.report["status"], "checks": audit.counts,
                      "commands": len(audit.calls)}, sort_keys=True))
    return 0 if audit.report["status"] == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
