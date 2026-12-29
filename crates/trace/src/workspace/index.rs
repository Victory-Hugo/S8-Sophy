//! Exact parameter-list summaries, one bounded projection at a time.
use super::{Axis, ess_method, unavailable};
use crate::{batch, data, stats};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_model::{Context, Request};
use std::{
    collections::HashSet,
    io::{BufRead, Write},
    path::Path,
};

fn names(path: &Path, r: &Request, ctx: &Context) -> Result<Vec<String>> {
    if !r.columns.is_empty() {
        return Ok(r.columns.clone());
    }
    let mut file = sophy_model::reader(path)?;
    let mut decoder = sophy_io::LogDecoder::with_limit(r.memory_limit);
    while decoder.names().is_empty() {
        ctx.check()?;
        let chunk = file.fill_buf()?;
        ensure!(!chunk.is_empty(), "empty parameter header");
        let length = chunk
            .iter()
            .position(|&b| b == b'\n')
            .map_or(chunk.len(), |i| i + 1);
        decoder.push(&chunk[..length], |_, _| Ok(()))?;
        file.consume(length);
    }
    Ok(decoder.names()[1..].to_vec())
}

fn projection(
    r: &Request,
    ctx: &Context,
    cache: Option<&crate::PreviewCache>,
) -> Result<Vec<Value>> {
    let mut frames = super::load(r, ctx, cache)?;
    let axes: Vec<_> = frames
        .iter_mut()
        .map(|f| Axis::prepare(f, r.thin, ctx))
        .collect::<Result<_>>()?;
    let mut remaining = r
        .memory_limit
        .saturating_sub(frames.iter().map(data::Frame::memory).sum::<u64>());
    let mut output = Vec::new();
    for (i, name) in r.columns.iter().enumerate() {
        let mut count = 0;
        let mut ess: Option<f64> = Some(0.);
        let mut reason = None;
        let mut kind = None;
        let mut chains = vec![];
        let mut series = vec![];
        let mut categorical = false;
        for (frame, axis) in frames.iter().zip(&axes) {
            ctx.check()?;
            let c = &frame.columns[i];
            let values = &c.data[frame.start..];
            let valid = values.iter().filter(|v| v.is_finite()).count();
            count += valid;
            ensure!(
                valid == values.len() || r.opt("missing") != Some("error"),
                "missing value in {name} (chain {})",
                frame.chain
            );
            if !c.absent() && valid > 0 {
                if let Some(prev) = kind {
                    if prev != c.kind && !c.categorical() {
                        kind = Some(data::Kind::Real);
                    }
                } else {
                    kind = Some(c.kind);
                }
            }
            let mut why = unavailable(c, valid, values.len(), axis);
            series.push(values);
            categorical |= c.categorical() && !c.absent() && valid != 0;
            let summary = if valid > 0 && !c.categorical() {
                ensure!(
                    (valid as u128) * 16 <= remaining as u128,
                    "insufficient memory budget for parameter sort"
                );
                let clean = c.clean(frame.start);
                Some(
                    stats::analyze_selected(
                        &clean,
                        frame.sample_step as f64,
                        r.compat,
                        0,
                        ctx,
                        !axis.interrupted && valid == values.len(),
                    )?
                    .0,
                )
            } else {
                None
            };
            let estimate = summary.as_ref().and_then(|s| s.ess);
            if why.is_none() && estimate.is_none() {
                why = Some(super::undefined(values))
            }
            let effective = estimate.filter(|_| why.is_none());
            ess = ess.zip(effective).map(|(s, e)| s + e);
            if let Some(why) = why {
                reason.get_or_insert_with(|| format!("chain {}: {why}", frame.chain));
            }
            let burnin = match frame.burn {
                sophy_model::Burnin::States(k) if k.unsigned_abs() > 9_007_199_254_740_991 => {
                    json!({"states":k.to_string()})
                }
                other => serde_json::to_value(other)?,
            };
            let p = summary.as_ref();
            chains.push(json!({
                "chain":frame.chain,"raw_last_state":frame.raw_last.to_string(), "raw_count":frame.raw_count,
                "retained":frame.rows(),"burnin":burnin,"removed":frame.burn_count,
                "count":valid, "mean":p.map(|s|s.mean),"median":p.map(|s|s.median),
                "sd":p.map(|s|s.sd),"mcse":p.and_then(|s|s.mcse),
                "hpd95":p.map(|s|s.hpd95), "ess":effective,"ess_reason":why,
            }));
        }
        let description = super::describe(&series, &chains, count, categorical, r, remaining)?;
        let mut row = json!({
            "column":name, "kind":kind.unwrap_or(frames[0].columns[i].kind),
            "count":count, "ess":ess, "ess_method":ess_method(r,true), "ess_reason":reason, "chains":chains
        });
        row.as_object_mut().unwrap().extend(
            serde_json::to_value(description)?
                .as_object()
                .unwrap()
                .clone(),
        );
        remaining = remaining
            .checked_sub(3072 + 2304 * frames.len() as u64)
            .ok_or_else(|| anyhow::anyhow!("parameter list exceeds memory budget"))?;
        output.push(row);
    }
    Ok(output)
}

pub(super) fn run(
    r: &Request,
    ctx: &Context,
    w: &mut dyn Write,
    cache: Option<&crate::PreviewCache>,
) -> Result<()> {
    let paths = data::paths(r)?;
    let before = batch::signature(&paths)?;
    let columns = names(&paths[0], r, ctx)?;
    ensure!(!columns.is_empty(), "no parameters");
    ensure!(
        columns.iter().collect::<HashSet<_>>().len() == columns.len(),
        "duplicate workspace parameter"
    );
    let mut batch = r.opt("column-batch").unwrap_or("16").parse::<usize>()?;
    ensure!(batch > 0, "column-batch must be positive");
    let mut request = r.clone();
    let mut done = 0;
    w.write_all(b"[")?;
    while done < columns.len() {
        ctx.check()?;
        let end = done.saturating_add(batch).min(columns.len());
        request.columns = columns[done..end].to_vec();
        if let Some(overrides) = r.opt("types") {
            data::types(r)?;
            let selected = overrides
                .split(',')
                .filter(|item| {
                    item.split_once('=')
                        .is_some_and(|(name, _)| request.columns.iter().any(|c| c == name))
                })
                .collect::<Vec<_>>();
            if selected.is_empty() {
                request.options.remove("types");
            } else {
                request.options.insert("types".into(), selected.join(","));
            }
        }
        let rows = match projection(&request, ctx, cache) {
            Err(e)
                if end - done > 1
                    && e.chain()
                        .any(|cause| cause.to_string().contains("memory budget")) =>
            {
                batch = (end - done).div_ceil(2);
                continue;
            }
            result => result?,
        };
        ensure!(
            data::paths(r)? == paths && batch::signature(&paths)? == before,
            "input changed during workspace index"
        );
        for row in rows {
            if done > 0 {
                w.write_all(b",")?;
            }
            serde_json::to_writer(&mut *w, &row)?;
            done += 1;
        }
        if !r.flag("quiet") {
            ctx.update(
                "parameter summaries",
                done as u64,
                Some(columns.len() as u64),
            )?;
        }
    }
    ctx.mark("statistics_ready");
    w.write_all(b"]\n")?;
    Ok(())
}
