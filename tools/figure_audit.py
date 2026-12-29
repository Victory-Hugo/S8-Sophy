#!/usr/bin/env python3
"""Audit Sophy headless chart exports using synthetic input, Poppler and librsvg."""

import argparse
import csv
import hashlib
import json
import math
import os
import re
import statistics
import subprocess
import shutil
import sys
import unicodedata
from collections import Counter
from dataclasses import dataclass, replace as dataclass_replace
from functools import lru_cache
from pathlib import Path
from xml.etree import ElementTree as ET

import numpy as np
from PIL import Image, ImageFilter, ImageFont, __version__ as pillow_version

ROOT = Path(__file__).resolve().parents[1]
NOTO = Path("crates/trace/assets/NotoSans-Regular.ttf")
CJK = Path("/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc")
PANELS = "estimates interval trace density kde histogram violin box bar scatter bubble group correlation joint acf diagnostics".split()
LEGENDS = "none left right top top-left top-right bottom bottom-left bottom-right".split()
WIDE = "W" * 80
MANY = [f"p{i:02}" for i in range(12)]
GROUPS = ("north & east", "south β", "west <3")
PALETTE = "0072b2 56b4e9 009e73 f5c710 e69f00 d55e00 8ecae6 219ebc 023047 ffb703 fb8500".split()
DIV = "5b53a4 3f77b5 439bb5 64c0a6 8cd1a4 b5e1a2 daf09a f1f9a9 fefebd feeda1 fed683 fdb768 f99153 f36b43 df4e4b c52c4b a20643".split()
MONO = "0b0405 251729 382a54 413f80 395d9c 357ba2 3497a9 3eb4ad 60ceac a9e1bd def5e5".split()
DASH = ("none", "7 3", "2 3", "9 3 2 3")
EMPTY = "No finite observations in this interval"
NUMBER = r"[-+]?(?:\d*\.)?\d+(?:[eE][-+]?\d+)?"
DPI = 144
SCALE = DPI / 72


def check(ok, reason):
    if not ok:
        raise ValueError(reason)


def sha(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            h.update(block)
    return h.hexdigest()


def save(path, payload):
    with path.open("x", encoding="utf-8") as f:
        json.dump(payload, f, ensure_ascii=False, allow_nan=False, indent=2)
        f.write("\n")


def strict_number(v):
    x = float(v)
    check(math.isfinite(x), f"nonfinite value {v!r}")
    return x


def generate(out):
    """Small deterministic, independent of all local research directories."""
    logs = []
    for j in range(3):
        rows = []
        for i in range(48):
            state = i * 10 + (1_000_000_000 if j == 2 else 0)
            row = dict(state=state, u=(10 + 17*i % 53 + j) / 10,
                       v=(65 - 7*i % 47 + j) / 10, w=(11 + i % 29) / 7,
                       gap="NA" if i in (6, 8, 31) else (11 + 7*i % 59) / 10,
                       grp=GROUPS[i % 3], side="hot" if i % 7 else "cold",
                       sparse=(f"rare {i}" if i < 7 else "common"),
                       clock=f"2024-01-{i%29+1:02}", category=("D" if i%2 else WIDE))
            row.update({name: 0.25 + col/2 + i/36 for col, name in enumerate(MANY)})
            rows.append(row)
        with (out/f"draws-{j}.tsv").open("x", encoding="utf-8", newline="") as f:
            writer = csv.DictWriter(f, fieldnames=list(rows[0]), delimiter="\t", lineterminator="\n")
            writer.writeheader()
            writer.writerows(rows)
        logs.append(rows)
    (out/"invalid.ttf").write_bytes(b"synthetic invalid font\n")
    return logs


@dataclass(frozen=True)
class Chart:
    key: str
    panel: str
    columns: str
    axis: tuple
    x: tuple | None
    y: tuple | None
    opts: tuple = ()
    legend: str = "right"
    burn: int = 0
    inputs: tuple = (0,)
    title: str = ""
    error: str = ""


def cases(font, out):
    trace = ("Original state", "Value")
    density = ("Value", "Density")
    groups = ("Parameter or group", "Value")
    states = (-10, 480)
    unit = (0, 8)
    curve = ("--bandwidth", "0.5", "--density-grid", "128")
    return [
        Chart("analyse-default", "estimates", "u", density, (-1, 9), (0, 0.6),
              ("--bins", "8"), title="Estimates"),
        Chart("tracer-default", "trace", "u", trace, states, unit,
              ("--compat", "tracer"), "none", title="Trace"),
        Chart("overlays", "trace", "u v", trace, states, unit,
              ("--group-by", "both", "--display-burnin"), "top", 6, (0, 1)),
        Chart("points", "trace", "u v", trace, states, unit,
              ("--group-by", "file", "--hide-burnin", "--style", "points"), "bottom", 6, (0, 1)),
        Chart("gaps", "trace", "gap", trace, states, unit, legend="top-right"),
        Chart("one", "trace", "u", trace, states, unit, burn=47),
        Chart("empty-range", "trace", "u", trace, (800, 900), unit, legend="none"),
        Chart("dense-legend", "trace", " ".join(MANY), trace, states, unit, legend="left"),
        Chart("long", "trace", "u", trace, states, unit, ("--rename", f"u={WIDE}"), title=WIDE),
        Chart("xml", "trace", "u", trace, states, unit, ("--style", "cross"),
              "top-left", title='A < B & "quoted" · μ Δ'),
        Chart("cjk", "trace", "u", trace, states, unit, ("--plot-font", font),
              "bottom-right", title="历史与参数 · 轨迹 αβ"),
        Chart("offset", "trace", "u", trace, (999999990, 1000000480), unit, inputs=(2,)),
        Chart("estimates", "estimates", "u v", groups, None, unit, legend="bottom-left"),
        Chart("interval", "interval", "u", groups, None, unit),
        Chart("box", "box", "u v", groups, None, unit),
        Chart("violin", "violin", "u v", groups, None, (-4, 12), curve),
        Chart("histogram", "histogram", "u", density, (-1, 9), (0, 0.6), ("--bins", "8")),
        Chart("calendar", "histogram", "clock", ("decimal year", "Density"),
              (2023.98, 2024.1), (0, 35), ("--types", "clock=time", "--bins", "6")),
        Chart("density", "density", "u v", ("Value", "Relative density"), (-4, 12), (0, 1.1),
              curve + ("--relative",)),
        Chart("kde", "kde", "u", density, (-4, 12), (0, 0.6), curve),
        Chart("bar", "bar", "grp", ("grp", "Probability"), None, (0, 0.5)),
        Chart("rotated", "bar", "category", ("category", "Probability"), None, (0, 0.6)),
        Chart("bubble", "bubble", "grp side", ("grp", "side"), None, None),
        Chart("bubble-rare", "bubble", "grp sparse", ("grp", "sparse"), None, None),
        Chart("group", "group", "u grp", groups, None, unit, ("--group-style", "box")),
        Chart("joint", "joint", "u v", ("u", "v"), unit, unit, ("--style", "points")),
        Chart("scatter", "scatter", "u gap", ("u", "gap"), unit, unit, ("--translucent",)),
        Chart("wide-axes", "scatter", "u v", (WIDE, "X"+WIDE), unit, unit,
              ("--rename", f"u={WIDE},v=X{WIDE}"), "none"),
        Chart("correlation", "correlation", "u v gap w", ("Pearson correlation", ""),
              None, None, ("--show-points",), "none"),
        Chart("acf", "acf", "u", ("Lag in retained draws", "Correlation"),
              (-1, 13), (-1.1, 1.1), ("--lags", "12")),
        Chart("diagnostics", "diagnostics", "u", ("Original state", "ess"),
              states, (0, 55), ("--diagnostic-step", "50", "--metric", "ess"), inputs=(0, 1)),
        Chart("history", "demography", "", ("Time", "population"), (-1, 11), unit,
              ("--model", "constant", "--map", "n0=u", "--bins", "21",
               "--time-range", "0..10", "--solid-interval")),
        Chart("temporal", "demography", "", ("Time", "population", "Time", "probability/time"),
              (-1, 11), None, ("--model", "temporal", "--overlay", "constant,time-density",
                                 "--map", "n0=u", "--density-column", "v", "--bins", "11",
                                 "--time-range", "0..10", "--center", "mean")),
        Chart("missing-glyph", "trace", "u", trace, states, unit, title="Missing \U0010ffff",
              error="no chart glyph for U+10FFFF"),
        Chart("broken-font", "trace", "u", trace, states, unit,
              ("--plot-font", out/"invalid.ttf"), title="日期", error="invalid chart font"),
        Chart("over-page", "trace", "u", trace, states, unit, title=WIDE*12,
              error="plot exceeds a 14,400-point page"),
    ]


def parse_table(case, folder, output):
    with (folder/"points.tsv").open(encoding="utf-8", newline="") as f:
        rows = list(csv.DictReader(f, delimiter="\t"))
    layers = {}
    if case.panel == "demography":
        for row in rows:
            row.update(layer=f"{row['chain']} · {row['model']}", kind="demography",
                       parameter=row["model"], group="", x=row["time"],
                       y=row["mean"] if "--center" in case.opts else row["median"])
    for row in rows:
        check(row.get("panel", case.panel) == case.panel, "wrong panel in data table")
        layers.setdefault(row["layer"], []).append(row)
    check(rows and layers, "empty panel data")
    if case.panel != "demography":
        check(output[0]["panel"] == case.panel, "wrong JSON panel")
        meta = output[0]["layers"]
        check(list(layers) == [m["label"] for m in meta], "layer order mismatch")
        for data, item in zip(layers.values(), meta, strict=True):
            check(len(data) == item["points"] and data[0]["kind"] == item["kind"] and
                  data[0]["parameter"] == item["column"] and int(data[0]["chain"]) == item["chain"],
                  "layer identity or point count mismatch")
    else:
        check(list(layers) == [f"{h['chain']} · {h['model']}" for h in output],
              "population models changed order")
    names = case.columns.split()
    if case.panel in ("joint", "scatter", "bubble"):
        names = [" × ".join(case.axis)]
    elif case.panel == "demography":
        names = ["constant", "time-density"] if case.key == "temporal" else ["constant"]
    elif case.panel == "correlation":
        names = ["correlation"]
    elif case.panel == "diagnostics":
        names = ["u ess"]
    elif case.key == "long":
        names = [WIDE]
    expected = [f"{i+1} · {name}" for i in range(len(case.inputs)) for name in names]
    if case.panel == "group":
        expected = [f"1 · u | grp = {level}" for level in GROUPS]
    check(list(layers) == expected, "synthetic input labels differ from plot series")
    return layers


def quantile(values, p):
    ordered = sorted(values)
    index = p * (len(values)-1)
    lo, hi = math.floor(index), math.ceil(index)
    return ordered[lo] + (index-lo) * (ordered[hi]-ordered[lo])


def compare_kernel(data, values, close, violin):
    # Direct discrete convolution of linearly apportioned draw masses.
    # This is independent of the production FFT.
    n, h = 128, 0.5
    lo, hi = min(values) - 7*h, max(values) + 7*h
    dx = (hi - lo)/(n-1)
    mass = [0.] * n
    for value in values:
        u = (value - lo) / dx
        a, b = math.floor(u), math.floor(u)+1
        mass[a] += b-u
        mass[b] += u-a
    curve = [math.fsum(y*math.exp(-0.5*((i-j)*dx/h)**2) for j, y in enumerate(mass))
             for i in range(n)]
    area = dx * math.fsum((a+b)/2 for a, b in zip(curve, curve[1:]))
    scale = ((0.4 if violin else 1.)/max(curve)) if data[0]["relative"] == "true" else 1/area
    expected = [(lo+dx*i, density*scale) for i, density in enumerate(curve)]
    if violin:
        expected += [(x, -y) for x, y in reversed(expected)]
    for p, (x, y) in zip(data, expected, strict=True):
        close(p["x"], x, "kernel grid")
        close(p["y"], y, "kernel ordinate")
        close(p["width"], dx, "kernel grid spacing")
        close(p["bandwidth"], h, "kernel bandwidth")


def science(case, layers, logs, result):
    stats = {"count": 0, "max_scaled_difference": 0.}

    def close(actual, expected, field):
        a, b = strict_number(actual), strict_number(expected)
        diff = abs(a-b)/max(1, abs(b))
        check(diff <= 1e-10, f"{field} {a} differs from {b}")
        stats["max_scaled_difference"] = max(stats["max_scaled_difference"], diff)
        stats["count"] += 1

    for layer, data in layers.items():
        head = data[0]
        kind = head["kind"]
        name = head["parameter"]
        source = logs[case.inputs[int(head["chain"])-1]]
        selected = source[case.burn:]
        if kind == "trace":
            if case.key == "long":
                name = "u"
            displayed = source if "--display-burnin" in case.opts else selected
            for p, row in zip(data, displayed, strict=True):
                check(int(p["x"]) == row["state"] == int(p["state"]), "trace state")
                check((p["burnin"] == "true") == (int(p["index"]) < case.burn), "burn-in flag")
                check(source[int(p["index"])] == row, "trace original index")
                check(p["y"] == "NA" if row[name] == "NA" else float(p["y"]) == row[name],
                      "trace value")
                stats["count"] += 4
        elif kind == "scatter":
            a, b = case.columns.split()
            paired = [i for i, row in enumerate(source) if row[a] != "NA" and row[b] != "NA"]
            for p, index in zip(data, paired, strict=True):
                check(int(p["index"]) == int(p["peer_index"]) == index, "scatter indices")
                close(p["x"], source[index][a], "scatter x")
                close(p["y"], source[index][b], "scatter y")
        elif kind == "correlation":
            check(len(data) == len(case.columns.split())**2, "matrix dimensions")
            for p in data:
                pairs = [(r[p["x_label"]], r[p["y_label"]]) for r in selected]
                pairs = [v for v in pairs if "NA" not in v]
                check(int(p["count"]) == len(pairs), "matrix complete pair count")
                close(p["weight"], statistics.correlation(*zip(*pairs)), "correlation")
        elif kind == "bubble":
            second = case.columns.split()[1]
            joint = Counter((r["grp"], r[second]) for r in selected)
            for p in data:
                x, y = p["x_label"], p["y_label"]
                k = joint[x, y]
                check(int(p["count"]) == k and
                      int(p["marginal_x"]) == sum(r["grp"] == x for r in selected) and
                      int(p["marginal_y"]) == sum(r[second] == y for r in selected), "joint cells")
                for key in ("probability", "weight"):
                    close(p[key], k/len(selected), "joint probability")
        elif kind == "bar":
            counts = Counter(r[name] for r in selected)
            check({p["x_label"]: int(p["count"]) for p in data} == counts, "category counts")
            for p in data:
                close(p["y"], counts[p["x_label"]]/len(selected), "bar frequency")
        elif kind in ("kde", "violin", "box", "interval", "histogram"):
            values = [r[name] for r in selected if not head["group"] or r["grp"] == head["group"]]
            if name == "clock":
                values = [2024+(int(s[-2:])-1)/366 for s in values]
            if kind == "histogram":
                bins = 6 if name == "clock" else 8
                check(len(data) == bins+2 and sum(int(p["count"]) for p in data) == len(values),
                      "histogram bin or draw counts")
                width = (max(values)-min(values))/bins
                counts = Counter(min(int((v-min(values))/width), bins-1) for v in values)
                for j, p in enumerate(data):
                    check(int(p["count"]) == counts[j-1], "histogram bin counts")
                    close(p["width"], width, "bin width")
                    close(p["x"], min(values)+(j-.5)*width, "bin center")
                    close(p["y"], counts[j-1]/len(values)/width, "bin height")
            if kind in ("kde", "violin"):
                compare_kernel(data, values, close, kind == "violin")
            if kind in ("box", "violin", "interval"):
                close(head["median"], statistics.median(values), "median")
                close(head["mean"], statistics.fmean(values), "mean")
                if kind == "box":
                    lo, hi = quantile(values, .25), quantile(values, .75)
                    span = 1.5 * (hi-lo)
                    values = [v for v in values if lo-span <= v <= hi+span]
                else:
                    ordered = sorted(values)
                    size = math.ceil(.95*len(ordered))
                    lo, hi = min(zip(ordered, ordered[size-1:]), key=lambda p: p[1]-p[0])
                for key, number in (("lower", lo), ("upper", hi),
                                    ("whisker_min", min(values)), ("whisker_max", max(values))):
                    close(head[key], number, key)
        elif kind == "acf":
            values = [r[name] for r in selected]
            centered = [x-statistics.fmean(values) for x in values]
            var = statistics.pvariance(values)
            for j, p in enumerate(data):
                check(int(p["count"]) == len(values)-j, "ACF pair count")
                cov = statistics.fmean(a*b for a, b in zip(centered, centered[j:]))
                close(p["y"], cov/var, "lag correlation")
        elif kind == "diagnostics":
            for p, point in zip(data, result[0]["diagnostic_series"], strict=True):
                check(point["state"] == int(p["state"]), "diagnostic state")
                ess = point["ess"][int(head["chain"])-1]
                if ess is None:
                    check(p["y"] == "NA", "diagnostic missing reason")
                else:
                    close(p["y"], ess, "displayed ESS")
        elif kind == "demography":
            if name == "constant":
                values = [r["u"] for r in selected]
                for p in data:
                    for key, estimate in (("mean", statistics.fmean(values)),
                                          ("median", statistics.median(values)),
                                          ("lower", quantile(values, .025)),
                                          ("upper", quantile(values, .975))):
                        close(p[key], estimate, "population "+key)
            else:
                check(name == "time-density", "unexpected population model")
                counts = Counter(int(r["v"]) for r in selected)
                for i, p in enumerate(data):
                    check(int(p["count"]) == counts[i-1], "time bin identity")
                    close(p["mean"], counts[i-1]/len(selected), "time density")
        else:
            raise ValueError(f"unknown layer {kind}")
    check(stats["count"] > 0, "no science values checked")
    return stats


def ramp(colors, f):
    t = min(1, max(0, f))*(len(colors)-1)
    i = min(len(colors)-2, int(t))
    left, right = (bytes.fromhex(color) for color in colors[i:i+2])
    return "#" + bytes(int(a+(b-a)*(t-i)+.5) for a, b in zip(left, right)).hex()


def expected_colors(case, layers):
    names = []
    for data in layers.values():
        row = data[0]
        if "file" in case.opts:
            names.append(row["chain"])
        elif "both" in case.opts:
            names.append(row["layer"])
        else:
            names.append(row["group"] or row["parameter"])
    distinct = list(dict.fromkeys(names))
    count = len(distinct)
    # Independently enumerated from tidyplots 0.4.0 downsample_vector().
    keys = {2: [0, 5], 3: [0, 2, 5], 4: [0, 1, 3, 5], 5: [0, 1, 2, 3, 5]}.get(count, range(count))
    return [("#"+PALETTE[keys[i]] if count <= 11 else ramp(PALETTE, i/(count-1)))
            for i in map(distinct.index, names)]


def coordinates(el, keys):
    return tuple(strict_number(el.attrib[k]) for k in keys.split())


def path_points(el):
    return [(cmd, float(x), float(y)) for cmd, x, y in
            re.findall(rf"([ML])({NUMBER}) ({NUMBER})", el.attrib["d"])]


def contrast(a, b):
    def luminance(color):
        color = {"white": "#ffffff", "black": "#000000"}.get(color, color)
        def linear(channel):
            c = channel / 255.
            return c/12.92 if c <= .04045 else ((c+.055)/1.055)**2.4
        rgb = bytes.fromhex(color.removeprefix("#"))
        return sum(k*linear(c) for k, c in zip((.2126, .7152, .0722), rgb, strict=True))
    lo, hi = sorted((luminance(a), luminance(b)))
    return (hi+.05)/(lo+.05)


def geometry(case, panes, layers, colors):
    """Reproject exported numbers through deliberately fixed, known viewports."""
    stats = {"coordinates": 0, "max_rounding_fraction": 0., "closed_paths": 0}

    def projected(actual, expected, decimals=3):
        # Rust prints geometric text in whole, two, three or unrounded decimal places.
        quantum = 10.**-decimals
        delta = abs(actual-expected)
        check(delta <= .5*quantum + 1e-8, f"misplaced mark {actual} vs {expected}")
        stats["coordinates"] += 1
        stats["max_rounding_fraction"] = max(stats["max_rounding_fraction"], delta/quantum)

    def point(actual, expected, places=3):
        for a, b in zip(actual, expected, strict=True):
            projected(a, b, places)

    for idx, (layer, data) in enumerate(layers.items()):
        box, drawing = panes[idx if len(panes) > 1 else 0]
        left, top, width, height = box
        head = data[0]
        kind = head["kind"]
        color = colors[idx]
        distinct_x = len({p.get("x_label") for p in data})
        distinct_y = len({p.get("y_label") for p in data})
        xlo, xhi = case.x or (-.5, (len(layers) if kind in ("violin", "interval", "box")
                                    else distinct_x)-.5)
        ylo, yhi = case.y or (-.5, distinct_y-.5)
        if kind == "demography" and case.y is None:
            values = [float(p[k]) for p in data for k in ("y", "lower", "upper") if p[k] != "NA"]
            margin = .06 * (max(values)-min(values))
            ylo, yhi = min(values)-margin, max(values)+margin

        def x(u):
            return left+width*(float(u)-xlo)/(xhi-xlo)

        def y(v):
            return top+height*(yhi-float(v))/(yhi-ylo)

        def path(el, seq, closed=False):
            check(el.attrib["d"].endswith("Z") == closed, "contour closure")
            stats["closed_paths"] += int(closed)
            for (cmd, a, b), (c, u, v) in zip(path_points(el), seq, strict=True):
                check(cmd == c, "subpath crossed a gap or reversed direction")
                point((a, b), (u, v))

        rows = [p for p in data if p["y"] != "NA"]
        paths = list(drawing.iter("path"))
        circles = list(drawing.iter("circle"))
        rects = list(drawing.iter("rect"))
        if kind in ("trace", "kde", "diagnostics", "demography") and \
                "--style" not in case.opts:
            lines = [p for p in paths if p.get("stroke") == color
                     and p.get("stroke-width") == "1.55"
                     and (p.get("stroke-dasharray") == DASH[idx % 4]
                          or p.get("stroke-opacity") == "0.32")]
            expected = []
            previous = None
            for p in data:
                if p["y"] == "NA":
                    previous = None
                    continue
                burn = p.get("burnin") == "true"
                if previous is None or burn != previous:
                    if not expected or burn != expected[-1][0]:
                        expected.append((burn, []))
                    cmd = "M"
                else:
                    cmd = "L"
                expected[-1][1].append((cmd, x(p["x"]), y(p["y"])))
                previous = burn
            for el, (burn, seq) in zip(lines, expected, strict=True):
                path(el, seq)
                check(el.get("stroke-dasharray") == ("3 3" if burn else DASH[idx % 4]),
                      "curve pattern differs from legend")
            if kind == "kde":
                under = [p for p in paths if p.get("fill") == color]
                check(under and all(p.get("fill-opacity") == "0.082" and p.get("stroke") == "none"
                                    and p.get("d").endswith("Z") for p in under), "density fill")
            if case.key in ("one", "gaps"):
                check(len(circles) == 1, "isolated point marker")
                single = rows[0] if case.key == "one" else data[7]
                point(coordinates(circles[0], "cx cy"), (x(single["x"]), y(single["y"])))
            if kind == "demography" and head["model"] == "constant":
                band, = [p for p in paths if p.get("fill-opacity") == ".15" or
                         p.get("stroke-opacity") == ".52"]
                filled = "--solid-interval" in case.opts
                high = [("L" if j else "M", x(p["x"]), y(p["upper"])) for j, p in enumerate(rows)]
                low = [("L" if j or filled else "M", x(p["x"]), y(p["lower"]))
                       for j, p in enumerate(reversed(rows))]
                path(band, high+low, filled)
        elif kind in ("trace", "scatter"):
            if "points" in case.opts:
                for el, p in zip(circles[idx*len(rows):(idx+1)*len(rows)], rows, strict=True):
                    point(coordinates(el, "cx cy"), (x(p["x"]), y(p["y"])))
                    check(el.get("fill") == color, "point color mismatch")
            else:
                for el, p in zip(paths, rows, strict=True):
                    check("m-2 0h4m-2 -2v4" in el.get("d") and el.get("stroke") == color,
                          "wrong scatter symbol")
                    path(el, [("M", x(p["x"]), y(p["y"]))])
        elif kind in ("interval", "violin", "box"):
            container = drawing.findall("g")[idx]
            check(container.get("stroke") == color, "interval color")
            check(container.find("circle").get("fill") == "#ffffff", "mean marker fill")
            body = container.find("path" if kind == "violin" else "rect")
            check(body.get("fill") == color and body.get("fill-opacity") ==
                  ("0.24" if kind == "violin" else "0.19"), "interval fill and opacity")
            point(coordinates(container.find("circle"), "cx cy"), (x(idx), y(head["mean"])), 8)
            if kind == "violin":
                outline = container.find("path")
                seq = [("L" if j else "M", x(idx+float(p["y"])), y(p["x"]))
                       for j, p in enumerate(rows)]
                path(outline, seq, True)
            else:
                el = container.find("rect")
                a, b, w, h = coordinates(el, "x y width height")
                point((a+w/2, b, b+h), (x(idx), y(head["upper"]), y(head["lower"])), 8)
                whiskers, mid = container.findall("path")
                values = list(map(float, re.findall(NUMBER, whiskers.get("d"))))
                point(values[:6], (x(idx), y(head["whisker_max"]), y(head["upper"]),
                                   x(idx), y(head["lower"]), y(head["whisker_min"])), 8)
                point(path_points(mid)[0][1:], (a, y(head["median"])), 8)
        elif kind in ("histogram", "bar"):
            for el, p in zip(rects, rows, strict=True):
                a, b, w, h = coordinates(el, "x y width height")
                span = float(head["width"]) if kind == "histogram" else .78
                point((a, b, w, h), (x(float(p["x"])-span/2), y(p["y"]),
                                     span*width/(xhi-xlo), y(0)-y(p["y"])))
                check(el.get("fill") == el.get("stroke") == color and el.get("fill-opacity") == "0.46"
                      and el.get("stroke-width") == "0.65", "bar fill or outline mismatch")
        elif kind == "acf":
            sticks = [el for el in paths if el.get("stroke") == color]
            for el, p in zip(sticks, rows, strict=True):
                point(map(float, re.findall(NUMBER, el.get("d"))), (x(p["x"]), y(0), y(p["y"])))
            marker, = [el for el in paths if el.get("stroke-dasharray") == "4 3"]
            check(int(head["cutoff"]) == 2, "ACF truncation index")
            point(map(float, re.findall(NUMBER, marker.get("d"))), (x(2), top, height), 8)
        elif kind == "bubble":
            peak = max(float(p["weight"]) for p in rows)
            size = min(width/distinct_x, height/distinct_y)
            for el, p in zip(circles, [p for p in rows if int(p["count"])], strict=True):
                f = float(p["weight"])/peak
                point(coordinates(el, "cx cy r"), (x(p["x"]), y(p["y"]), .37*size*math.sqrt(f)), 2)
                check(el.get("fill") == ramp(MONO, f), "bubble shading")
            texts = list(drawing.iter("text"))
            check([t.text for t in texts] == [r["count"] for r in rows], "bubble count labels")
            parent = {child: g for g in drawing.iter() for child in g}
            ratios = []
            moved = 0
            for text, p in zip(texts, rows, strict=True):
                a, b = coordinates(text, "x y")
                ink = text.get("fill", parent[text].get("fill", "#000000"))
                cx, cy = x(p["x"]), y(p["y"])
                f = float(p["weight"])/peak
                radius = .37*size*math.sqrt(f)
                distance = math.hypot(a-cx, b-.36*float(text.get("font-size"))-cy)
                check(abs(a-cx) < width/distinct_x/2 and abs(b-cy) < height/distinct_y/2,
                      "bubble label outside cell")
                moved += int(distance > radius and f > 0)
                background = ramp(MONO, f) if distance < radius else "#ffffff"
                ratios.append(contrast(ink, background))
            stats["minimum_contrast"] = min(ratios)
            check(min(ratios) >= 4.5, f"bubble label contrast {min(ratios):.3f}")
            check(moved == (7 if case.key == "bubble-rare" else 0), "small bubble labels")
        elif kind == "correlation":
            for el, p in zip(rects, rows, strict=True):
                a, b, w, h = coordinates(el, "x y width height")
                point((a+w/2, b+h/2), (x(p["x"]), y(p["y"])), 8)
                check(el.get("fill") == ramp(DIV, (float(p["weight"])+1)/2), "matrix color")
            check([t.text for t in drawing.iter("text")] ==
                  [format(float(r["weight"]), ".2f") for r in rows], "matrix labels")
            groups = [g for g in drawing.findall("g") if g.find("text") is not None]
            ratios = [contrast(g.get("fill"), cell.get("fill"))
                      for g, cell in zip(groups, rects, strict=True)]
            stats["minimum_contrast"] = min(ratios)
            check(min(ratios) >= 4.5, "matrix contrast")
        else:
            raise ValueError(f"no geometry checks for {kind}")
    check(stats["coordinates"] > 0, "no coordinates projected")
    return stats


def box(x, y, w, h):
    return ((x, y), (x+w, y), (x+w, y+h), (x, y+h))


def overlap(a, b):
    # Separating axis test for rotated tick labels, title and legend swatches.
    for quad in (a, b):
        for x, y in (quad[1], quad[3]):
            dx, dy = x-quad[0][0], y-quad[0][1]
            u = [i*dx+j*dy for i, j in a]
            v = [i*dx+j*dy for i, j in b]
            if max(u) <= min(v) or max(v) <= min(u):
                return False
    return True


@lru_cache(maxsize=12)
def typeface(path, px):
    return ImageFont.truetype(str(path), px)


def text_polygon(el, parents, fallback):
    # Work at 8x resolution to resolve short tick strings. Noto is the
    # bundled primary, the explicitly supplied face covers the CJK title.
    x, y, size = coordinates(el, "x y font-size")
    label = " ".join((el.text or "").split())
    font = typeface(fallback if re.search("[一-龥]", label) else NOTO, round(size*8))
    left, top, right, bottom = font.getbbox(label, anchor="ls")
    advance = font.getlength(label)/8
    shift = {"start": 0, "middle": .5, "end": 1}[el.get("text-anchor")]
    shape = box(x-shift*advance+left/8, y+top/8, (right-left)/8, (bottom-top)/8)
    while el in parents:
        el = parents[el]
        if "transform" in el.attrib:
            check(el.get("transform").startswith("rotate("), "unknown text transform")
            angle, u, v = map(float, re.findall(NUMBER, el.get("transform")))
            check(angle in (-90, 0, 90), f"oblique label angle {angle}")
            c, s = math.cos(math.radians(angle)), math.sin(math.radians(angle))
            shape = tuple((u+(i-u)*c-(j-v)*s, v+(i-u)*s+(j-v)*c) for i, j in shape)
    return shape


def validate_bounds(name, polygon, width, height):
    check(all(0 <= x <= width and 0 <= y <= height for x, y in polygon),
          f"{name!r} extends past page")


def validate_clear(name, polygon, other, shape):
    check(not overlap(polygon, shape), f"overlapping {name!r} and {other!r}")


def layout(root, case, layers, font):
    width, height = coordinates(root, "width height")
    check(0 < width <= 14400 and 0 < height <= 14400 and
          list(map(float, root.get("viewBox").split())) == [0, 0, width, height],
          "invalid SVG page")
    parents = {child: g for g in root.iter() for child in g}
    panes = []
    for clip in root.iter("clipPath"):
        bounds = coordinates(clip.find("rect"), "x y width height")
        container, = [g for g in root.iter("g") if
                      g.get("clip-path") == f"url(#{clip.get('id')})"]
        panes.append((bounds, container))
    check(len(panes)*2 == len(case.axis), "wrong number of viewports")
    check(root.find("rect").get("fill") == "white", "non-white paper")
    frames = [g for g in root.iter("g") if g.get("class") == "tidy-axes"]
    for frame, ((x, y, w, h), _) in zip(frames, panes, strict=True):
        check(w == h, "publication axes must be physically square")
        axes, *ticks = frame.findall("path")
        check(axes.get("fill") == "none" and re.fullmatch(r"M[^V]+V[^H]+H[^H]+", axes.get("d")),
              "expected an unfilled L-shaped pair of axes")
        check(all(abs(a-b) < 1e-6 for a, b in zip(map(float, re.findall(NUMBER, axes.get("d"))),
                                                  [x, y, y+h, x+w], strict=True)), "axes outside plot")
        check(all(e.get("stroke") == "#000000" and e.get("stroke-width") == ".709"
                  for e in [axes, *ticks]), "inconsistent axis or tick ink")
        check(any(t.get("d").endswith("v4") for t in ticks)
              and any(t.get("d").endswith("h-4") for t in ticks)
              and all(t.get("d").endswith(("v4", "h-4")) for t in ticks), "missing outward ticks")
    inside = {item for _, g in panes for item in g.iter()}
    labels = [el for el in root.iter("text") if el not in inside and el.text]
    check(root.findtext("title") == labels[0].text == case.title, "incorrect or missing title")
    captions = [e.text for e in labels if e.get("font-size") == "13"]
    check(captions == [x for x in case.axis if x], f"axis captions {captions} vs {case.axis}")
    check(any("Over 11 groups." in e.text for e in labels) == (case.key == "dense-legend"),
          "palette overflow warning")
    groups = [e for e in labels if e.get("font-size") == "12"]
    colors = expected_colors(case, layers)
    swatches = [g for g in root.find("g").findall("path") if g.get("stroke-width") == "3"]
    expected = [] if case.legend == "none" else list(layers)
    check([e.text for e in groups] == expected and len(swatches) == len(groups),
          "legend missing, reordered or unexpected")
    shapes = []
    for i, (el, row) in enumerate(zip(swatches, groups, strict=True)):
        check(el.get("stroke") == colors[i] and el.get("stroke-dasharray") == DASH[i % 4],
              "legend color or line style mismatch")
        a, b, span = map(float, re.findall(NUMBER, el.get("d")))
        tx, ty = coordinates(row, "x y")
        check(abs(tx-(a+33)) <= .00051 and abs(ty-(b+4)) <= .00051, "swatch placement")
        shapes.append(("swatch", box(a, b-1.5, span, 3)))
        left, top, w, h = panes[0][0]
        if case.legend.startswith("top"):
            check(b < top, "top legend position")
        elif case.legend.startswith("bottom"):
            check(b > sum(panes[-1][0][1::2]), "bottom legend position")
        elif case.legend == "left":
            check(a+span < left, "left legend position")
        else:
            check(a > left+w, "right legend position")
    for bounds, _ in panes:
        shapes.append(("plot", box(*bounds)))
    polygons = []
    for item in labels:
        area = text_polygon(item, parents, font)
        polygons.append((item.text, area))
        shapes.append((item.text, area))
    for i, (name, polygon) in enumerate(shapes):
        validate_bounds(name, polygon, width, height)
        for other, shape in shapes[:i]:
            validate_clear(name, polygon, other, shape)
    strings = [e.text for e in labels]
    for records in layers.values():
        for row in records:
            for key in ["x_label", "y_label", "group"]:
                if row.get(key):
                    check(row[key] in strings, f"missing category {row[key]}")
    check(any(e.text == EMPTY for e in root.iter("text")) == (case.key == "empty-range"),
          "visible-range notice")
    if case.key == "offset":
        x_ticks = [e.text for e in labels if e.get("font-size") == "11"
                   and e.get("text-anchor") == "middle"]
        check(len(set(x_ticks)) == 6, "narrow range has duplicate tick labels")
    return panes, colors, polygons


def svg(path):
    root = ET.parse(path).getroot()
    for node in root.iter():
        node.tag = node.tag.split("}")[-1]
        check(node.tag in ("svg", "title", "text", "g", "rect", "circle", "path", "clipPath"),
              f"unexpected SVG element {node.tag}")
        for v in node.attrib.values():
            check(not re.search(r"\b(?:nan|inf|infinity)\b", v, re.I), "nonfinite SVG geometry")
    return root


def characters(text):
    return Counter(c for c in unicodedata.normalize("NFKC", text) if not c.isspace())


def pixels(path):
    with Image.open(path) as image:
        rgb = np.array(image.convert("RGB"))
    # The pale chart ground and grid have channel spread <= 20.
    return (rgb.max(axis=2)-rgb.min(axis=2) > 32) | (rgb.max(axis=2) < 145)


def raster_check(svg_png, pdf_png, root, panes, polygons, case):
    left = pixels(svg_png)
    right = pixels(pdf_png)
    w, h = coordinates(root, "width height")
    for mask in (left, right):
        check(abs(mask.shape[0]-h*SCALE) < 1.01 and abs(mask.shape[1]-w*SCALE) < 1.01,
              "render dimensions differ from nominal page")
        for name, area in polygons:
            xx, yy = zip(*area)
            sample = mask[int(min(yy)*SCALE):math.ceil(max(yy)*SCALE),
                          int(min(xx)*SCALE):math.ceil(max(xx)*SCALE)]
            check(sample.any(), f"missing text ink for {name!r}")
    regions = []
    for (a, b, width, height), _ in panes:
        samples = []
        indexes = np.s_[round(b*SCALE):round((b+height)*SCALE),
                        round(a*SCALE):round((a+width)*SCALE)]
        for first, other in ((left, right), (right, left)):
            marks = first[indexes]
            ink = int(marks.sum())
            check(ink >= 8, "no colored or dark marks inside chart")
            # Permit a maximum one-point antialiasing/coordinate envelope.
            expanded = Image.fromarray(other[indexes].astype("uint8")).filter(ImageFilter.MaxFilter(5))
            matched = int(np.count_nonzero(marks & (np.asarray(expanded) > 0)))
            check(matched/ink >= .95, f"SVG/PDF coverage {matched}/{ink}")
            samples.append({"ink_pixels": ink, "matched": matched, "fraction": matched/ink})
        regions.append(samples)
    return {"dpi": DPI, "sides": ["svg", "pdf"], "panes": regions}


def sensitivity(case, layers, logs, output, root, panes, colors, font):
    """Corrupt only temporary expectations. Never rewrite the rendered files."""
    detected = []

    def rejected(name, fn, phrase):
        try:
            fn()
        except ValueError as error:
            check(phrase in str(error), f"{name} failed for the wrong reason: {error}")
            detected.append(name)
            return
        raise ValueError(f"unchecked fault: {name}")

    rejected("title", lambda: layout(root, dataclass_replace(case, title="wrong"), layers, font),
             "incorrect or missing title")
    rejected("axis", lambda: layout(root, dataclass_replace(case, axis=("state", "wrong")),
                                    layers, font), "axis captions")
    rejected("legend", lambda: layout(root, dataclass_replace(case, legend="none"), layers, font),
             "legend missing")
    rejected("placement", lambda: layout(root, dataclass_replace(case, legend="bottom"), layers,
                                         font), "bottom legend position")
    bad = {name: [p.copy() for p in values] for name, values in layers.items()}
    first = bad[next(iter(bad))][0]
    first["y"] = str(float(first["y"])+0.25)
    rejected("coordinate", lambda: geometry(case, panes, bad, colors), "misplaced mark")
    rejected("observation", lambda: science(case, bad, logs, output), "trace value")
    rejected("clipped label", lambda: validate_bounds("test", box(-1, 0, 12, 9), 99, 85),
             "extends past page")
    rejected("overlap", lambda: validate_clear("a", box(4, 4, 15, 9), "b", box(9, 7, 5, 3)),
             "overlapping")
    return detected


def run_case(case, exe, font, out, logs, report):
    folder = out/case.key
    folder.mkdir()
    pdf, vector, table = folder/"chart.pdf", folder/"chart.svg", folder/"points.tsv"

    def invoke(program, arguments, log, expected=0):
        argv = list(map(str, [program, *arguments]))
        environment = dict(os.environ, LC_ALL="C.UTF-8", NO_COLOR="1", RAYON_NUM_THREADS="1")
        result = subprocess.run(argv, stdin=subprocess.DEVNULL, capture_output=True,
                                env=environment, timeout=35, check=False)
        safe = [("@sophy" if a == str(exe) else "@font" if a == str(font) else a) for a in argv]
        report["commands"].append({"argv": safe, "exit": result.returncode, "log": log})
        (folder/log).write_bytes(result.stdout)
        (folder/(log+".err")).write_bytes(result.stderr)
        check(result.returncode == expected, f"{log} unexpected status {result.returncode}")
        check(expected != 0 or not result.stderr, f"{log} reported a diagnostic")
        return result

    action = "demography" if case.panel == "demography" else "trace"
    if case.key == "analyse-default":
        action = "analyse"
    args = [action, "--threads", "1", "--format", "json", "--burnin-samples", case.burn,
            "--pdf", pdf, "--svg", vector, "--panel-data", table, *case.opts]
    if case.key not in ("analyse-default", "tracer-default"):
        args += ["--title", case.title, "--legend", case.legend]
    if action == "trace":
        args += ["--panel", case.panel]
    for k in case.columns.split():
        args += ["--column", k]
    for name, bounds in (("x", case.x), ("y", case.y)):
        if bounds:
            args += [f"--{name}-range={bounds[0]}..{bounds[1]}"]
    result = invoke(exe, [*args, *(out/f"draws-{i}.tsv" for i in case.inputs)],
                    "result.json", 3 if case.error else 0)
    if case.error:
        check(case.error in result.stderr.decode() and not result.stdout, "wrong rejection")
        check(not any(p.exists() for p in (pdf, vector, table)), "published partial outputs")
        report["rejection"] = case.error
        return
    output = json.loads(result.stdout)
    layers = parse_table(case, folder, output)
    report["science"] = science(case, layers, logs, output)
    root = svg(vector)
    panes, colors, polygons = layout(root, case, layers, font)
    report["layout"] = {"labels": len(polygons), "panes": len(panes), "colors": colors,
                        "legend": case.legend, "layers": list(layers)}
    report["geometry"] = geometry(case, panes, layers, colors)
    if case.key == "overlays":
        report["detected_faults"] = sensitivity(case, layers, logs, output, root, panes, colors, font)
    info = invoke("pdfinfo", ["-box", pdf], "info.txt").stdout.decode()
    check(re.search(r"^Pages:\s+1$", info, re.M) and re.search(r"^Page rot:\s+0$", info, re.M),
          "PDF must contain a single unrotated page")
    fonts = invoke("pdffonts", [pdf], "fonts.txt").stdout.decode().splitlines()[2:]
    fonts = [line for line in fonts if line.strip()]
    check(fonts and all(line.split()[-5:-2] == ["yes", "yes", "yes"] for line in fonts),
          "fonts need embedding, subsetting and Unicode maps")
    raw = invoke("pdftotext", ["-bbox", pdf, "-"], "bbox.html").stdout
    document = ET.fromstring(raw)
    page, = document.findall(".//{*}page")
    words = page.findall(".//{*}word")
    width, height = coordinates(root, "width height")
    check(abs(float(page.get("width"))-width) < .01 and
          abs(float(page.get("height"))-height) < .01, "PDF/SVG page mismatch")
    for word in words:
        x, y, r, b = coordinates(word, "xMin yMin xMax yMax")
        check(0 <= x <= r <= width and 0 <= y <= b <= height,
              f"Poppler box outside page: {word.text}")
    expected = characters("".join(e.text or "" for e in root.iter("text")))
    actual = characters("".join(e.text or "" for e in words))
    check("\ufffd" not in actual and actual == expected,
          f"PDF glyph inventory mismatch: {expected-actual}, extra {actual-expected}")
    report["text"] = {"words": len(words), "fonts": len(fonts),
                      "nonspace_characters": sum(actual.values())}
    invoke("pdftoppm", ["-singlefile", "-r", DPI, "-png", pdf, folder/"pdf"], "pdftoppm.txt")
    invoke("rsvg-convert", ["--zoom", SCALE, "--output", folder/"svg.png", vector], "librsvg.txt")
    report["raster"] = raster_check(folder/"svg.png", folder/"pdf.png", root, panes, polygons, case)



def canonical_pieces(path):
    """Use only the NEXUS tokenizer from the tree differential test."""
    if __package__:
        from .tree_compare import read
    else:
        from tree_compare import read
    tree = read(path.read_text(encoding="utf-8-sig"))
    pieces = {}
    for descendants, record in tree.items():
        for domain in ("node", "edge"):
            attrs = record[domain]
            for name, modality in attrs.items():
                match = re.fullmatch(r"(.+)_(\d+)%HPD_modality", name)
                if not match:
                    continue
                trait, level = match.groups()
                check(int(modality) == modality > 0, "invalid component count")
                rings = []
                for i in range(1, int(modality)+1):
                    xs, ys = (attrs[f"{trait}{k}_{level}%HPD_{i}"] for k in (1, 2))
                    polygon = [(strict_number(u), strict_number(v)) for u, v in
                               zip(xs, ys, strict=True)]
                    while len(polygon) > 1 and polygon[0] == polygon[-1]:
                        polygon.pop()
                    check(len(polygon) >= 2, "empty contour segment")
                    pivot = min(polygon)
                    # Include repeated lexicographic minima on either traversal.
                    rotations = [p[j:]+p[:j] for p in (polygon, polygon[::-1])
                                 for j, point in enumerate(p) if point == pivot]
                    rings.append(min(rotations))
                pieces[(descendants, domain, trait, int(level))] = sorted(rings)
    return pieces


def contours(root, case_id, exe, folder, doc):
    base = root / "tree-ref"
    input_path = base / "inputs/two-d.trees"
    meta = base / case_id / "result.json"
    original = base / case_id / "upstream.tree"
    record = json.loads(meta.read_text(encoding="utf-8"))
    check(record["id"] == case_id and record["reference"]["returncode"] == 0 and
          record["reference"]["timeout"] is False, "incomplete original run")
    check(list(record["input_sha256"].values()) == [sha(input_path)], "tree fixture changed")
    check(record["comparison"]["reference_sha256"] == sha(original), "original tree changed")
    doc.update(reference=str(original), reference_sha256=sha(original),
               input_sha256=sha(input_path), metadata=str(meta), metadata_sha256=sha(meta),
               tree_parser_sha256=sha(Path("tools/tree_compare.py")))
    levels = [50, 80] if case_id == "X-2D-MULTI" else [80]
    x = case_id.startswith("X-")
    summary = folder/"tree-summary.json"
    candidate = folder/"candidate.tree"
    flags = ["annotate", "--threads", "1", "--compat", "beastx" if x else "beast2",
             "--format", "native", "--hpd2d", ",".join(f"{p/100:.2f}" for p in levels)]
    if x:
        flags += ["--topology", "mcc"]
    flags += list(map(str, ["--tree-summary", summary, input_path, "-o", candidate]))
    run = subprocess.run([exe, *flags], stdin=subprocess.DEVNULL, capture_output=True,
                         env=dict(os.environ, RAYON_NUM_THREADS="1", NO_COLOR="1"),
                         timeout=45, check=False)
    doc["commands"].append({"argv": ["@sophy", *flags], "exit": run.returncode, "log": "stdout"})
    (folder/"stdout").write_bytes(run.stdout)
    (folder/"stdout.err").write_bytes(run.stderr)
    check(run.returncode == 0 and not run.stdout, "candidate annotation failed")
    chosen = json.loads(summary.read_text(encoding="utf-8"))
    check(chosen["chains"] == record["retained"], "selected posterior samples changed")
    actual, expected = canonical_pieces(candidate), canonical_pieces(original)
    check(expected.keys() == actual.keys() and expected, "different clades or contour levels")
    check({key[-1] for key, polygons in expected.items() if len(polygons) >= 2} == set(levels),
          "no multimodal contours at required levels")
    maximum, coordinates_checked, components = 0., 0, 0
    for key, polygons in expected.items():
        for a, b in zip(polygons, actual[key], strict=True):
            components += 1
            for p, q in zip(a, b, strict=True):
                for u, v in zip(p, q, strict=True):
                    coordinates_checked += 1
                    maximum = max(maximum, abs(u-v)/max(1, abs(u)))
                    check(maximum <= 1e-10, "HPD coordinate drift")
    doc["geometry"] = {"contour_sets": len(expected), "components": components,
                       "levels_percent": levels, "coordinates": coordinates_checked,
                       "max_scaled_difference": maximum}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--exe", type=Path, default=Path("target/release/sophy"))
    parser.add_argument("--out", type=Path, default=Path("reports/evidence/figures"))
    parser.add_argument("--oracles", type=Path, help="batch containing tree-ref/")
    parser.add_argument("--font", type=Path, default=CJK, help="CJK test font")
    opts = parser.parse_args()
    exe, font = opts.exe.resolve(), opts.font.resolve()
    out = Path(os.path.relpath(opts.out.resolve(), ROOT))
    oracle_root = Path(os.path.relpath(opts.oracles.resolve(), ROOT)) if opts.oracles else None
    os.chdir(ROOT)
    if not all(p.is_file() for p in (exe, font, NOTO)):
        parser.error("a built executable, bundled Noto Sans and --font with Chinese glyphs are needed")
    if out.exists() and (not out.is_dir() or any(out.iterdir())):
        parser.error("use a new or empty evidence directory")
    out.mkdir(parents=True, exist_ok=True)
    logs = generate(out)
    suite = cases(font, out)
    check({case.panel for case in suite} == set(PANELS + ["demography"]), "missing panel")
    check({case.legend for case in suite} == set(LEGENDS), "missing legend")
    summary = {"status": "FAIL", "executable_sha256": sha(exe), "cjk_sha256": sha(font),
               "noto_sha256": sha(NOTO), "script_sha256": sha(Path(__file__)),
               "inputs": {p.name: sha(p) for p in sorted(out.iterdir())}, "results": []}
    jobs = {c.key: c for c in suite}
    if oracle_root:
        jobs.update(dict.fromkeys(("X-2D", "X-2D-MULTI", "FX-2D")))
    summary["oracles"] = str(oracle_root) if oracle_root else None
    summary["software"] = {"python": sys.version.split()[0], "numpy": np.__version__,
                           "pillow": pillow_version}
    for tool in ("pdfinfo", "pdffonts", "pdftotext", "pdftoppm", "rsvg-convert"):
        binary = shutil.which(tool)
        summary["software"][tool] = sha(Path(binary)) if binary else None
    for i, (key, case) in enumerate(jobs.items(), 1):
        if sys.stderr.isatty():
            print(f"[{i}/{len(jobs)}] {key}", file=sys.stderr, flush=True)
        if case and not case.title:
            case = dataclass_replace(case, title=f"Sophy · {case.key}")
        folder = out/key
        panel = case.panel if case else "HPD2D"
        doc = {"id": key, "panel": panel, "commands": [], "status": "FAIL"}
        try:
            if case:
                run_case(case, exe, font, out, logs, doc)
            else:
                folder.mkdir()
                contours(oracle_root, key, exe, folder, doc)
            doc["status"] = "PASS"
        except Exception as error:
            detail = str(error).replace(str(ROOT), ".").replace(str(Path.home()), "~")
            doc["reason"] = f"{type(error).__name__}: {detail[:320]}"
            print(key, doc["reason"], file=sys.stderr, flush=True)
        doc["artifacts"] = {p.name: sha(p) for p in sorted(folder.iterdir())}
        save(folder/"audit.json", doc)
        summary["results"].append({"id": key, "panel": panel, "status": doc["status"],
                                   "coordinates": doc.get("geometry", {}).get("coordinates", 0),
                                   "numeric_checks": doc.get("science", {}).get("count", 0),
                                   "faults": len(doc.get("detected_faults", [])),
                                   "path": f"{key}/audit.json", "sha256": sha(folder/"audit.json")})
    summary["failed"] = [r["id"] for r in summary["results"] if r["status"] != "PASS"]
    if any(sha(out/name) != expected for name, expected in summary["inputs"].items()):
        summary["failed"].append("fixture changed during audit")
    if sha(exe) != summary["executable_sha256"]:
        summary["failed"].append("executable changed during audit")
    if not summary["failed"]:
        summary["status"] = "PASS"
    summary["cases"] = len(jobs)
    summary["negative_controls"] = sum(bool(c.error) for c in suite)
    summary["detected_faults"] = sum(r["faults"] for r in summary["results"])
    summary["coordinates"] = sum(r["coordinates"] for r in summary["results"])
    summary["numeric_checks"] = sum(r["numeric_checks"] for r in summary["results"])
    save(out/"summary.json", summary)
    print(json.dumps({k: summary[k] for k in ("status", "cases", "negative_controls", "detected_faults", "coordinates",
                                              "numeric_checks", "failed")}))
    return 0 if summary["status"] == "PASS" else 1


if __name__ == "__main__":
    sys.exit(main())
