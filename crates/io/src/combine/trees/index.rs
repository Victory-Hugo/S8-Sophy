//! Parallel validation during the percentage-burn-in pass. Only file
//! coordinates and state identifiers survive a worker. A second pass copies
//! the checked spans in input order, using the same selector and writer as
//! the serial path. Noncanonical labels and transformations use the general
//! decoder, including any file that exceeds the fixed coordinate budget.
use super::{Labels, emit};
use crate::{
    combine::{
        Meter,
        index::{Indexed, Plan as Checked},
        select::{Position, Selection},
    },
    log::Clock,
    newick::{Record, StatementLimit, Token, decode, records},
};
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Context, InputFormat, reader};
use std::{
    io::{Read, Write},
    path::Path,
    sync::mpsc,
};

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
    pub(in crate::combine) fn collect(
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
        Ok(Indexed::Ready(count, plan.map(Checked::Tree)))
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
