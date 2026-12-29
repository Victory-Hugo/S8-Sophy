//! Bounded parallel projection for wide numeric logs. Each worker uses the
//! common decoder with the original header and complete records. Unsupported
//! typed cells and malformed chunks return to the streaming reader so errors
//! retain original byte/line positions.
use crate::data::{Column, Kind};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use sophy_io::LogDecoder;
use sophy_model::{Action, Context, Request};
use std::{io::Read, path::Path};

pub(super) struct Table {
    pub columns: Vec<Column>,
    pub states: Vec<i128>,
    pub width: usize,
    pub delphy: bool,
    pub irregular: bool,
}

struct Block {
    states: Vec<i128>,
    values: Vec<Vec<f64>>,
    lexical: Vec<bool>,
}

fn decode(header: &[u8], data: &[u8], indices: &[usize], ctx: &Context) -> Result<Block> {
    let mut decoder = LogDecoder::with_limit(data.len().max(header.len()) as u64);
    decoder.push(header, |_, _| Ok(()))?;
    let estimated = data.len() / ((indices.len() + 1) * 15);
    let mut block = Block {
        states: Vec::with_capacity(estimated),
        values: indices
            .iter()
            .map(|_| Vec::with_capacity(estimated))
            .collect(),
        lexical: vec![false; indices.len()],
    };
    let mut add = |_: &[String], row: sophy_io::LogRecord<'_>| -> Result<()> {
        if row.index.is_multiple_of(1024) {
            ctx.check()?;
        }
        block.states.push(row.state);
        for (j, &i) in indices.iter().enumerate() {
            let cell = row.values[i];
            let value = cell.parse::<f64>()?;
            ensure!(
                value.is_finite(),
                "non-finite cells require the typed reader"
            );
            if !block.lexical[j] && (value.fract() != 0. || cell.contains(['.', 'e', 'E'])) {
                block.lexical[j] = true;
            }
            block.values[j].push(value);
        }
        Ok(())
    };
    decoder.push(data, &mut add)?;
    decoder.finish_static(add)?;
    Ok(block)
}

pub(super) fn read(
    r: &Request,
    ctx: &Context,
    path: &Path,
    requested: &[String],
    limit: u64,
) -> Result<Option<Table>> {
    if r.threads <= 1
        || limit < 32 << 20
        || r.action == Action::Demography
        || ["types", "filter", "until-state"]
            .iter()
            .any(|k| r.opt(k).is_some())
    {
        return Ok(None);
    }
    let size = path.metadata()?.len();
    if size < 2 << 20 {
        return Ok(None);
    }
    let workers = r
        .threads
        .min(std::thread::available_parallelism().map_or(1, usize::from));
    if workers < 2 {
        return Ok(None);
    }
    let block_size = (workers << 20)
        .min(32 << 20)
        .min((limit / 64) as usize)
        .min(size.min(usize::MAX as u64) as usize);
    let mut reader = sophy_model::reader(path)?;
    let mut header = vec![];
    let mut decoder = LogDecoder::with_limit(block_size as u64);
    while decoder.names().is_empty() {
        ctx.check()?;
        header.clear();
        let buf = reader.fill_buf()?;
        let Some(n) = buf.iter().position(|b| *b == b'\n') else {
            return Ok(None);
        };
        header.extend_from_slice(&buf[..=n]);
        reader.consume(n + 1);
        decoder.push(&header, |_, _| Ok(()))?;
    }
    let names = decoder.names();
    let select = if requested.is_empty() {
        &names[1..]
    } else {
        requested
    };
    if select.is_empty() || header.len() > 65536 || select.len() < 4 {
        return Ok(None);
    }
    let mut indices = vec![];
    let mut columns = vec![];
    for name in select {
        let Some(index) = names.iter().position(|s| s == name) else {
            return Ok(None);
        };
        if index == 0 || indices.contains(&index) {
            return Ok(None);
        }
        indices.push(index);
        columns.push(Column {
            name: name.clone(),
            index,
            kind: Kind::Auto,
            ..Column::default()
        });
    }
    let mut table = Table {
        states: vec![],
        columns,
        width: names.len() - 1,
        delphy: decoder.is_delphy(),
        irregular: false,
    };
    let pool = rayon::ThreadPoolBuilder::new()
        .start_handler(sophy_model::precision::start_worker)
        .num_threads(workers)
        .build()?;
    let mut data = vec![0; block_size];
    let mut used = 0;
    let mut step = None;
    let mut end = false;
    while !end {
        ctx.check()?;
        while used < block_size {
            let n = reader.read(&mut data[used..])?;
            if n == 0 {
                end = true;
                break;
            }
            used += n;
        }
        if used == 0 {
            break;
        }
        let take = if end {
            used
        } else if let Some(i) = data[..used].iter().rposition(|b| *b == b'\n') {
            i + 1
        } else {
            return Ok(None);
        };
        if take == 0 {
            return Ok(None);
        }
        // A short record group can contain many single-digit fields. Reserve
        // worst-case decode buffers before parsing any group.
        let mut start = 0;
        let mut slices = vec![];
        let chunk = take.div_ceil(workers * 2).max(1 << 16);
        for at in (chunk..take).step_by(chunk) {
            if at <= start {
                continue;
            }
            let Some(n) = data[at..take].iter().position(|b| *b == b'\n') else {
                break;
            };
            let next = at + n + 1;
            slices.push(&data[start..next]);
            start = next;
        }
        if start < take {
            slices.push(&data[start..take]);
        }
        let batch = pool.install(|| {
            slices
                .par_iter()
                .map(|slice| decode(&header, slice, &indices, ctx))
                .collect::<Result<Vec<_>>>()
        });
        let Ok(blocks) = batch else {
            ctx.check()?;
            return Ok(None);
        };
        let total = table.states.len() + blocks.iter().map(|b| b.states.len()).sum::<usize>();
        let expected = total.next_power_of_two().max(4);
        let overhead = if crate::workspace::enabled(r) { 41 } else { 25 };
        let bytes = (expected as u128) * (overhead + 8 * indices.len()) as u128;
        if bytes + block_size as u128 * 12 > limit as u128 {
            return Ok(None);
        }
        if total > table.states.capacity() {
            table.states.reserve_exact(expected - table.states.len());
            for c in &mut table.columns {
                c.data.reserve_exact(expected - c.data.len())
            }
        }
        for block in blocks {
            for state in block.states {
                if let Some(&previous) = table.states.last() {
                    let Some(delta) = state.checked_sub(previous) else {
                        return Ok(None);
                    };
                    if delta <= 0 {
                        return Ok(None);
                    }
                    let original = step.get_or_insert(delta);
                    if *original != delta {
                        if !table.delphy {
                            return Ok(None);
                        }
                        table.irregular = true;
                    }
                }
                table.states.push(state);
            }
            for (j, values) in block.values.into_iter().enumerate() {
                let c = &mut table.columns[j];
                c.lexical_real |= block.lexical[j];
                c.data.extend_from_slice(&values);
            }
        }
        ensure!(table.states.len() == total, "incomplete numeric block");
        if !r.flag("quiet") {
            ctx.update("read rows", total as u64, None)?;
        }
        data.copy_within(take..used, 0);
        used -= take;
    }
    Ok(Some(table))
}
