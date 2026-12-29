#!/usr/bin/env python3
"""Check pinned LogCombiner parser spellings, controls and test coverage.

This complements executable tests. It cannot by itself prove that a control
works. Pass --evidence pointing to an unfiltered tools/io_compare.py run to
check that every linked case and each graphical event trace were recorded.
"""
import argparse
import csv
import datetime as dt
from pathlib import Path
import json
import re
import subprocess
import xml.etree.ElementTree as ET

from io_compare import ROOT, UTC, catalogue, now, rel, save_json, sha
from io_oracle import require

LAYOUT = {
    "X": ("beastx", "src/dr/app/tools/logcombiner"),
    "FX": ("beast2-app", "src/beastfx/app/tools"),
}
CONTROLS = {
    "X": {
        "fileTypeCombo": "TYPE TREES", "burninTypeCombo": "STATES SAMPLES PERCENT",
        "decimalCheck": "DECIMAL", "renumberOutput": "NUMBER",
        "resampleCheck": "RESAMPLE", "resampleText": "RESAMPLE",
        "fileNameText": "SAVE", "button": "SAVE", "filesTable": "EDIT DROP",
        "addFileAction": "ADD", "removeFileAction": "REMOVE",
    },
    "FX": {
        "fileTypeCombo": "TYPE TREES", "decimalCheck": "DECIMAL",
        "renumberOutput": "NUMBER", "resampleCombo": "NONE RESAMPLE EVERY",
        "resampleText": "RESAMPLE EVERY", "filesTable": "DROP DEFAULT BURN",
        "addButton": "ADD", "delButton": "REMOVE", "fillDownButton": "FILL",
        "fileNameText": "TEXT", "browseButton": "BROWSE",
    },
}


def table(path):
    with path.open(encoding="utf-8", newline="") as stream:
        return {row["id"]: row for row in csv.DictReader(stream, delimiter="\t")}


def audit(profile, refs, versions, discovery, matrix):
    name, package = LAYOUT[profile]
    root = refs / name
    commit = versions[name]["commit"]

    def git(*args):
        return subprocess.check_output(["git", "-C", root, *args])

    require(git("rev-parse", "HEAD").decode().strip() == commit, "wrong reference commit")
    files = {}
    hashes = {}

    def source(path):
        if path not in files:
            data = (root / path).read_bytes()
            require(git("show", f"{commit}:{path}") == data, f"modified source {path}")
            files[path] = data.decode()
            hashes[path] = sha(data)
        return files[path]

    prefix = f"UP-{profile}-COMB-"
    rows = {k: v for k, v in discovery.items() if k.startswith(prefix)}
    for key, row in rows.items():
        revision, path, span = row["source"].split(":")
        bounds = [int(s) for s in span.split("-")]
        require(revision == commit, "source revision mismatch")
        require(1 <= bounds[0] <= bounds[-1] <= len(source(path).splitlines()), f"invalid lines {key}")
        require(row["entry"] == matrix[key]["upstream"], f"entry mismatch {key}")
        require(all(matrix[key].values()), f"incomplete matrix {key}")
    cli = source(package + "/LogCombiner.java")
    dialog = source(package + "/LogCombinerDialog.java")
    if profile == "X":
        pairs = re.findall(r'new Arguments\.(?:Long|Real)?Option\(\s*"(\w+)"\s*,\s*(?:"(\w+)"|null)', cli)
        flags = {"-" + spelling for pair in pairs for spelling in pair if spelling}
        controls = set(re.findall(
            r'(\w+)\s*=\s*new (?:JComboBox|JCheckBox|WholeNumberField|JTextField|JTable|JButton|AbstractAction)\(',
            dialog))
        require('"Run", "Quit"' in dialog, "Swing action set changed")
        require(len(re.findall(r'\brescaleTree\s*\(', cli)) == 1, "tree scaling call sites changed")
        actions = ["RUN", "QUIT"]
    else:
        flags = set(re.findall(r'args\[i\]\.equals\("(-[\w-]+)"\)', cli))
        fxml = ET.fromstring(source(package + "/logcombiner.fxml"))
        controls = {v for element in fxml.iter() if not element.tag.endswith("Label")
                    for k, v in element.attrib.items() if k.endswith("}id")}
        handlers = source(package + "/LogCombinerController.java")
        require(all(v in handlers for v in controls), "missing FXML control handler")
        require("Alert.OK_CANCEL_OPTION" in dialog, "JavaFX action set changed")
        require("resampleCheck" not in controls, "retired checkbox became active")
        actions = ["RUN", "CANCEL"]
    require(flags and controls == CONTROLS[profile].keys(), f"{profile} control inventory changed")
    spellings = {}
    for flag in sorted(flags):
        keys = [k for k, row in rows.items() if "-CLI-" in k and flag in row["entry"].split()]
        require(keys, f"unmapped option {profile} {flag}")
        spellings[flag] = keys
    events = {suffix for value in CONTROLS[profile].values() for suffix in value.split()}
    gui = {prefix + "GUI-" + suffix for suffix in events.union(actions)}
    require(gui == {k for k in rows if "-GUI-" in k}, "unmapped GUI event")
    return {"reference": name, "commit": commit, "source_sha256": hashes,
            "spellings": spellings, "controls": CONTROLS[profile], "dialog_actions": actions,
            "gui_entries": len(gui), "cli_entries": len(rows) - len(gui)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--refs", type=Path, default=Path("references"))
    parser.add_argument("--evidence", type=Path)
    parser.add_argument("--out", type=Path, default=Path("reports/evidence/io-inventory-" +
                                                       dt.datetime.now(UTC).strftime("%Y%m%d-%H%M%S") + ".json"))
    args = parser.parse_args()
    require(ROOT in args.out.resolve().parents and not args.out.exists(), "choose a fresh local output")
    cases = catalogue()
    versions = table(ROOT / "specs/references.tsv")
    discovery = table(ROOT / "docs/io-discovery.tsv")
    matrix = table(ROOT / "docs/io-matrix.tsv")
    report = {"time": now(), "entries": len(matrix), "cases": len(cases),
              "references": {name: audit(name, args.refs, versions, discovery, matrix) for name in LAYOUT},
              "driver_sha256": sha(Path(__file__).read_bytes())}
    if args.evidence:
        folder = args.evidence
        summary = json.loads((folder / "summary.json").read_text())
        require(not summary["mismatches"] and set(summary["verified"]) == cases.keys(), "incomplete comparison")
        environment = (folder / "environment.json").read_bytes()
        hashes = json.loads(environment)["driver_sha256"]
        for doc in ["io-matrix.tsv", "io-discovery.tsv"]:
            require(hashes[doc] == sha((ROOT / "docs" / doc).read_bytes()), "inventory changed after comparison")
        traces = {}
        for case, keys in cases.items():
            data = (folder / (case + ".json")).read_bytes()
            record = json.loads(data)
            require(record["environment_sha256"] == sha(environment), f"environment mismatch {case}")
            require(record["result"] == "verified" and record["discovery_ids"] == keys, f"case mismatch {case}")
            for artifact in record.get("artifacts", {}).values():
                path = (ROOT / artifact["path"]).resolve()
                require(folder.resolve() in path.parents and sha(path.read_bytes()) == artifact["sha256"],
                        f"modified output {case}")
            if case in ("X-repeat", "FX-repeat"):
                source = ROOT / record["artifacts"]["reference.log"]["path"]
                states = [int(line.split()[0]) for line in source.read_text().splitlines()[1:]]
                require(states == ([0, 1000, 1000] if case == "X-repeat" else [0, 1000, 2000]),
                        f"duplicate-state behavior changed {case}")
            if case == "FX-particles":
                require(record["particle_exception_after_output"] and record["byte_equal"],
                        "particle post-write behavior changed")
            if case in ("X-translate", "FX-translate"):
                require(not record["semantic_reference_match"] and record["exact_descendant_sets"]
                        and record["reference_anomaly"], f"translation behavior changed {case}")
            if record["gui"]:
                for stream in ["stdout", "stderr"]:
                    item = record["upstream"][stream]
                    require(item["redacted_sha256"] == sha((ROOT / item["path"]).read_bytes()),
                            f"invalid GUI trace {case}")
            traces[case] = sha(data)
        report.update(evidence=rel(folder), comparison_sha256=traces)
    args.out.parent.mkdir(parents=True, exist_ok=True)
    save_json(args.out, report)
    print(f"{report['entries']} entries, {len(cases)} cases, runtime evidence checked={bool(args.evidence)}")


if __name__ == "__main__":
    main()
