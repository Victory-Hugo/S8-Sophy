//! Parallel validation during the percentage-burn-in pass. Only file
//! coordinates and state identifiers survive a worker. A second pass copies
//! the checked spans in input order, using the same selector and writer as
//! the serial path. Noncanonical labels and transformations use the general
//! decoder, including any file that exceeds the fixed coordinate budget.
use super::{Labels, emit};
use crate::{
    combine::{
        Meter,
        options::Options,
        select::{Position, Selection},
    },
    log::Clock,
    newick::{Record, StatementLimit, Token, decode, records},
};
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Burnin, Context, InputFormat, reader};
use std::{
    io::{Read, Write},
    path::Path,
    sync::mpsc,
    thread,
};

enum Indexed {
    Ready(usize, Option<Plan>),
    // The input is valid but a statement needs a larger buffer than the
    // share assigned to one worker. Retry serially without double-counting.
    Retry(usize),
}
struct Entry {
    state: i128,
    offset: u64,
    len: usize,
    head: usize,
    after_id: usize,
}
#[derive(Default)]
pub(in crate::combine) struct Plan {
    names: Vec<String>,
    entries: Vec<Entry>,
}
impl Plan {
    fn collect(
        path: &Path,
        ctx: &Context,
        limit: u64,
        budget: usize,
        progress: mpsc::SyncSender<u64>,
    ) -> Result<Indexed> {
        let mut sent = 0;
        let mut plan = Some(Self::default());
        let mut space = budget;
        let count = records(path, ctx, limit, |rec, taxa| {
            if let Some(p) = &mut plan {
                if rec.index == 0 {
                    let label_bytes = taxa
                        .names
                        .iter()
                        .map(|name| name.len() + std::mem::size_of::<String>())
                        .sum::<usize>();
                    space = space.saturating_sub(label_bytes);
                    if space > 0 {
                        p.names = taxa.names.clone();
                    }
                }
                // Preflight the complete body, even for records that may be
                // discarded. Reject syntax or metadata errors at the source.
                let mut canonical = rec.explicit_state
                    && rec.after_id > rec.head
                    && p.names.len() == taxa.names.len()
                    && taxa.direct_codes();
                if canonical && space >= 2 * std::mem::size_of::<Entry>() {
                    decode::<false, false>(rec, taxa, |start, end, token| {
                        if let Token::Leaf(id) = token {
                            let code = &rec.raw[start..end];
                            canonical &= !code.starts_with(['0', '+'])
                                && code.parse::<usize>() == Ok(id + 1);
                        }
                        Ok(())
                    })?;
                    if canonical {
                        space -= 2 * std::mem::size_of::<Entry>();
                        p.entries.push(Entry {
                            state: rec.state,
                            offset: rec.offset,
                            len: rec.raw.len(),
                            head: rec.head,
                            after_id: rec.after_id,
                        });
                    }
                } else {
                    canonical = false;
                }
                if !canonical {
                    plan = None;
                }
            }
            if (rec.index + 1).is_multiple_of(64) {
                progress.send(64)?;
                sent += 64;
            }
            Ok(())
        });
        if matches!(&count,Err(error) if error.is::<StatementLimit>()) {
            return Ok(Indexed::Retry(sent));
        }
        let count = count?;
        progress.send((count % 64) as u64)?;
        Ok(Indexed::Ready(count, plan))
    }
    pub(in crate::combine) fn compatible(&self, labels: &Labels) -> bool {
        labels.ids.is_empty()
            || (labels.ids.len() == self.names.len()
                && self
                    .names
                    .iter()
                    .enumerate()
                    .all(|(i, name)| labels.ids.get(name) == Some(&i)))
    }
    pub(in crate::combine) fn write(
        &self,
        path: &Path,
        ctx: &Context,
        sel: &mut Selection<'_, '_>,
        labels: &mut Labels,
        w: &mut dyn Write,
        meter: &mut Meter<'_>,
    ) -> Result<()> {
        let mut input = reader(path)?;
        let first = input.fill_buf()?;
        let opt = sel.opt;
        let delphy = opt.r.input_format == InputFormat::Delphy
            || (opt.r.input_format == InputFormat::Auto
                && first[..first.len().min(1024)]
                    .windows(6)
                    .any(|w| w.eq_ignore_ascii_case(b"delphy")));
        if labels.ids.is_empty() {
            labels.header(path, self.entries[0].offset, (&self.names, true), opt, w)?;
        }
        sel.report.width = self.names.len();
        let mut position = 0;
        let mut buffer = Vec::new();
        let mut clock = Clock::default();
        for (index, item) in self.entries.iter().enumerate() {
            ctx.check()?;
            clock.advance(item.state, delphy)?;
            let output = sel.next(Position {
                index,
                state: item.state,
                offset: item.offset + item.head as u64,
                segment: clock.segment,
            })?;
            if let Some(state) = output {
                let gap = item
                    .offset
                    .checked_sub(position)
                    .context("invalid indexed tree offset")?;
                if gap > 0 {
                    let skipped =
                        std::io::copy(&mut input.by_ref().take(gap), &mut std::io::sink())?;
                    ensure!(skipped == gap, "tree input changed between passes");
                }
                let available = input.fill_buf()?;
                let borrowed = available.len() >= item.len;
                let bytes = if borrowed {
                    &available[..item.len]
                } else {
                    buffer.resize(item.len, 0);
                    input.read_exact(&mut buffer)?;
                    &buffer
                };
                let raw = std::str::from_utf8(bytes)?;
                ensure!(
                    raw.is_char_boundary(item.head)
                        && raw.is_char_boundary(item.after_id)
                        && raw.ends_with(';'),
                    "tree input changed between passes"
                );
                let rec = Record {
                    index,
                    offset: item.offset,
                    state: item.state,
                    raw,
                    head: item.head,
                    after_id: item.after_id,
                    body: 0,
                    explicit_state: true,
                };
                emit(w, rec, state, &[], &[], &[], opt)?;
                if borrowed {
                    input.consume(item.len)
                }
                position = item.offset + item.len as u64;
            }
            meter.record()?;
        }
        Ok(())
    }
}

pub(in crate::combine) fn parallel(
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
                    thread::Builder::new().spawn_scoped(scope, move || {
                        Plan::collect(path, ctx, worker_bytes, budget, send)
                    })
                })
                .collect::<std::io::Result<_>>()?;
            drop(tx);
            for rows in rx {
                meter.done += rows;
                if rows != 0 {
                    ctx.update(meter.stage, meter.done, None)?;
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
                        let count = records(&opt.paths[index], ctx, memory, |rec, _| {
                            if rec.index >= already_sent {
                                meter.record()?;
                            }
                            Ok(())
                        })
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
