#!/usr/bin/env python3
"""Check the Windows histogram and SkyGrid regression against Rust and Tracer.

This is a development-only verifier for the 77-column regression, with a
separate Java oracle and a locally installed PyMuPDF. No input is distributed.
"""
import argparse
import csv
import hashlib
import json
import math
from pathlib import Path
import re
import subprocess
import xml.etree.ElementTree as ET

import pymupdf
from trace_history import compare


def digest(path):
    with path.open("rb") as stream:
        sha = hashlib.sha256()
        for chunk in iter(lambda: stream.read(1 << 20), b""):
            sha.update(chunk)
        return sha.hexdigest()


def rgb(color):
    return "#" + "".join(f"{round(value * 255):02x}" for value in color)


def near(a, b):
    # SVG vertices have three decimal places in pt. The PDF backend uses f32.
    assert abs(a - b) <= 0.001, (a, b)


def vectors(folder, name, info):
    svg = folder / (name + ".svg")
    pdf = folder / (name + ".pdf")
    assert digest(svg) == info["svg"] and digest(pdf) == info["pdf"]
    xml = ET.parse(svg)
    frames = [tuple(float(frame.get(k)) for k in ("x", "y", "width", "height"))
              for frame in xml.findall(".//{*}clipPath/{*}rect")]
    panels = xml.findall(".//{*}g[@clip-path]")
    with pymupdf.open(pdf) as doc:
        assert len(doc) == 1 and not doc[0].get_images()
        paths = doc[0].get_drawings()
        text = doc[0].get_text()
    assert len(panels) == len(frames) == info["panes"]
    for x, y, width, height in frames:
        assert width == height > 0
        assert any(p["type"] == "s" and tuple(p["rect"]) == (x, y, x + width, y + height)
                   for p in paths)
    return frames, panels, paths, text


def histograms(figure, layers):
    frames, panels, paths, text = figure
    extents = [(0.2086, 0.2096), (0.287, 0.2884), (0.2908, 0.2922)]
    assert len(layers) == len(frames) == 3
    totals = []
    for i, ((left, top, width, height), panel, layer, (lo, hi)) in enumerate(
            zip(frames, panels, layers, extents), 1):
        assert f"frequencies{i}" in text
        points, paint = layer["points"], layer["paint"]
        pdf = [p for p in paths if p["type"] == "fs" and top <= p["rect"].y0 < top + height]
        drawn = [item for item in panel if float(item.get("height")) > 0]
        assert len(panel) == len(points) and len(drawn) == len(pdf) == sum(y > 0 for x, y in points)
        dx = points[1][0] - points[0][0]
        for item, (x, y) in zip(panel, points):
            assert item.get("fill") == item.get("stroke") == paint["color"]
            assert float(item.get("fill-opacity")) == paint["alpha"]
            assert float(item.get("stroke-width")) == 0.65
            near(float(item.get("x")), left + (x - dx / 2 - lo) * width / (hi - lo))
            near(float(item.get("width")), dx * width / (hi - lo))
            near(float(item.get("y")), top + height * (1 - y / 4000))
            near(float(item.get("height")), y * height / 4000)
        for item, path in zip(drawn, pdf):
            assert rgb(path["color"]) == rgb(path["fill"]) == paint["color"]
            near(path["fill_opacity"], paint["alpha"])
            near(path["width"], 0.65)
            rect = path["rect"]
            for k, v in zip(("x", "y", "width", "height"), (rect.x0, rect.y0, rect.width, rect.height)):
                near(v, float(item.get(k)))
        totals.append({"column": f"frequencies{i}", "x": [lo, hi], "y": [0, 4000],
                       "bins_with_edges": len(panel), "positive_bins": len(drawn),
                       "side_pt": width, "fill_and_stroke": paint["color"], "alpha": paint["alpha"]})
    return totals


def skygrid(figure, history):
    frames, panels, paths, text = figure
    assert len(frames) == 1 and "log10" in text
    left, top, width, height = frames[0]
    preview = history["preview"][0]
    x0, x1 = preview["axis"]["x"]
    lo, hi = map(math.log10, preview["axis"]["y"])
    color = preview["paint"]["color"]
    band, *guides, center = panels[0]
    assert band.get("class") == "credible-band" and band.get("fill") == center.get("stroke") == color
    assert float(band.get("fill-opacity")) == preview["axis"]["band_alpha"]
    points = history["points"]

    def project(p, field):
        return (left + (p["time"] - x0) * width / (x1 - x0),
                top + height * (hi - math.log10(p[field])) / (hi - lo))

    expected = [project(p, "median") for p in points]
    outline = [project(p, "upper") for p in points] + [project(p, "lower") for p in reversed(points)]
    lines = [path for path in paths if len(path["items"]) >= len(points) - 1]
    assert len(lines) == 2
    for svg, pdf, projected in [(center, lines[1], expected), (band, lines[0], outline)]:
        vertices = re.findall(r"[ML]([-\d.]+) ([-\d.]+)", svg.get("d"))
        actual = [item[1] for item in pdf["items"]]
        if pdf["type"] == "s":
            actual.append(pdf["items"][-1][2])
            assert rgb(pdf["color"]) == color
        else:
            assert rgb(pdf["fill"]) == color
            near(pdf["fill_opacity"], preview["axis"]["band_alpha"])
        assert len(vertices) == len(actual) == len(projected)
        for vertex, path, ref in zip(vertices, actual, projected):
            for a, b, c in zip(vertex, path, ref):
                near(float(a), c)
                near(b, c)
    assert len(guides) == len(preview["root_lines"])
    for guide, (position, _) in zip(guides, preview["root_lines"]):
        assert guide.get("class") == "root-guide"
        x = left + (position - x0) * width / (x1 - x0)
        near(float(guide.get("d").split()[0][1:]), x)
        assert any(p["rect"].height == height and abs(p["rect"].x0 - x) < 0.001 for p in paths)
    return {"median_vertices": len(expected), "interval_vertices": len(outline),
            "root_guides": len(guides), "side_pt": width}


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for name in ["log", "bin", "run", "oracle", "out"]:
        ap.add_argument("--" + name, required=True, type=Path)
    args = ap.parse_args()
    if not __debug__:
        raise RuntimeError("Assertions must be enabled")
    exe = args.bin / "sophy"
    session = json.loads((args.run / "summary.json").read_bytes())
    checks = session["checks"]
    assert session["status"] == "PASS" and checks["no_page_errors"] and checks["skygrid"]["cli_equal"]
    assert digest(args.log) == (args.run / "input.sha256").read_text().split()[0]

    def engine(*cmd):
        return json.loads(subprocess.check_output([exe, *cmd, "--burnin-percent", "10",
                                                   "--preview-width", "1200", args.log], timeout=30))

    hist = engine("trace", "--panel", "histogram", "--plot-columns", "1/3",
                  "--column", "frequencies1", "--column", "frequencies2", "--column", "frequencies3")
    history, = engine("demography", "--model", "skygrid", "--compat", "tracer", "--solid-interval")
    with args.log.open() as source:
        assert len(next(source).strip().split()) == 78
        states = [int(line.split(None, 1)[0]) for line in source if line.strip()]
    with (args.oracle / "analysis.tsv").open() as table:
        original = {(r["phase"], r["name"]): (r["value"], r["details"])
                    for r in csv.DictReader(table, delimiter="\t")}
    dropped = int(original["selection", "burnin"][1])
    retained, step = map(int, original["selection", "retained"])
    start, end = map(int, original["selection", "extent"])
    assert states[dropped:] == list(range(start, end + 1, step))
    assert len(states) - dropped == retained == 8827
    for row in [*hist, history]:
        assert (row["removed"], row["retained"], row["first_state"], row["last_state"]) == (
            dropped, retained, start, end)
    for result, win in zip(hist, checks["parameters"], strict=True):
        assert win == {"count": result["retained"], "mean": result["mean"], "ess": result["ess"]}
    diff = list(compare("skygrid", history["points"], args.oracle / "skygrid.tsv"))
    assert all(row[-1] for row in diff) and len(diff) == 246
    preview = history["preview"][0]
    assert preview["axis"] == checks["skygrid"]["axis"]
    for k, field in [("x", "range"), ("y", "LogAxis")]:
        assert preview["axis"][k] == list(map(float, original["axis", field]))
    assert [x for x, _ in preview["root_lines"]] == [
        float(original["root", key][0]) for key in ("timeLower", "timeMedian")]
    figures = {k: vectors(args.run, k, v) for k, v in checks.items()
               if isinstance(v, dict) and "panes" in v}
    assert checks["export_press_stable"]
    assert {k:len(v[0]) for k,v in figures.items()} == {
        "combine-chain.trace-marginal": 3, "two-visible": 2, "zoomed": 3,
        "overlay": 1, "relative-histogram": 3, "density": 3, "lanes": 3,
        "combine-chain.demography-skygrid": 1, "mean-linear": 1, "mean-hidden": 1}
    assert len(checks["parameters"]) == len(hist) == 3
    report = {"status": "PASS", "source_sha256": digest(args.log),
              "linux_cli": digest(exe), "windows_gui": session["desktop_sha256"],
              "windows_cli": session["cli_sha256"], "pdf_reader": pymupdf.VersionBind,
              "states": {"removed": dropped, "retained": retained, "first": start, "last": end,
                         "step": step, "all_states_checked": True},
              "tracer": {"values": len(diff) - 1, "max_absolute": max(row[-2] for row in diff),
                         "max_scaled": max(row[-2] / max(1, abs(row[3])) for row in diff),
                         "threshold": 1e-10, "axis": preview["axis"], "guides": preview["root_lines"]},
              "square_panes": {k: len(v[0]) for k, v in figures.items()},
              "histograms": histograms(figures["combine-chain.trace-marginal"], hist[0]["preview"]),
              "skygrid": skygrid(figures["combine-chain.demography-skygrid"], history)}
    with args.out.open("x") as stream:
        json.dump(report, stream, indent=2, allow_nan=False)
    print("PASS", report["tracer"]["values"], "reference values and", len(figures), "PDF/SVG pairs")


if __name__ == "__main__":
    main()
