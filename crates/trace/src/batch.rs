//! Exact low-memory reports by repeated column projections. Retain original
//! selection axes between passes, never a partially summed approximation.
use crate::{
    data::{self, Frame},
    export, panel, report,
};
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Action, Context, Request};
use std::{io::Write, path::PathBuf, time::SystemTime};

pub(crate) fn signature(paths: &[PathBuf]) -> Result<Vec<(u64, SystemTime)>> {
    paths
        .iter()
        .map(|p| {
            let m = std::fs::metadata(p)?;
            Ok((m.len(), m.modified()?))
        })
        .collect()
}

pub(super) fn run(r: &Request, ctx: &Context, w: &mut dyn Write) -> Result<bool> {
    let requested = r.opt("column-batch").map(str::parse::<usize>).transpose()?;
    let available = matches!(r.action, Action::Trace | Action::Analyse)
        && !r.flag("independent")
        && matches!(r.opt("panel"), None | Some("estimates"))
        && matches!(r.opt("group-style"), None | Some("interval"))
        && ["pdf", "svg", "panel-data"]
            .iter()
            .all(|key| r.opt(key).is_none());
    ensure!(
        requested.is_none() || available,
        "column-batch requires matching columns and estimate intervals without a figure export"
    );
    if !available {
        return Ok(false);
    }
    ensure!(requested != Some(0), "column-batch must be positive");
    let paths = data::paths(r)?;
    if let Some(elapsed) = r.opt("runtime-seconds") {
        ensure!(
            elapsed.split(',').count() == paths.len(),
            "one elapsed time per chain required"
        );
    }
    let before = signature(&paths)?;
    let bytes = before
        .iter()
        .zip(&paths)
        .map(|((n, _), p)| {
            n.saturating_mul(if p.extension().is_some_and(|e| e == "gz") {
                6
            } else {
                1
            })
        })
        .fold(0u64, u64::saturating_add);
    if requested.is_none() && bytes < r.memory_limit {
        return Ok(false);
    }
    let mut names = if let Some(tag) = r.opt("tag") {
        ensure!(r.columns.is_empty(), "choose --tag or --column");
        tag.split(',').map(str::to_owned).collect()
    } else {
        r.columns.clone()
    };
    let discover = names.is_empty();
    let mut total = 0u64;
    let mut max_rows = 0u64;
    let show = !r.flag("quiet");
    for path in &paths {
        let mut n = 0usize;
        data::visit(path, ctx, r.memory_limit, |header, row| {
            if row.index == 0 {
                if names.is_empty() {
                    names = header[1..].to_vec();
                }
                if total == 0 && r.compat == sophy_model::Compat::Beast2 && r.opt("tag").is_some() {
                    names.sort_by_key(|name| header.iter().position(|c| c == name));
                }
                ensure!(
                    names.iter().all(|s| header[1..].contains(s))
                        && (!discover || names.len() + 1 == header.len()),
                    "inconsistent parameter set between column projections"
                );
            }
            n += 1;
            if show && n.is_multiple_of(8192) {
                ctx.update("index trace rows", n as u64, None)?;
            }
            Ok(())
        })?;
        if show {
            ctx.update("index trace rows", n as u64, Some(n as u64))?;
        }
        let capacity = n.max(4).next_power_of_two() as u64;
        total = total.saturating_add(capacity);
        max_rows = max_rows.max(n as u64);
    }
    ensure!(
        names.iter().collect::<std::collections::HashSet<_>>().len() == names.len(),
        "duplicate column in projection"
    );
    if let Some(col) = r.opt("marginal") {
        ensure!(
            names.iter().any(|v| v == col),
            "marginal column is not selected"
        )
    }
    // A single parameter has no column boundary, and its estimate panel
    // needs the one original column for the histogram.
    if names.len() == 1 {
        return Ok(false);
    }
    let row_budget = (names.len() as u64)
        .saturating_mul(paths.len() as u64)
        .saturating_mul(8192);
    let states = total.saturating_mul(25);
    let work = if paths.len() == 1 {
        max_rows.saturating_mul(if r.opt("marginal").is_some() { 24 } else { 16 })
    } else {
        total.saturating_mul(64)
    };
    let size = |axes: u64| {
        r.memory_limit
            .saturating_sub(row_budget)
            .saturating_sub(states.saturating_mul(axes))
            .saturating_sub(work)
            .checked_div(total.saturating_mul(8))
            .unwrap_or(0) as usize
    };
    if requested.is_none() && size(1) >= names.len() {
        return Ok(false);
    }
    let columns = requested.unwrap_or(names.len()).min(size(2));
    ensure!(
        columns > 0,
        "memory limit cannot hold one exact projection and its selected state axes ({} records capacity across {} files)",
        total,
        paths.len()
    );
    let chains = paths.len() + usize::from(r.flag("combined") || r.flag("pool-marginals"));
    let mut results = vec![Vec::with_capacity(names.len()); chains];
    let mut metadata = 0u64;
    let mut schema: Vec<Frame> = vec![];
    let mut projected = r.clone();
    projected.options.remove("tag");
    for group in names.chunks(columns) {
        ctx.check()?;
        projected.columns = group.to_vec();
        let kept = schema.iter().map(Frame::memory).sum::<u64>();
        projected.memory_limit = r
            .memory_limit
            .checked_sub(kept + metadata)
            .context("column metadata exceeds memory budget")?;
        let mut frames = data::load(&projected, ctx)?;
        if let Some(name) = r.opt("marginal")
            && group.iter().any(|s| s == name)
        {
            for f in &frames {
                ensure!(
                    !f.column(name)?.categorical(),
                    "marginal requires a numeric column"
                );
            }
        }
        let batch = report::summaries(&projected, ctx, &frames)?;
        metadata = metadata.saturating_add(report::output_bytes(&batch));
        ensure!(
            chains.checked_mul(group.len()) == Some(batch.len()),
            "unexpected number of rows in a column batch"
        );
        for (i, row) in batch.into_iter().enumerate() {
            results[i / group.len()].push(row);
        }
        ensure!(
            signature(&paths)? == before,
            "input changed between column projections"
        );
        for f in &mut frames {
            for c in &mut f.columns {
                c.data = vec![];
                c.codes = vec![];
            }
        }
        if schema.is_empty() {
            schema = frames;
        } else {
            for (f, next) in schema.iter_mut().zip(frames) {
                ensure!(
                    f.indices == next.indices
                        && f.states == next.states
                        && f.raw_count == next.raw_count,
                    "selected rows changed between column projections"
                );
                f.columns.extend(next.columns);
            }
        }
        if show {
            ctx.update(
                "trace columns",
                schema[0].columns.len() as u64,
                Some(names.len() as u64),
            )?;
        }
    }
    let mut all = results.into_iter().flatten().collect::<Vec<_>>();
    ctx.mark("statistics_ready");
    report::relabel(r, &mut schema, &mut all)?;
    panel::run(r, ctx, &schema, &mut all)?;
    export::traces(r, ctx, &schema)?;
    export::write(r, &schema, &all, w)?;
    Ok(true)
}
