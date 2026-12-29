//! Construct numerical graph data without doing any rendering.
use super::{Bounds, Column, Context, Data, Datum, Frame, Layer, Request, Value};
use crate::{
    data::Kind,
    density,
    stats::{hpd, quantile, stable_mean},
};
use anyhow::{Context as _, Result, bail, ensure};
use sophy_model::Compat;
use std::collections::{BTreeMap, BTreeSet};

fn discrete(c: &Column) -> bool {
    c.categorical() || c.kind == Kind::Integer
}
fn bounds(values: &[f64], profile: Compat, interval: bool) -> Bounds {
    let mut v = values.to_vec();
    v.sort_unstable_by(f64::total_cmp);
    let mean = if profile == Compat::Sophy {
        stable_mean(values)
    } else {
        values.iter().sum::<f64>() / v.len() as f64
    };
    let q = |p| quantile(&v, p, profile);
    let (min, max) = (v[0], v[v.len() - 1]);
    let median = q(0.5);
    if profile == Compat::Sophy && !interval {
        let (low, high) = (q(0.25), q(0.75));
        let gap = 1.5 * (high - low);
        let min = v[v.partition_point(|&x| x < low - gap)];
        let max = v[v.partition_point(|&x| x <= high + gap) - 1];
        Bounds {
            min,
            low,
            mean,
            median,
            high,
            max,
        }
    } else {
        let [low, high] = if profile == Compat::Tracer && min == max {
            [0., 0.]
        } else {
            hpd(&v, 0.95, profile)
        };
        Bounds {
            min,
            low,
            mean,
            median,
            high,
            max,
        }
    }
}

/// The default estimates view needs no second sort, so exact column
/// projections can build the same panel after releasing each raw column.
fn estimate<'a>(
    profile: Compat,
    chain: usize,
    name: &str,
    row: &Value,
    ordinal: usize,
) -> Result<Layer<'a>> {
    let get = |k: &str| {
        row[k]
            .as_f64()
            .with_context(|| format!("non-finite estimate {k} for {name}"))
    };
    let b = Bounds {
        min: get("min")?,
        low: row["hpd95"][0]
            .as_f64()
            .context("missing lower HPD endpoint")?,
        mean: get("mean")?,
        median: get("median")?,
        high: row["hpd95"][1]
            .as_f64()
            .context("missing upper HPD endpoint")?,
        max: get("max")?,
    };
    let total = row["count"].as_u64().unwrap_or_default() as usize;
    let mut d = Datum::point(
        ordinal as f64,
        if profile == Compat::Tracer {
            b.mean
        } else {
            b.median
        },
    );
    d.count = Some(total);
    let mut layer = Layer::new(chain, name, "interval", vec![d]);
    layer.bounds = Some(b);
    layer.total = total;
    Ok(layer)
}

fn distribution<'a>(
    r: &Request,
    chain: usize,
    name: &str,
    method: &str,
    values: &[f64],
    ordinal: usize,
    budget: u64,
) -> Result<Layer<'a>> {
    let storage = (values.len() as u64).saturating_mul(16);
    ensure!(
        storage <= budget,
        "distribution workspace exceeds memory limit"
    );
    ensure!(!values.is_empty(), "distribution has no observations");
    let b = bounds(values, r.compat, matches!(method, "interval" | "violin"));
    let mut layer = if matches!(method, "box" | "interval") {
        let mut d = Datum::point(
            ordinal as f64,
            if r.compat == Compat::Tracer {
                b.mean
            } else {
                b.median
            },
        );
        d.count = Some(values.len());
        Layer::new(
            chain,
            name,
            if method == "box" { "box" } else { "interval" },
            vec![d],
        )
    } else {
        let method = if b.min == b.max && r.opt("bandwidth").is_none() {
            "histogram"
        } else {
            method
        };
        let (kind, curve) = match method {
            "histogram" | "frequency" => (
                "histogram",
                density::histogram(
                    values,
                    r,
                    if method == "frequency" { 50 } else { 100 },
                    budget,
                )?,
            ),
            "kde" | "density" => ("kde", density::gaussian(values, r, false, budget)?),
            "violin" => ("violin", density::gaussian(values, r, true, budget)?),
            _ => bail!("invalid distribution style {method}"),
        };
        let mut points = Vec::with_capacity(curve.points.len());
        for (i, [x, y]) in curve.points.into_iter().enumerate() {
            let count = curve.counts.get(i).copied();
            points.push(Datum {
                x,
                y,
                count,
                probability: count.map(|n| n as f64 / values.len() as f64),
                ..Datum::default()
            });
        }
        let mut layer = Layer::new(chain, name, kind, points);
        layer.width = Some(curve.width);
        layer.bandwidth = curve.bandwidth;
        layer.relative = curve.relative;
        layer
    };
    layer.bounds = Some(b);
    layer.total = values.len();
    Ok(layer)
}
fn categorical<'a>(chain: usize, name: &str, v: &Value) -> Result<Layer<'a>> {
    let frequencies = v["frequencies"]
        .as_array()
        .context("bar plot requires discrete values")?;
    let mut labels = vec![];
    let mut points = vec![];
    for (i, row) in frequencies.iter().enumerate() {
        labels.push(row["label"].as_str().unwrap_or_default().to_owned());
        let y = row["probability"].as_f64().unwrap_or_default();
        points.push(Datum {
            x: i as f64,
            y,
            probability: Some(y),
            count: row["frequency"].as_u64().map(|n| n as usize),
            ..Datum::default()
        });
    }
    let mut l = Layer::new(chain, name, "bar", points);
    l.x_labels = labels;
    l.total = v["count"].as_u64().unwrap_or(0) as usize;
    Ok(l)
}

fn matrix<'a>(f: &'a Frame, ctx: &Context, limit: u64) -> Result<Layer<'a>> {
    let n = f.columns.len();
    ensure!(
        n >= 2 && f.columns.iter().all(|c| !c.categorical()),
        "correlation matrix requires at least two numeric columns"
    );
    ensure!(
        (n as u128).pow(2) * size_of::<Datum>() as u128 <= limit as u128,
        "correlation matrix exceeds memory limit"
    );
    let mut data = vec![Datum::default(); n * n];
    for (i, x) in f.columns.iter().enumerate() {
        ctx.check()?;
        for (j, y) in f.columns[..=i].iter().enumerate() {
            // Online pairwise-complete Pearson correlation, preserving row identity.
            let (mut a, mut b, mut xx, mut xy, mut yy) = (0., 0., 0., 0., 0.);
            let mut count = 0usize;
            for (&u, &v) in x.data[f.start..].iter().zip(&y.data[f.start..]) {
                if !u.is_finite() || !v.is_finite() {
                    continue;
                }
                count += 1;
                let (dx, dy) = (u - a, v - b);
                a += dx / count as f64;
                b += dy / count as f64;
                xx += dx * (u - a);
                xy += dx * (v - b);
                yy += dy * (v - b);
            }
            let value = xy / xx.sqrt() / yy.sqrt();
            let weight = value.is_finite().then_some(value.clamp(-1., 1.));
            for (row, col) in [(i, j), (j, i)] {
                data[row * n + col] = Datum {
                    x: col as f64,
                    y: row as f64,
                    weight,
                    count: Some(count),
                    ..Datum::default()
                };
            }
        }
    }
    let mut l = Layer::new(f.chain, "correlation", "correlation", data);
    l.source = Some(f);
    l.x_labels = f.columns.iter().map(|c| c.name.clone()).collect();
    l.y_labels = l.x_labels.clone();
    Ok(l)
}
fn bubble<'a>(f: &'a Frame, x: &Column, y: &Column, limit: u64) -> Result<Layer<'a>> {
    ensure!(
        discrete(x) && discrete(y),
        "bubble needs two discrete parameters"
    );
    let levels = |c: &Column| {
        c.data[f.start..]
            .iter()
            .filter(|v| v.is_finite())
            .map(|&x| x as i64)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>()
    };
    let a = levels(x);
    let b = levels(y);
    let cells = (a.len() as u128) * (b.len() as u128);
    ensure!(
        cells > 0 && cells * (size_of::<Datum>() + 8) as u128 <= limit as u128,
        "empty or oversized contingency table"
    );
    let mut table = vec![0; cells as usize];
    let mut row = vec![0; a.len()];
    let mut col = vec![0; b.len()];
    let mut total = 0;
    for (u, v) in x.data[f.start..].iter().zip(&y.data[f.start..]) {
        if u.is_finite() && v.is_finite() {
            let i = a.binary_search(&(*u as i64)).unwrap();
            let j = b.binary_search(&(*v as i64)).unwrap();
            table[i * b.len() + j] += 1;
            row[i] += 1;
            col[j] += 1;
            total += 1;
        }
    }
    ensure!(total > 0, "no jointly observed rows");
    let mut points = vec![];
    for (i, &r) in row.iter().enumerate() {
        for (j, &c) in col.iter().enumerate() {
            let count = table[i * b.len() + j];
            let p = count as f64 / total as f64;
            points.push(Datum {
                x: i as f64,
                y: j as f64,
                count: Some(count),
                probability: Some(p),
                weight: Some(p),
                marginal_x: Some(r),
                marginal_y: Some(c),
                ..Datum::default()
            });
        }
    }
    let mut l = Layer::new(
        f.chain,
        &format!("{} × {}", x.name, y.name),
        "bubble",
        points,
    );
    l.x_labels = a.iter().map(|&key| x.label(key as f64)).collect();
    l.y_labels = b.iter().map(|&key| y.label(key as f64)).collect();
    l.total = total;
    Ok(l)
}

fn joint<'a>(
    r: &Request,
    ctx: &Context,
    f: &'a Frame,
    panel: &str,
    layers: &mut Vec<Layer<'a>>,
    limit: u64,
) -> Result<()> {
    if panel == "correlation" || (panel == "joint" && f.columns.len() > 2) {
        layers.push(matrix(f, ctx, limit)?);
        return Ok(());
    }
    let [x, y] = f.columns.as_slice() else {
        bail!("select exactly two columns for {panel}")
    };
    let style = if panel == "joint" {
        match (discrete(x), discrete(y)) {
            (false, false) => "scatter",
            (true, true) => "bubble",
            _ => "group",
        }
    } else {
        panel
    };
    match style {
        "bubble" => layers.push(bubble(f, x, y, limit)?),
        "group" => {
            let (c, v) = if discrete(x) { (x, y) } else { (y, x) };
            ensure!(
                discrete(c) && !v.categorical(),
                "group needs a discrete and a numeric column"
            );
            let mut groups = BTreeMap::new();
            for (&level, &value) in c.data[f.start..].iter().zip(&v.data[f.start..]) {
                if level.is_finite() && value.is_finite() {
                    groups
                        .entry(level as i64)
                        .or_insert_with(Vec::new)
                        .push(value);
                }
            }
            let mut remaining = limit
                .checked_sub(
                    (f.rows() as u64).saturating_mul(16)
                        + (groups.len() as u64).saturating_mul(128),
                )
                .context("grouped samples exceed memory limit")?;
            let mut charged = layers.len();
            for (key, values) in groups {
                ctx.check()?;
                let label = c.label(key as f64);
                let mut layer = distribution(
                    r,
                    f.chain,
                    &v.name,
                    r.opt("group-style").unwrap_or("box"),
                    &values,
                    layers.len(),
                    remaining,
                )?;
                layer.label = format!("{} · {} | {} = {}", f.chain, v.name, c.name, label);
                layer.group = Some(label);
                layers.push(layer);
                charge(layers, &mut charged, &mut remaining)?;
            }
        }
        "scatter" => {
            ensure!(
                !x.categorical() && !y.categorical(),
                "scatter requires numeric columns"
            );
            let mut l = Layer::new(
                f.chain,
                &format!("{} × {}", x.name, y.name),
                "scatter",
                vec![],
            );
            l.data = Data::Paired { f, x, y };
            l.total = l.data.iter().count();
            ensure!(l.total > 0, "no jointly observed rows");
            layers.push(l);
        }
        _ => bail!("unknown joint chart"),
    }
    Ok(())
}

fn series<'a>(r: &Request, c: &Column, v: &Value) -> Result<Vec<Layer<'a>>> {
    let points = v["diagnostic_series"]
        .as_array()
        .context("diagnostics panel requires --diagnostic-step STATES")?;
    let metric = r.opt("metric").unwrap_or("rhat");
    let mut output = vec![];
    let count = if metric == "ess" {
        points[0]["ess"]
            .as_array()
            .context("missing ESS data")?
            .len()
    } else {
        1
    };
    for i in 0..count {
        let mut data = vec![];
        for p in points {
            let state = p["state"]
                .as_str()
                .map_or_else(|| p["state"].to_string(), str::to_owned)
                .parse::<i128>()?;
            let y = if metric == "ess" {
                &p["ess"][i]
            } else {
                &p["diagnostics"][metric]
            };
            data.push(Datum {
                x: state as f64,
                y: y.as_f64().unwrap_or(f64::NAN),
                state: Some(state),
                ..Datum::default()
            });
        }
        output.push(Layer::new(
            if metric == "ess" { i + 1 } else { 0 },
            &format!("{} {metric}", c.name),
            "diagnostics",
            data,
        ));
    }
    Ok(output)
}

pub(super) fn layers<'a>(
    r: &Request,
    ctx: &Context,
    frames: &'a [Frame],
    rows: &[Value],
) -> Result<Vec<Layer<'a>>> {
    let panel = r.opt("panel").unwrap_or("estimates");
    let mut layers = vec![];
    let mut index = 0;
    let origin = frames
        .iter()
        .filter_map(|f| f.states.first().copied())
        .min()
        .filter(|s| s.unsigned_abs() > 9_007_199_254_740_991)
        .unwrap_or(0);
    let mut remaining = r
        .memory_limit
        .saturating_sub(frames.iter().map(Frame::memory).sum::<u64>())
        .saturating_sub(crate::report::output_bytes(rows));
    let mut charged = 0;
    let multi = rows.len() > 1;
    for f in frames {
        ctx.check()?;
        if matches!(
            panel,
            "joint" | "bubble" | "scatter" | "group" | "correlation"
        ) {
            joint(r, ctx, f, panel, &mut layers, remaining)?;
        } else {
            for c in &f.columns {
                let v = &rows[index];
                index += 1;
                if v["count"] == 0 && panel != "trace" {
                    continue;
                }
                match panel {
                    "trace" => {
                        let mut layer = Layer::new(f.chain, &c.name, "trace", vec![]);
                        layer.data = Data::Trace { f, c, origin };
                        layer.total = f.rows();
                        layer.y_labels = c.codes.clone();
                        layers.push(layer);
                    }
                    "diagnostics" => {
                        if f.chain == 1 && !c.categorical() {
                            layers.extend(series(r, c, v)?);
                        }
                    }
                    "acf" => {
                        let values = v["acf"].as_array().context("acf needs numeric values")?;
                        let mut points = Vec::with_capacity(values.len());
                        for p in values {
                            points.push(Datum {
                                x: p["lag"].as_f64().unwrap(),
                                y: p["correlation"].as_f64().unwrap_or(f64::NAN),
                                count: p["pairs"].as_u64().map(|x| x as usize),
                                ..Datum::default()
                            });
                        }
                        let mut l = Layer::new(f.chain, &c.name, "acf", points);
                        l.cutoff = v["cutoff"].as_u64().map(|x| x as usize);
                        layers.push(l)
                    }
                    "bar" => layers.push(categorical(f.chain, &c.name, v)?),
                    "density" | "estimates" if discrete(c) => {
                        layers.push(categorical(f.chain, &c.name, v)?)
                    }
                    _ => {
                        ensure!(!c.categorical(), "{panel} requires a numeric parameter");
                        let style = if panel == "estimates" {
                            if multi {
                                r.opt("group-style").unwrap_or("interval")
                            } else {
                                "frequency"
                            }
                        } else {
                            panel
                        };
                        let mut layer = if style == "interval" {
                            estimate(r.compat, f.chain, &c.name, v, layers.len())?
                        } else {
                            let values = c.clean(f.start);
                            distribution(
                                r,
                                f.chain,
                                &c.name,
                                style,
                                &values,
                                layers.len(),
                                remaining,
                            )?
                        };
                        if c.kind == Kind::Time {
                            layer.unit = "decimal year".into();
                        }
                        layers.push(layer);
                    }
                }
                charge(&layers, &mut charged, &mut remaining)?;
                if !r.flag("quiet") {
                    ctx.update("plot layers", index as u64, None)?;
                }
            }
        }
        charge(&layers, &mut charged, &mut remaining)?;
    }
    if r.flag("combined")
        && matches!(
            panel,
            "density" | "kde" | "estimates" | "interval" | "histogram" | "box" | "violin"
        )
    {
        for (i, c) in frames[0].columns.iter().enumerate() {
            let v = &rows[index + i];
            let mut l = if c.categorical()
                || (matches!(panel, "estimates" | "density") && v["frequencies"].is_array())
            {
                categorical(0, &c.name, v)?
            } else if matches!(panel, "estimates" | "interval") {
                estimate(r.compat, 0, &c.name, v, layers.len())?
            } else {
                let values: Vec<f64> = frames
                    .iter()
                    .flat_map(|f| f.columns[i].data[f.start..].iter().copied())
                    .filter(|x| x.is_finite())
                    .collect();
                distribution(r, 0, &c.name, panel, &values, layers.len(), remaining)?
            };
            l.label = format!("Combined · {}", c.name);
            layers.push(l);
            charge(&layers, &mut charged, &mut remaining)?;
        }
    }
    charge(&layers, &mut charged, &mut remaining)?;
    if !r.flag("quiet") {
        ctx.update(
            "plot layers",
            layers.len() as u64,
            Some(layers.len() as u64),
        )?;
    }
    Ok(layers)
}
fn charge(layers: &[Layer<'_>], charged: &mut usize, remaining: &mut u64) -> Result<()> {
    for layer in &layers[*charged..] {
        if let Data::Owned(v) = &layer.data {
            *remaining = remaining
                .checked_sub((v.capacity() * size_of::<Datum>()) as u64)
                .context("panel data exceeds memory budget")?;
        }
    }
    *charged = layers.len();
    Ok(())
}
