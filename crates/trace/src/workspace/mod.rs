//! Version 1 trace snapshots. Scientific selection, diagnostics and rendering
//! all borrow the same immutable sample frame, independently of any frontend.
mod index;
mod points;

use crate::{
    Diagnostics, batch,
    data::{self, Column, Frame, Kind},
    density, diagnostics, export, panel, report, stats,
};
use anyhow::{Context as _, Result, ensure};
use points::{Axis, Plot, Segments};
use serde::Serialize;
use serde_json::{Value, json};
use sophy_model::{Action, Context, Format, Request};
use std::{collections::HashMap, io::Write};

pub(super) fn enabled(r: &Request) -> bool {
    r.flag("workspace") || r.flag("workspace-index")
}

fn width(r: &Request) -> Result<usize> {
    let n = r.opt("preview-width").unwrap_or("672").parse::<usize>()?;
    ensure!(
        (4..=2048).contains(&n),
        "workspace preview-width must be in 4..2048"
    );
    Ok(n)
}

fn plot_range(r: &Request) -> Result<Option<(i128, i128)>> {
    let Some(range) = r.opt("workspace-range") else {
        return Ok(None);
    };
    let (a, b) = range
        .split_once("..")
        .context("expected integer START..END")?;
    let (lo, hi) = (a.parse()?, b.parse()?);
    ensure!(lo <= hi, "workspace range is reversed");
    Ok(Some((lo, hi)))
}

pub(super) fn validate(r: &Request) -> Result<()> {
    ensure!(
        r.flag("workspace") || (!r.flag("workspace-columns") && r.opt("workspace-range").is_none()),
        "workspace range and columns require --workspace"
    );
    plot_range(r)?;
    if !enabled(r) {
        return Ok(());
    }
    ensure!(
        r.action == Action::Trace && r.format == Format::Json,
        "workspace requires trace JSON"
    );
    ensure!(
        r.flag("workspace") != r.flag("workspace-index"),
        "choose workspace or workspace-index"
    );
    ensure!(
        r.opt("panel").is_none_or(|panel| panel == "trace"
            || (r.flag("workspace") && r.columns.len() == 1 && panel == "density")),
        "workspace requires trace or a single-column density panel"
    );
    for key in [
        "combined",
        "independent",
        "short",
        "oneline",
        "tag",
        "marginal",
        "fields",
        "diagnostic-step",
    ] {
        ensure!(r.opt(key).is_none(), "workspace does not accept --{key}");
    }
    if r.flag("workspace") {
        if r.flag("workspace-columns") {
            ensure!(
                (1..=8).contains(&r.columns.len()),
                "choose one to eight workspace columns"
            );
            if r.columns.len() > 1 {
                for key in [
                    "svg",
                    "pdf",
                    "panel-data",
                    "raw-trace",
                    "selected-trace",
                    "rename",
                ] {
                    ensure!(
                        r.opt(key).is_none(),
                        "use the standard trace panel for multi-column --{key}"
                    );
                }
            }
        } else {
            ensure!(
                r.columns.len() == 1,
                "workspace requires exactly one --column"
            );
        }
        ensure!(
            r.opt("column-batch").is_none(),
            "column-batch is for workspace-index"
        );
        width(r)?;
        if let Some(s) = r.opt("bandwidth") {
            let h = s.parse::<f64>()?;
            ensure!(h.is_finite() && h > 0., "bandwidth must be positive");
        }
        if let Some(s) = r.opt("density-grid") {
            let n = s.parse::<usize>()?;
            ensure!(
                n.is_power_of_two() && (64..=65536).contains(&n),
                "density-grid must be a power of two in 64..65536"
            );
        }
    } else {
        for key in [
            "svg",
            "pdf",
            "panel-data",
            "raw-trace",
            "selected-trace",
            "rename",
        ] {
            ensure!(
                r.opt(key).is_none(),
                "workspace-index does not accept --{key}"
            );
        }
    }
    Ok(())
}

fn load(r: &Request, ctx: &Context, cache: Option<&crate::PreviewCache>) -> Result<Vec<Frame>> {
    let frames = match cache {
        Some(pool) => pool.load(r, ctx)?,
        None => data::load(r, ctx)?,
    };
    let required = frames
        .iter()
        .map(|f| {
            f.memory()
                .saturating_add(f.states.len() as u64)
                .saturating_add(1024u64.saturating_mul(f.columns.len() as u64))
        })
        .fold(0u64, u64::saturating_add);
    ensure!(
        required <= r.memory_limit,
        "workspace exceeds memory budget"
    );
    Ok(frames)
}

fn unit(frame: &Frame, c: &Column) -> &'static str {
    use sophy_io::delphy::{Meaning, meaning};
    if c.kind == Kind::Time {
        return "calendar year";
    }
    if !frame.delphy {
        return "";
    }
    match meaning(&c.name) {
        Meaning::CalendarYear => "calendar year",
        Meaning::RelativeYears => "years before latest tip",
        Meaning::DurationYears => "years",
        Meaning::PopulationYears => "population years",
        Meaning::LogPopulationYears => "log population years",
        Meaning::PerYear => "per year",
        Meaning::Count => "count",
        _ => "",
    }
}

fn ess_method(r: &Request, sum: bool) -> String {
    let prefix = if sum { "sum of per-chain " } else { "" };
    format!("{prefix}classic positive-sequence ESS ({})", r.compat)
}

fn unavailable(c: &Column, count: usize, retained: usize, axis: &Axis) -> Option<&'static str> {
    if c.absent() {
        Some("parameter absent from chain")
    } else if retained == 0 {
        Some("no retained draws")
    } else if count == 0 {
        Some("no finite observations")
    } else if c.categorical() {
        Some("categorical parameter")
    } else if count < 2 {
        Some("need at least two finite draws")
    } else if axis.interrupted {
        Some("retained draws span a restart, step change or filter gap")
    } else if count < retained {
        Some("missing or non-finite retained draw")
    } else {
        None
    }
}

fn undefined(values: &[f64]) -> &'static str {
    if values.iter().all(|v| *v == values[0]) {
        "constant draws"
    } else {
        "degenerate trace or non-finite autocovariance"
    }
}

/// Relabel categories by their original spelling across chains. Numeric
/// codes from two independent log decoders need not agree.
fn align(frames: &mut [Frame], budget: u64) -> Result<()> {
    let present = frames
        .iter()
        .map(|f| &f.columns[0])
        .filter(|c| !c.absent() && c.data.iter().any(|x| x.is_finite()));
    let Some(first) = present.clone().next() else {
        return Ok(());
    };
    let kind = first.kind;
    ensure!(
        present
            .clone()
            .all(|c| c.categorical() == first.categorical()),
        "incompatible types for workspace parameter {}",
        first.name
    );
    if !first.categorical() {
        for f in frames {
            let c = &mut f.columns[0];
            if c.absent() || !c.data.iter().any(|x| x.is_finite()) {
                c.kind = kind;
            }
        }
        return Ok(());
    }
    let mut codes = HashMap::new();
    let mut labels = vec![];
    let mut bytes = 0usize;
    for f in frames.iter() {
        for label in &f.columns[0].codes {
            if !codes.contains_key(label) {
                bytes += label.len() + 32;
                ensure!(
                    labels.len() < 512 && bytes <= 32768,
                    "workspace category axis exceeds 512 labels or 32 KiB"
                );
                codes.insert(label.clone(), labels.len());
                labels.push(label.clone());
            }
        }
    }
    ensure!(
        (frames.len() as u128) * (bytes + labels.len() * 1024) as u128 <= budget as u128,
        "workspace category labels exceed memory budget"
    );
    for f in frames {
        let c = &mut f.columns[0];
        let lookup: Vec<_> = c.codes.iter().map(|label| codes[label]).collect();
        for v in &mut c.data {
            if v.is_finite() {
                *v = lookup[*v as usize] as f64;
            }
        }
        c.codes = labels.clone();
        c.kind = kind;
    }
    Ok(())
}

#[derive(Serialize)]
struct Overview {
    count: usize,
    #[serde(flatten)]
    description: stats::Description,
    ess: Option<f64>,
    ess_method: String,
    ess_reason: Option<String>,
    rhat: Option<f64>,
    rhat_method: &'static str,
    rhat_reason: Option<String>,
    warnings: Vec<String>,
}

#[derive(Serialize)]
struct Workspace<'a> {
    version: u8,
    unit: &'static str,
    width: usize,
    state_min: String,
    state_max: String,
    raw_first_state: String,
    raw_last_state: String,
    first_retained_state: Option<String>,
    last_retained_state: Option<String>,
    burnin_segments: Segments,
    segments: Segments,
    density: Vec<[f64; 2]>,
    density_method: &'static str,
    density_reason: Option<String>,
    ess_method: String,
    ess_reason: Option<&'static str>,
    restarts: usize,
    gaps: usize,
    labels: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    summary: Option<&'a Overview>,
}

#[derive(Serialize)]
struct Row<'a> {
    #[serde(flatten)]
    stats: &'a Value,
    workspace: Workspace<'a>,
}

fn distribution(r: &Request, f: &Frame, budget: u64) -> Result<Vec<[f64; 2]>> {
    let c = &f.columns[0];
    ensure!(!c.absent(), "parameter absent from chain");
    ensure!(f.rows() > 0, "no retained draws");
    ensure!(!c.categorical(), "categorical parameter");
    let values = c.clean(f.start);
    ensure!(!values.is_empty(), "no finite observations");
    ensure!(values.len() >= 2, "need at least two finite draws");
    ensure!(values.iter().any(|x| *x != values[0]), "constant draws");
    let points = density::gaussian(&values, r, false, budget.min(16 << 20))?.points;
    ensure!(
        points.iter().flatten().all(|v| v.is_finite()),
        "non-finite density"
    );
    if points.len() <= 512 {
        return Ok(points);
    }
    // Preserve endpoints and extrema of the full KDE, including Tracer tails.
    let mut output = vec![];
    for section in points.chunks(points.len().div_ceil(128)) {
        let mut ids = [0, 0, 0, section.len() - 1];
        for (i, p) in section.iter().enumerate() {
            if p[1] < section[ids[1]][1] {
                ids[1] = i;
            }
            if p[1] > section[ids[2]][1] {
                ids[2] = i;
            }
        }
        ids.sort_unstable();
        for i in 0..4 {
            if i == 0 || ids[i] != ids[i - 1] {
                output.push(section[ids[i]]);
            }
        }
    }
    Ok(output)
}

fn parameter(
    r: &Request,
    ctx: &Context,
    f: &Frame,
    axis: &Axis,
) -> Result<(Value, Option<&'static str>)> {
    let c = &f.columns[0];
    let kept = &c.data[f.start..];
    let count = kept.iter().filter(|v| v.is_finite()).count();
    let mut reason = unavailable(c, count, f.rows(), axis);
    let mut row = report::parameter(r, ctx, f, c, !axis.interrupted && count == f.rows())?;
    if row["ess"].is_null() && reason.is_none() {
        reason = Some(undefined(kept));
    }
    if let Some(why) = reason {
        row["ess"] = Value::Null;
        if !c.categorical() && count > 0 && (count < f.rows() || axis.interrupted) {
            row["last_lag"] = Value::Null;
            row["mcse"] = Value::Null;
        }
        row["warnings"]
            .as_array_mut()
            .unwrap()
            .push(json!(format!("classic ESS unavailable: {why}")));
    }
    if axis.restarts > 0 {
        row["segment"] = Value::Null;
        row["warnings"].as_array_mut().unwrap().push(json!(format!(
            "{} restart boundaries in input",
            axis.restarts
        )));
    }
    if axis.gaps > 0 {
        row["warnings"]
            .as_array_mut()
            .unwrap()
            .push(json!(format!("{} interval or filter gaps", axis.gaps)));
    }
    if c.absent() {
        row["parameter_absent"] = json!(true);
    }
    for field in ["mean", "median", "sd", "mcse", "hpd95", "act", "ess"] {
        if row.get(field).is_none() {
            row[field] = Value::Null;
        }
    }
    Ok((row, reason))
}

fn describe(
    series: &[&[f64]],
    rows: &[Value],
    count: usize,
    categorical: bool,
    r: &Request,
    budget: u64,
) -> Result<stats::Description> {
    if categorical || count == 0 {
        return Ok(Default::default());
    }
    if rows.len() == 1 {
        let p = &rows[0];
        return Ok(stats::Description {
            mean: p["mean"].as_f64(),
            median: p["median"].as_f64(),
            sd: p["sd"].as_f64(),
            mcse: p["mcse"].as_f64(),
            hpd95: serde_json::from_value(p["hpd95"].clone())?,
        });
    }
    ensure!(
        count as u128 * 8 <= budget as u128,
        "insufficient memory budget for pooled HPD"
    );
    let mut pooled = Vec::with_capacity(count);
    // Independent-chain mean errors propagate using the same draw-count
    // weights as the pooled mean. A missing error never becomes zero.
    let mut mcse = Some(0_f64);
    for (values, row) in series.iter().zip(rows) {
        let start = pooled.len();
        pooled.extend(values.iter().copied().filter(|v| v.is_finite()));
        let fraction = (pooled.len() - start) as f64 / count as f64;
        mcse = mcse
            .zip(row["mcse"].as_f64())
            .map(|(sum, v)| sum.hypot(v * fraction));
    }
    Ok(stats::pooled(&mut pooled, r.compat, mcse))
}

fn overview(
    r: &Request,
    frames: &[Frame],
    axes: &[Axis],
    rows: &mut [Value],
    reasons: &[Option<&str>],
    budget: u64,
) -> Result<Overview> {
    let series: Vec<_> = frames
        .iter()
        .map(|f| &f.columns[0].data[f.start..])
        .collect();
    let count = rows
        .iter()
        .map(|row| row["count"].as_u64().unwrap() as usize)
        .sum::<usize>();
    let categorical = frames.iter().any(|f| f.columns[0].categorical());
    let description = describe(&series, rows, count, categorical, r, budget)?;
    let blocked = if frames.len() < 2 {
        Some("at least two chains required")
    } else if frames.iter().any(|f| f.columns[0].absent()) {
        Some("parameter absent from a chain")
    } else if categorical {
        Some("categorical parameter")
    } else if axes.iter().any(|axis| axis.interrupted) {
        Some("retained draws span a restart, step change or filter gap")
    } else {
        None
    };
    let d = if let Some(why) = blocked {
        Diagnostics {
            used: vec![0; frames.len()],
            discarded: series.iter().map(|s| s.len()).collect(),
            reason: Some(why.to_owned()),
            ..Diagnostics::default()
        }
    } else {
        let shortest = series.iter().map(|s| s.len()).min().unwrap();
        if r.flag("common-prefix") || series.iter().all(|s| s.len() == shortest) {
            ensure!(
                shortest as u128 * series.len() as u128 * 64 <= budget as u128,
                "insufficient memory budget for rank diagnostics"
            );
        }
        diagnostics(&series, r.flag("common-prefix"))
    };
    let mut warnings = vec![];
    for (i, row) in rows.iter().enumerate() {
        for warning in row["warnings"].as_array().unwrap() {
            warnings.push(format!(
                "chain {}: {}",
                i + 1,
                warning.as_str().unwrap_or_default()
            ));
        }
    }
    if let Some(ref why) = d.reason {
        warnings.push(why.clone());
    }
    if d.used.iter().any(|n| *n > 0) && d.discarded.iter().any(|n| *n > 0) {
        warnings
            .push("rank diagnostics use equal retained prefixes; see diagnostics.discarded".into());
    }
    if count > 0 && description.mean.is_none() && !categorical {
        warnings.push("pooled mean overflow".into());
    }
    let ess = rows
        .iter()
        .map(|row| row["ess"].as_f64())
        .sum::<Option<f64>>();
    let ess_reason = reasons
        .iter()
        .enumerate()
        .find_map(|(i, reason)| reason.map(|why| format!("chain {}: {why}", i + 1)));
    rows[0]["ess_sum"] = json!(ess);
    rows[0]["diagnostics"] = serde_json::to_value(&d)?;
    rows[0]["diagnostics"]["state_ranges"] = Value::Array(
        frames
            .iter()
            .zip(&d.used)
            .map(|(frame, &n)| {
                if n == 0 {
                    Value::Null
                } else {
                    json!([
                        frame.selected()[0].to_string(),
                        frame.selected()[n - 1].to_string()
                    ])
                }
            })
            .collect(),
    );
    Ok(Overview {
        count,
        description,
        ess,
        ess_reason,
        warnings,
        ess_method: ess_method(r, true),
        rhat: d.rhat,
        rhat_method: "rank-normalized split R-hat, maximum of rank and folded",
        rhat_reason: if d.rhat.is_some() { None } else { d.reason },
    })
}

pub(super) fn run(
    r: &Request,
    ctx: &Context,
    w: &mut dyn Write,
    cache: Option<&crate::PreviewCache>,
) -> Result<()> {
    if r.flag("workspace-index") {
        return index::run(r, ctx, w, cache);
    }
    let paths = data::paths(r)?;
    let before = batch::signature(&paths)?;
    let frames = load(r, ctx, cache)?;
    ensure!(
        data::paths(r)? == paths && batch::signature(&paths)? == before,
        "input changed during workspace read"
    );
    if let Some(elapsed) = r.opt("runtime-seconds") {
        ensure!(
            elapsed.split(',').count() == frames.len(),
            "one elapsed time per chain required"
        );
    }
    ctx.mark("input_parsed");
    w.write_all(b"[")?;
    if r.columns.len() == 1 {
        write_column(r, ctx, w, frames)?;
    } else {
        // Decode once, project one column at a time for aligned categorical
        // labels, diagnostics, KDE and spike-preserving state buckets.
        let mut one = r.clone();
        one.memory_limit = one
            .memory_limit
            .checked_sub(frames.iter().map(Frame::memory).sum::<u64>())
            .context("workspace columns exceed memory budget")?;
        for (i, name) in r.columns.iter().enumerate() {
            ctx.check()?;
            if i > 0 {
                w.write_all(b",")?
            }
            one.columns = vec![name.clone()];
            let slice = frames
                .iter()
                .map(|f| crate::cache::project(f, &[i], true))
                .collect();
            write_column(&one, ctx, w, slice)?;
        }
    }
    w.write_all(b"]\n")?;
    Ok(())
}

fn write_column(
    r: &Request,
    ctx: &Context,
    w: &mut dyn Write,
    mut frames: Vec<Frame>,
) -> Result<()> {
    let width = width(r)?;
    let axes: Vec<_> = frames
        .iter_mut()
        .map(|f| Axis::prepare(f, r.thin, ctx))
        .collect::<Result<_>>()?;
    let lo = axes.iter().map(|a| a.lo).min().unwrap();
    let hi = axes.iter().map(|a| a.hi).max().unwrap();
    let stored = |frames: &[Frame]| frames.iter().map(Frame::memory).sum::<u64>();
    let available = r.memory_limit.saturating_sub(stored(&frames));
    align(&mut frames, available)?;
    let mut remaining = r.memory_limit.saturating_sub(stored(&frames));
    let units: Vec<_> = frames.iter().map(|f| unit(f, &f.columns[0])).collect();
    let mut rows = vec![];
    let mut reasons = vec![];
    for (f, axis) in frames.iter().zip(&axes) {
        ctx.check()?;
        let c = &f.columns[0];
        let levels = if c.categorical() {
            c.codes.len()
        } else if c.kind == Kind::Integer {
            f.rows().min(256)
        } else {
            0
        };
        let table = 16384 + (levels * 1024) as u64;
        remaining = remaining
            .checked_sub(table)
            .context("workspace parameter tables exceed memory budget")?;
        ensure!(
            f.rows() as u128 * 16 <= remaining as u128,
            "insufficient memory budget for exact sort"
        );
        let (row, reason) = parameter(r, ctx, f, axis)?;
        rows.push(row);
        reasons.push(reason);
        if !r.flag("quiet") {
            ctx.update(
                "parameter summaries",
                f.chain as u64,
                Some(frames.len() as u64),
            )?;
        }
    }
    let summary = overview(r, &frames, &axes, &mut rows, &reasons, remaining)?;
    ctx.mark("statistics_ready");
    report::relabel(r, &mut frames, &mut rows)?;
    if ctx.vector.is_some()
        || ["svg", "pdf", "panel-data"]
            .iter()
            .any(|key| r.opt(key).is_some())
    {
        let mut request = r.clone();
        request
            .options
            .entry("panel".into())
            .or_insert_with(|| "trace".into());
        panel::run(&request, ctx, &frames, &mut rows)?;
    }
    ctx.check()?;
    export::traces(r, ctx, &frames)?;
    let page = (r.memory_limit / 16).clamp(128 << 10, 1 << 20);
    let (left, right) = plot_range(r)?.unwrap_or((lo, hi));
    for (i, f) in frames.iter().enumerate() {
        ctx.check()?;
        let points = f.states.len().min(width * 8);
        let scratch = width as u64 * 128 + points as u64 * 192 + page;
        let budget = remaining
            .checked_sub(scratch)
            .context("insufficient memory budget for workspace points")?;
        let plot = Plot::select(f, left, right, width, ctx)?;
        let (density, density_reason) =
            match distribution(r, f, budget.saturating_sub(f.rows() as u64 * 16)) {
                Ok(points) => (points, None),
                Err(e) => (vec![], Some(e.to_string())),
            };
        let workspace = Workspace {
            version: 1,
            width,
            unit: units[i],
            state_min: lo.to_string(),
            state_max: hi.to_string(),
            raw_first_state: f.raw_first.to_string(),
            raw_last_state: f.raw_last.to_string(),
            first_retained_state: f.selected().first().map(ToString::to_string),
            last_retained_state: f.selected().last().map(ToString::to_string),
            burnin_segments: plot.burnin,
            segments: plot.retained,
            density,
            density_reason,
            density_method: if r.flag("relative") {
                "Gaussian KDE (peak normalized)"
            } else {
                "Gaussian KDE"
            },
            ess_method: ess_method(r, false),
            ess_reason: reasons[i],
            restarts: axes[i].restarts,
            gaps: axes[i].gaps + plot.missing_runs,
            labels: &f.columns[0].codes,
            summary: (i == 0).then_some(&summary),
        };
        let bytes = serde_json::to_vec(&Row {
            stats: &rows[i],
            workspace,
        })?;
        ensure!(
            bytes.len() as u64 + 2 <= page,
            "workspace row exceeds structured page budget; reduce --preview-width"
        );
        if i > 0 {
            w.write_all(b",")?;
        }
        w.write_all(&bytes)?;
    }
    Ok(())
}
