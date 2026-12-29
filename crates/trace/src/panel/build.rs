//! Construct numerical graph data without doing any rendering.
use super::{Bounds, Column, Context, Data, Datum, Frame, Layer, Request, Series, Value};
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

fn matrix<'a>(
    sources: &[Series<'a>],
    ctx: &Context,
    limit: u64,
    tracer: bool,
) -> Result<Layer<'a>> {
    let n = sources.len();
    ensure!(
        n >= 2 && sources.iter().all(|v| !v.c.categorical()),
        "correlation matrix requires at least two numeric columns"
    );
    ensure!(
        (n as u128).pow(2) * size_of::<Datum>() as u128 <= limit as u128,
        "correlation matrix exceeds memory limit"
    );
    let mut data = vec![Datum::default(); n * n];
    for (i, x) in sources.iter().enumerate() {
        ctx.check()?;
        for (j, y) in sources[..=i].iter().enumerate() {
            let (mut a, mut b, mut xx, mut xy, mut yy) = (0., 0., 0., 0., 0.);
            let mut count = 0usize;
            for (_, _, u, v) in x.pairs(*y) {
                count += 1;
                if count.is_multiple_of(8192) {
                    ctx.check()?;
                }
                if tracer {
                    a += u;
                    b += v;
                } else {
                    // Pairwise-complete Pearson correlation, preserving sample order.
                    let (dx, dy) = (u - a, v - b);
                    a += dx / count as f64;
                    b += dy / count as f64;
                    xx += dx * (u - a);
                    xy += dx * (v - b);
                    yy += dy * (v - b);
                }
            }
            let value = if tracer {
                // Tracer 1.7.2 divides the covariance by n, but both marginal
                // standard deviations by n-1. Even a diagonal is (n-1)/n.
                let n = count as f64;
                a /= n;
                b /= n;
                for (i, _, u, v) in x.pairs(*y) {
                    if i.is_multiple_of(8192) {
                        ctx.check()?;
                    }
                    xx += (u - a) * (u - a);
                    xy += (u - a) * (v - b);
                    yy += (v - b) * (v - b);
                }
                (xy / n) / ((xx / (n - 1.)).sqrt() * (yy / (n - 1.)).sqrt())
            } else {
                xy / xx.sqrt() / yy.sqrt()
            };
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
    let first = sources[0].f.chain;
    let across = sources.iter().any(|v| v.f.chain != first);
    let mut l = Layer::new(
        if across { 0 } else { first },
        "correlation",
        "correlation",
        data,
    );
    if across {
        l.label = "Between-chain correlation".into();
    }
    if tracer {
        l.unit = "Tracer scaled correlation".into();
    }
    l.source = sources.to_vec();
    l.x_labels = sources.iter().map(|v| v.label(across)).collect();
    l.y_labels = l.x_labels.clone();
    Ok(l)
}
fn bubble<'a>(x: Series<'a>, y: Series<'a>, limit: u64) -> Result<Layer<'a>> {
    ensure!(
        discrete(x.c) && discrete(y.c),
        "bubble needs two discrete parameters"
    );
    let mut xs = BTreeSet::new();
    let mut ys = BTreeSet::new();
    for (_, _, u, v) in x.pairs(y) {
        xs.insert(u as i64);
        ys.insert(v as i64);
    }
    let a = xs.into_iter().collect::<Vec<_>>();
    let b = ys.into_iter().collect::<Vec<_>>();
    let cells = (a.len() as u128) * (b.len() as u128);
    ensure!(
        cells > 0 && cells * (size_of::<Datum>() + 8) as u128 <= limit as u128,
        "empty or oversized contingency table"
    );
    let mut table = vec![0; cells as usize];
    let mut row = vec![0; a.len()];
    let mut col = vec![0; b.len()];
    let mut total = 0;
    for (_, _, u, v) in x.pairs(y) {
        let i = a.binary_search(&(u as i64)).unwrap();
        let j = b.binary_search(&(v as i64)).unwrap();
        table[i * b.len() + j] += 1;
        row[i] += 1;
        col[j] += 1;
        total += 1;
    }
    ensure!(total > 0, "no jointly observed states");
    let mut points = Vec::with_capacity(cells as usize);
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
    let across = x.f.chain != y.f.chain;
    let mut l = Layer::new(
        x.f.chain,
        &format!("{} × {}", x.label(across), y.label(across)),
        "bubble",
        points,
    );
    if across {
        l.label = l.parameter.clone();
    }
    l.source = vec![x, y];
    l.x_labels = a.iter().map(|&key| x.c.label(key as f64)).collect();
    l.y_labels = b.iter().map(|&key| y.c.label(key as f64)).collect();
    l.total = total;
    Ok(l)
}

fn joint<'a>(
    r: &Request,
    ctx: &Context,
    sources: &[Series<'a>],
    panel: &str,
    layers: &mut Vec<Layer<'a>>,
    limit: u64,
) -> Result<()> {
    if panel == "correlation" || (panel == "joint" && sources.len() > 2) {
        layers.push(matrix(sources, ctx, limit, r.compat == Compat::Tracer)?);
        return Ok(());
    }
    let &[x, y] = sources else {
        bail!("select two columns or one column from two chains for {panel}")
    };
    let across = x.f.chain != y.f.chain;
    let style = if panel == "joint" {
        match (discrete(x.c), discrete(y.c)) {
            (false, false) => "scatter",
            (true, true) => "bubble",
            _ => "group",
        }
    } else {
        panel
    };
    match style {
        "bubble" => layers.push(bubble(x, y, limit)?),
        "group" => {
            let (c, v) = if discrete(x.c) { (x, y) } else { (y, x) };
            ensure!(
                discrete(c.c) && !v.c.categorical(),
                "group needs a discrete and a numeric column"
            );
            let mut groups = BTreeMap::new();
            let mut remaining = limit;
            for (_, _, level, value) in c.pairs(v) {
                let g = groups.entry(level as i64).or_insert_with(Vec::new);
                remaining = remaining
                    .checked_sub(if g.is_empty() { 144 } else { 16 })
                    .context("grouped samples exceed memory limit")?;
                g.push(value);
            }
            let mut charged = layers.len();
            for (key, values) in groups {
                ctx.check()?;
                let label = c.c.label(key as f64);
                let mut layer = distribution(
                    r,
                    v.f.chain,
                    &v.c.name,
                    r.opt("group-style").unwrap_or("box"),
                    &values,
                    layers.len(),
                    remaining,
                )?;
                layer.label = format!("{} | {} = {}", v.label(true), c.label(across), label);
                layer.group = Some(label);
                layer.source = vec![c, v];
                layers.push(layer);
                charge(layers, &mut charged, &mut remaining)?;
            }
        }
        "scatter" => {
            ensure!(
                !x.c.categorical() && !y.c.categorical(),
                "scatter requires numeric columns"
            );
            let mut l = Layer::new(
                x.f.chain,
                &format!("{} × {}", x.label(across), y.label(across)),
                "scatter",
                vec![],
            );
            if across {
                l.label = l.parameter.clone();
            }
            let count = x.pairs(y).count();
            ensure!(count > 0, "no jointly observed states");
            l.data = Data::Paired { x, y, count };
            l.total = count;
            l.source = vec![x, y];
            if (r.compat == Compat::Tracer || r.flag("sample-only"))
                && !r.flag("full-points")
                && !discrete(x.c)
                && !discrete(y.c)
            {
                let requested = x.ess.zip(y.ess).map_or(20, |(u, v)| u.min(v) as usize);
                l.preview_count = Some(requested.clamp(20, 500).min(count));
            }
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
    let is_joint = matches!(
        panel,
        "joint" | "bubble" | "scatter" | "group" | "correlation"
    );
    let sources = if is_joint {
        frames
            .iter()
            .flat_map(|f| f.columns.iter().map(move |c| (f, c)))
            .zip(rows)
            .map(|((f, c), row)| Series {
                f,
                c,
                ess: row["ess"].as_f64(),
            })
            .collect::<Vec<_>>()
    } else {
        vec![]
    };
    let across = is_joint
        && !r.flag("independent")
        && frames.len() > 1
        && (matches!(panel, "joint" | "correlation") || sources.len() == 2);
    for f in frames {
        ctx.check()?;
        if r.flag("pool-marginals") {
            // The per-chain statistics are already complete. Build only the
            // pooled KDE, histogram or interval shown in this view. Normal
            // --combined still renders all chain layers plus the pooled one.
            index += f.columns.len();
            continue;
        }
        if is_joint {
            if across {
                joint(r, ctx, &sources, panel, &mut layers, remaining)?;
                break;
            }
            let end = index + f.columns.len();
            joint(r, ctx, &sources[index..end], panel, &mut layers, remaining)?;
            index = end;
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
                        let skip = if r.flag("workspace") && r.flag("hide-burnin") {
                            f.start
                        } else {
                            0
                        };
                        layer.data = Data::Trace { f, c, origin, skip };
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
                    "density" | "estimates"
                        if discrete(c)
                            && !(panel == "density"
                                && c.kind == Kind::Integer
                                && r.flag("numeric-kde")) =>
                    {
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
    if (r.flag("combined") || r.flag("pool-marginals"))
        && matches!(
            panel,
            "density" | "kde" | "estimates" | "interval" | "histogram" | "box" | "violin"
        )
    {
        for (i, c) in frames[0].columns.iter().enumerate() {
            let v = &rows[index + i];
            let mut l = if c.categorical()
                || ((panel == "estimates" || (panel == "density" && !r.flag("numeric-kde")))
                    && v["frequencies"].is_array())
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
    // Keep statistical chain numbers input-relative. A plotted legend must
    // still identify the file the user selected, including a lone later chain.
    let slots = super::render::slots(r)?;
    if !slots.is_empty() || r.flag("workspace") {
        for layer in &mut layers {
            if layer.chain > 0 && layer.label == format!("{} · {}", layer.chain, layer.parameter) {
                let slot = slots.get(layer.chain - 1).copied().unwrap_or(layer.chain);
                layer.label = format!("Chain {slot} · {}", layer.parameter);
            }
        }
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
