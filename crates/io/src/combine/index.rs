//! Coordinate parallel validation during the existing percentage count pass.
//! Results are indexed by file order. Workers report record batches to one
//! coordinator and never publish their own UI progress.
use super::{Kind, Meter, Options, logs, trees};
use crate::newick::records;
use anyhow::{Context as _, Result};
use sophy_model::{Burnin, Context};
use std::{sync::mpsc, thread};

pub(super) enum Plan {
    Tree(trees::index::Plan),
    Numeric(usize),
}
pub(super) enum Indexed {
    Ready(usize, Option<Plan>),
    // The input is valid but a statement needs a larger buffer than the
    // share assigned to one worker. Retry serially without double-counting.
    Retry(usize),
}

pub(super) fn parallel(
    opt: &Options<'_>,
    ctx: &Context,
    counts: &mut [Option<usize>],
    meter: &mut Meter<'_>,
) -> Result<Vec<Option<Plan>>> {
    let n = opt.paths.len();
    let memory = opt.r.memory_limit;
    let workers = opt.r.threads.min(n).min(8);
    if workers < 2
        || memory < 16 << 20
        || opt.preview
        || opt.lossless
        || opt.decimal
        || opt.strip
        || opt.scale.is_some()
        || !opt.r.columns.is_empty()
        || !opt.categorical.is_empty()
        || (1..=n).any(|chain| !matches!(opt.burn(chain),Burnin::Percent(p) if p>0))
    {
        return Ok(vec![]);
    }
    let budget = ((memory / 4).min(8 << 20) as usize) / n;
    // Reserve room for statement buffers, namespace tables, line lookahead
    // and the bounded offset index. Fallback never stores the full file.
    let worker_bytes = memory / (workers as u64 * 4);
    let mut plans = Vec::with_capacity(n);
    for (chunk, paths) in opt.paths.chunks(workers).enumerate() {
        thread::scope(|scope| -> Result<()> {
            let (tx, rx) = mpsc::sync_channel(32);
            let jobs: Vec<_> = paths
                .iter()
                .map(|path| {
                    let send = tx.clone();
                    thread::Builder::new().spawn_scoped(scope, move || match opt.kind {
                        Kind::Tree => {
                            trees::index::Plan::collect(path, ctx, worker_bytes, budget, send)
                        }
                        Kind::Log => logs::inspect(path, ctx, worker_bytes, send),
                    })
                })
                .collect::<std::io::Result<_>>()?;
            drop(tx);
            for rows in rx {
                // Reports may arrive in arbitrary chain order. Publish the same
                // aggregate thresholds as the serial path, including mixed tails.
                let old = meter.done;
                meter.done += rows;
                if meter.done / meter.period != old / meter.period {
                    let threshold = meter.done / meter.period * meter.period;
                    ctx.update(meter.stage, threshold, None)?;
                }
            }
            for (i, job) in jobs.into_iter().enumerate() {
                let index = chunk * workers + i;
                let outcome = job
                    .join()
                    .map_err(|_| anyhow::anyhow!("index worker failed"))?
                    .with_context(|| format!("indexing input chain {}", index + 1))?;
                match outcome {
                    Indexed::Ready(count, plan) => {
                        counts[index] = Some(count);
                        plans.push(plan);
                    }
                    Indexed::Retry(already_sent) => {
                        let count = match opt.kind {
                            Kind::Tree => records(&opt.paths[index], ctx, memory, |rec, _| {
                                if rec.index >= already_sent {
                                    meter.record()?;
                                }
                                Ok(())
                            }),
                            Kind::Log => {
                                logs::count(&opt.paths[index], ctx, memory, meter, already_sent)
                            }
                        }
                        .with_context(|| format!("indexing input chain {}", index + 1))?;
                        counts[index] = Some(count);
                        plans.push(None);
                    }
                }
            }
            Ok(())
        })?;
    }
    Ok(plans)
}
