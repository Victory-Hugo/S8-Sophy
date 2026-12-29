//! Statistics tables, discrete summaries and between-chain diagnostics.
use crate::{
    data::{Column, Frame, Kind},
    diagnostics,
    stats::{analyze, marginal},
};
use anyhow::{Context as _, Result, ensure};
use rayon::prelude::*;
use serde_json::{Value, json};
use sophy_model::{Compat, Context, Request};
use std::collections::BTreeMap;

pub(crate) fn integer(x: i128) -> Value {
    if let Ok(i) = i64::try_from(x) {
        i.into()
    } else if let Ok(u) = u64::try_from(x) {
        u.into()
    } else {
        x.to_string().into()
    }
}

fn frequencies(c: &Column, data: &[f64]) -> Result<Value> {
    let mut counts = BTreeMap::new();
    for &v in data {
        *counts.entry(v as i64).or_insert(0usize) += 1
    }
    let mut ranked: Vec<_> = counts.iter().map(|(&code, &count)| (code, count)).collect();
    ranked.sort_by_key(|&(_, n)| std::cmp::Reverse(n));
    let mut cumulative = 0usize;
    let mut credible = vec![];
    let mut excluded = vec![];
    for &(code, count) in &ranked {
        let label = c.label(code as f64);
        if (cumulative as u128) * 100 < (data.len() as u128) * 95 {
            credible.push(label);
        } else {
            excluded.push(label);
        }
        cumulative += count;
    }
    let (mode, n) = *ranked.first().context("empty category set")?;
    let frequencies:Vec<_>=counts.iter().map(|(&code,&frequency)|{
    json!({"label":c.label(code as f64),"frequency":frequency,"probability":frequency as f64/data.len() as f64})
 }).collect();
    Ok(
        json!({"unique":counts.len(),"mode":c.label(mode as f64),"mode_frequency":n,"mode_probability":n as f64/data.len() as f64,"credible95":credible,"complement95":excluded,"frequencies":frequencies}),
    )
}

fn extend(dst: &mut Value, extra: Value) {
    if let Value::Object(src) = extra {
        dst.as_object_mut().expect("summary object").extend(src)
    }
}

/// Rename only after all joins, semantic lookups and conditionals by input
/// name. Apply swaps simultaneously and leave raw field indices untouched.
pub(crate) fn relabel(r: &Request, frames: &mut [Frame], rows: &mut [Value]) -> Result<()> {
    let Some(raw) = r.opt("rename") else {
        return Ok(());
    };
    let mut changes = BTreeMap::new();
    for item in raw.split(',') {
        let (name, label) = item
            .split_once('=')
            .context("expected NAME=LABEL in rename")?;
        ensure!(
            !label.trim().is_empty()
                && !label.chars().any(char::is_control)
                && !["chain", "index", "state", "sample"]
                    .iter()
                    .any(|s| label.trim().eq_ignore_ascii_case(s)),
            "invalid or reserved parameter label"
        );
        ensure!(
            changes.insert(name, label).is_none(),
            "duplicate parameter in rename: {name}"
        );
        ensure!(
            frames
                .iter()
                .any(|f| f.columns.iter().any(|c| c.name == name)),
            "rename requires selected column {name}"
        );
    }
    for frame in frames {
        let mut seen = std::collections::HashSet::new();
        for column in &mut frame.columns {
            if let Some(label) = changes.get(column.name.as_str()) {
                column.name = (*label).into();
            }
            ensure!(
                seen.insert(column.name.as_str()),
                "duplicate output parameter {}",
                column.name
            );
        }
    }
    for row in rows {
        if let Some(&label) = row["column"].as_str().and_then(|n| changes.get(n)) {
            row["source_column"] = row["column"].clone();
            row["column"] = json!(label);
        }
    }
    Ok(())
}

pub(crate) fn parameter(
    r: &Request,
    ctx: &Context,
    frame: &Frame,
    col: &Column,
    contiguous: bool,
) -> Result<Value> {
    ctx.check()?;
    let values = col.clean(frame.start);
    let missing = frame.rows() - values.len();
    let burnin = match frame.burn {
        sophy_model::Burnin::States(k)
            if r.flag("workspace") && k.unsigned_abs() > 9_007_199_254_740_991 =>
        {
            json!({"states":k.to_string()})
        }
        sophy_model::Burnin::States(k) => json!({"states":integer(k)}),
        _ => serde_json::to_value(frame.burn)?,
    };
    let mut row = json!({
       "chain":frame.chain,"file":frame.path.file_name().unwrap_or_default().to_string_lossy(),"column":col.name,
       "kind":col.kind,"compat":r.compat,"compat_version":crate::version(r.compat),"filter":r.opt("filter"),
       "input_format":r.input_format,"raw":frame.raw_count,"burnin":burnin,
       "removed":frame.burn_count,"thin":r.thin,"retained":frame.rows(),"count":values.len(),"missing":missing,
       "first_state":frame.selected().first().copied().map(integer),"last_state":frame.selected().last().copied().map(integer),
       "first_index":frame.indices.get(frame.start),"last_index":frame.indices[frame.start..].last(),"input_step":integer(frame.step),
       "raw_first_state":integer(frame.raw_first),"raw_last_state":integer(frame.raw_last),"segment":1,
       "step_states":if frame.irregular {Value::Null}else{integer(frame.sample_step)},"act_unit":if frame.irregular{"retained_draws"}else{"states"}
    });
    if frame.irregular {
        row["input_step"] = Value::Null;
        row["irregular"] = json!(true);
        row["initial_step"] = integer(frame.step);
        if matches!(frame.burn, sophy_model::Burnin::States(_)) {
            row["burnin_rule"] = json!("first state at or above threshold");
        }
    }
    if missing > 0 {
        let (mut absent, mut nan, mut positive, mut negative) = (0usize, 0usize, 0usize, 0usize);
        for (index, &v) in col
            .data
            .iter()
            .enumerate()
            .skip(frame.start)
            .filter(|(_, x)| !x.is_finite())
        {
            let reason = if v.to_bits() == crate::data::ABSENT_BITS {
                absent += 1;
                "absent cell"
            } else if v.is_nan() {
                nan += 1;
                "NaN"
            } else if v.is_sign_positive() {
                positive += 1;
                "+infinity"
            } else {
                negative += 1;
                "-infinity"
            };
            ensure!(
                r.opt("missing") != Some("error"),
                "missing value ({reason}) in {} (chain {}, record {}, state {})",
                col.name,
                frame.chain,
                frame.indices[index] + 1,
                frame.states[index]
            );
        }
        row["missing_reasons"] = json!({"absent":absent,"nan":nan,"positive_infinity":positive,"negative_infinity":negative});
    }
    if frame.delphy {
        row["delphy_meaning"] = serde_json::to_value(sophy_io::delphy::meaning(&col.name))?;
    }
    if values.is_empty() {
        row["warnings"] = json!(["no finite observations"]);
        return Ok(row);
    }
    if !col.categorical() {
        let lags = if r.opt("panel") == Some("acf") {
            r.opt("lags")
                .unwrap_or("1999")
                .parse::<usize>()?
                .saturating_add(1)
                .min(values.len())
        } else {
            0
        };
        let (s, acf) = crate::stats::analyze_selected(
            &values,
            frame.sample_step as f64,
            r.compat,
            lags,
            ctx,
            contiguous,
        )?;
        extend(&mut row, serde_json::to_value(&s)?);
        if !acf.is_empty() {
            row["acf"] = serde_json::to_value(acf)?
        }
        if contiguous && (missing > 0 || r.opt("filter").is_some()) {
            row["warnings"]
                .as_array_mut()
                .unwrap()
                .push(json!(if frame.irregular {
                    "ACT uses retained draws on an irregular state axis"
                } else {
                    "ACT uses nominal sample step on retained observations"
                }))
        }
        if let Some(runtime) = r.opt("runtime-seconds") {
            let secs: Vec<f64> = runtime
                .split(',')
                .map(str::parse)
                .collect::<std::result::Result<_, _>>()?;
            let seconds = *secs
                .get(frame.chain - 1)
                .context("need one runtime per chain")?;
            ensure!(
                seconds.is_finite() && seconds > 0.,
                "runtime must be positive seconds"
            );
            row["runtime_seconds"] = json!(seconds);
            row["runtime_source"] = json!(
                r.opt("runtime-source")
                    .context("give elapsed-time source for the retained interval")?
            );
            row["ess_per_hour"] = json!(s.ess.map(|e| e * 3600. / seconds));
        } else {
            row["ess_per_hour"] = Value::Null;
            row["runtime_source"] = json!("unavailable (no elapsed time for retained interval)");
        }
    } else {
        row["constant"] = json!(values.iter().all(|x| *x == values[0]));
        if col.kind == Kind::Boolean && r.compat == Compat::Beast2 {
            // FX assigns 0 to the first boolean it encounters after burn-in.
            let p = values.iter().filter(|&&x| x != values[0]).count() as f64 / values.len() as f64;
            row["mean"] = p.into();
            row["sd"] = (p * (1. - p)).sqrt().into();
        }
        row["warnings"] = json!(["categorical parameter: numerical ACT and ESS unavailable"]);
    }
    if col.categorical() || col.kind == Kind::Integer {
        if r.flag("workspace")
            && col.kind == Kind::Integer
            && r.opt("types").is_some()
            && values.len() > 256
        {
            row["warnings"].as_array_mut().unwrap().push(json!(
                "integer frequency table omitted from bounded workspace"
            ));
        } else {
            extend(&mut row, frequencies(col, &values)?);
        }
    }
    Ok(row)
}

fn by_state(
    r: &Request,
    ctx: &Context,
    frames: &[Frame],
    k: usize,
    delta: i128,
) -> Result<Vec<Value>> {
    ensure!(delta > 0, "diagnostic-step must be positive");
    let first = frames.iter().map(|f| f.selected()[0]).max().unwrap();
    let end = frames
        .iter()
        .map(|f| *f.states.last().unwrap())
        .min()
        .unwrap();
    ensure!(first <= end, "chains have no overlapping states");
    let mut out = vec![];
    let mut state = first;
    loop {
        ctx.check()?;
        ensure!(
            (out.len() as u64 + 1).saturating_mul(1024 + frames.len() as u64 * 128)
                < r.memory_limit,
            "diagnostic series exceeds memory budget; increase diagnostic-step"
        );
        let mut ess = vec![];
        let mut cutoff = vec![];
        let mut retained = Vec::new();
        for frame in frames {
            let count = frame.selected().partition_point(|s| *s <= state);
            let x = &frame.columns[k].data[frame.start..frame.start + count];
            ess.push(if x.len() >= 2 && x.iter().all(|v| v.is_finite()) {
                analyze(x, frame.sample_step as f64, r.compat, 0, ctx)?
                    .0
                    .ess
            } else {
                None
            });
            cutoff.push(integer(frame.selected()[count - 1]));
            retained.push(x)
        }
        out.push(json!({"state":integer(state),"cutoff":cutoff,"ess":ess,"diagnostics":diagnostics(&retained,r.flag("common-prefix"))}));
        if state == end {
            break;
        }
        state = state.checked_add(delta).unwrap_or(end).min(end);
    }
    Ok(out)
}

fn combine_parameter(r: &Request, ctx: &Context, frames: &[Frame], k: usize) -> Result<Value> {
    let first = &frames[0].columns[k];
    let mut merged = Column {
        name: first.name.clone(),
        kind: first.kind,
        ..Column::default()
    };
    for frame in frames {
        let c = &frame.columns[k];
        let data = c.clean(frame.start);
        if c.categorical() {
            for &x in data.iter() {
                let label = &c.codes[x as usize];
                let idx = merged.code(label);
                merged.data.push(idx);
            }
        } else {
            merged.data.extend_from_slice(&data)
        }
    }
    ensure!(
        !merged.data.is_empty(),
        "combined parameter {} has no valid values",
        first.name
    );
    if first.kind == Kind::Integer && frames.iter().any(|f| f.columns[k].kind != Kind::Integer) {
        merged.kind = Kind::Real;
    }
    let mut row = json!({"column":first.name,"kind":merged.kind,"chain":0,"combined":true,"count":merged.data.len(),"compat":r.compat,"compat_version":crate::version(r.compat),"filter":r.opt("filter")});
    if merged.categorical() || merged.kind == Kind::Integer {
        extend(&mut row, frequencies(&merged, &merged.data)?)
    }
    if !merged.categorical() {
        extend(
            &mut row,
            serde_json::to_value(if r.flag("pool-marginals") {
                let mut summary =
                    crate::stats::analyze_selected(&merged.data, 1., r.compat, 0, ctx, false)?.0;
                summary.warnings.push("Pooled marginals have no common chain order. ACT, ESS and MCSE are unavailable.");
                summary
            } else {
                analyze(&merged.data, frames[0].sample_step as f64, r.compat, 0, ctx)?.0
            })?,
        )
    }
    Ok(row)
}

/// Upper estimate for tables still alive during column projection and
/// figure construction. Include all previously charged rows, including the
/// grouped and combined panels.
pub(crate) fn output_bytes(rows: &[Value]) -> u64 {
    let mut sum = 0u64;
    for row in rows {
        let length = |key: &str| row[key].as_array().map_or(0, |v| v.len() as u64);
        sum = sum.saturating_add(8192).saturating_add(
            1024u64.saturating_mul(length("frequencies").saturating_add(length("acf"))),
        );
        if let Some(series) = row["diagnostic_series"].as_array() {
            let n = series
                .first()
                .and_then(|p| p["ess"].as_array())
                .map_or(0, |v| v.len() as u64);
            sum = sum.saturating_add((series.len() as u64).saturating_mul(2048 + 256 * n));
        }
    }
    sum
}

fn diagnostic_bytes(frames: &[Frame], delta: i128) -> Result<u64> {
    ensure!(delta > 0, "diagnostic-step must be positive");
    let first = frames.iter().map(|f| f.selected()[0]).max().unwrap();
    let end = frames
        .iter()
        .map(|f| *f.states.last().unwrap())
        .min()
        .unwrap();
    ensure!(first <= end, "chains have no overlapping states");
    let steps = end
        .abs_diff(first)
        .div_ceil(delta as u128)
        .saturating_add(1);
    let slots = frames[0]
        .columns
        .iter()
        .filter(|c| !c.categorical())
        .count() as u128;
    let bytes = steps
        .saturating_mul(slots)
        .saturating_mul(2048 + 256 * frames.len() as u128);
    u64::try_from(bytes)
        .context("diagnostic series exceeds address space; increase diagnostic-step")
}

pub(crate) fn summaries(r: &Request, ctx: &Context, frames: &[Frame]) -> Result<Vec<Value>> {
    let tasks: Vec<_> = frames
        .iter()
        .flat_map(|frame| frame.columns.iter().map(move |col| (frame, col)))
        .collect();
    let stored = frames.iter().map(Frame::memory).sum::<u64>();
    let mut remaining = r.memory_limit.saturating_sub(stored);
    // Reserve space for the JSON tables before launching a sort or FFT. A
    // dense lag report and discrete frequencies can dwarf the input columns.
    let lags = if r.opt("panel") == Some("acf") {
        r.opt("lags")
            .unwrap_or("1999")
            .parse::<usize>()?
            .saturating_add(1)
    } else {
        0
    };
    if let Some(delta) = r.opt("diagnostic-step") {
        remaining = remaining
            .checked_sub(diagnostic_bytes(frames, delta.parse()?)?)
            .context("diagnostic series exceeds memory budget; increase diagnostic-step")?;
    }
    for &(f, c) in &tasks {
        let categories = if c.categorical() {
            c.codes.len()
        } else if c.kind == Kind::Integer {
            if r.opt("types").is_some() {
                let mut unique = std::collections::HashSet::new();
                for &x in &c.data[f.start..] {
                    if x.is_finite() && unique.insert(x as i64) {
                        ensure!(
                            (unique.len() as u64).saturating_mul(1024) <= remaining,
                            "memory budget exceeded by integer frequencies in {}",
                            c.name
                        );
                    }
                }
                unique.len()
            } else {
                // Automatic integer inference is limited to 200 levels.
                c.data.len().min(200)
            }
        } else {
            0
        };
        let extra = if c.categorical() {
            categories
        } else {
            categories.saturating_add(lags.min(f.rows()))
        };
        let reserve = 8192u64.saturating_add((extra as u64).saturating_mul(1024));
        let reserve = if r.flag("combined") || r.flag("pool-marginals") {
            reserve.saturating_mul(2)
        } else {
            reserve
        };
        remaining = remaining
            .checked_sub(reserve)
            .context("memory budget exceeded by parameter tables")?;
    }
    let width = frames.iter().map(Frame::rows).max().unwrap();
    let scratch = (width as u64) * if r.opt("marginal").is_some() { 24 } else { 16 };
    ensure!(
        remaining >= scratch,
        "insufficient memory for exact sort: need {} additional bytes",
        scratch
    );
    let parallel = (remaining / scratch)
        .min(r.threads as u64)
        .min(tasks.len() as u64)
        .max(1) as usize;
    // Never initialize the process-global Rayon pool for a single-thread
    // request. A caller's constrained pool may be reused only when bounded.
    let pool = if parallel > 1
        && (rayon::current_thread_index().is_none() || rayon::current_num_threads() > parallel)
    {
        Some(
            rayon::ThreadPoolBuilder::new()
                .start_handler(sophy_model::precision::start_worker)
                .num_threads(parallel)
                .build()?,
        )
    } else {
        None
    };
    let mut rows = Vec::with_capacity(tasks.len());
    for batch in tasks.chunks(parallel) {
        if !r.flag("quiet") {
            ctx.update(
                "parameter summaries",
                rows.len() as u64,
                Some(tasks.len() as u64),
            )?
        }
        let work = || {
            batch
                .par_iter()
                .map(|&(f, c)| parameter(r, ctx, f, c, true))
                .collect::<Result<Vec<_>>>()
        };
        if batch.len() == 1 {
            rows.push(parameter(r, ctx, batch[0].0, batch[0].1, true)?);
        } else if let Some(pool) = &pool {
            rows.extend(pool.install(work)?);
        } else {
            rows.extend(work()?);
        }
        if !r.flag("quiet") {
            ctx.update(
                "parameter summaries",
                rows.len() as u64,
                Some(tasks.len() as u64),
            )?;
        }
    }
    if let Some(name) = r.opt("marginal") {
        let mut progress = ctx.clone();
        if r.flag("quiet") {
            progress.progress = None
        }
        for ((f, c), row) in tasks.iter().zip(&mut rows) {
            if c.name == name {
                row["marginal"] = serde_json::to_value(marginal(
                    &c.clean(f.start),
                    r.opt("seed").unwrap_or("20261229").parse()?,
                    &progress,
                )?)?;
            }
        }
    }
    if !r.flag("independent") {
        let ncols = frames[0].columns.len();
        for k in 0..ncols {
            ctx.check()?;
            let c = &frames[0].columns[k];
            let sum = rows
                .iter()
                .skip(k)
                .step_by(ncols)
                .take(frames.len())
                .map(|v| v["ess"].as_f64())
                .sum::<Option<f64>>();
            let row = &mut rows[k];
            row["ess_sum"] = json!(sum);
            if !c.categorical() {
                let series: Vec<_> = frames
                    .iter()
                    .map(|frame| &frame.columns[k].data[frame.start..])
                    .collect();
                if frames.len() > 1 {
                    let shortest = series.iter().map(|x| x.len() as u64).min().unwrap();
                    let equal = series.iter().all(|x| x.len() as u64 == shortest);
                    let required =
                        if equal || r.flag("common-prefix") || r.opt("diagnostic-step").is_some() {
                            shortest
                                .saturating_mul(frames.len() as u64)
                                .saturating_mul(64)
                        } else {
                            0
                        };
                    ensure!(
                        remaining >= required,
                        "insufficient memory for rank diagnostics, need {required} additional bytes"
                    );
                }
                let d = diagnostics(&series, r.flag("common-prefix"));
                let used: Vec<_> = frames
                    .iter()
                    .zip(&d.used)
                    .map(|(f, &n)| {
                        if n == 0 {
                            Value::Null
                        } else {
                            json!([integer(f.selected()[0]), integer(f.selected()[n - 1])])
                        }
                    })
                    .collect();
                row["diagnostics"] = serde_json::to_value(d)?;
                row["diagnostics"]["state_ranges"] = Value::Array(used);
                if let Some(delta) = r.opt("diagnostic-step") {
                    row["diagnostic_series"] =
                        Value::Array(by_state(r, ctx, frames, k, delta.parse()?)?);
                }
            }
            if r.flag("combined") || r.flag("pool-marginals") {
                let additional = frames
                    .iter()
                    .map(|f| f.rows() as u64)
                    .sum::<u64>()
                    .saturating_mul(24);
                ensure!(
                    remaining >= additional,
                    "insufficient memory for combined estimates"
                );
                rows.push(combine_parameter(r, ctx, frames, k)?)
            }
            if !r.flag("quiet") && frames.len() > 1 {
                ctx.update("chain diagnostics", (k + 1) as u64, Some(ncols as u64))?;
            }
        }
    }
    Ok(rows)
}
