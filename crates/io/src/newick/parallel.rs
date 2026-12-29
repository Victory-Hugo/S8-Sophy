//! Ordered batches. Only the raw statement and a shared immutable label table
//! cross thread boundaries. A pool never owns more than one pending batch.
use super::{Namespace, Record, Taxa, Tree, decode, records};
use anyhow::{Context as _, Result, ensure};
use rayon::prelude::*;
use sophy_model::Context;
use std::{path::Path, sync::Arc};

struct Job {
    raw: String,
    namespace: Arc<Namespace>,
    index: usize,
    offset: u64,
    state: i128,
    explicit_state: bool,
    body: usize,
}
impl Job {
    fn run<const ATTRS: bool>(self, ctx: &Context) -> Result<Tree> {
        ctx.check()?;
        let mut taxa = Taxa {
            seen: vec![0; self.namespace.names.len()],
            namespace: self.namespace,
        };
        let r = Record {
            raw: &self.raw,
            index: self.index,
            state: self.state,
            explicit_state: self.explicit_state,
            offset: self.offset,
            head: 0,
            after_id: 0,
            body: self.body,
        };
        decode::<true, ATTRS>(r, &mut taxa, |_, _, _| Ok(()))
            .with_context(|| format!("tree record {} at byte {}", self.index + 1, self.offset))
    }
}

fn flush<const ATTRS: bool>(
    pool: &rayon::ThreadPool,
    ctx: &Context,
    batch: &mut Vec<Job>,
    f: &mut impl FnMut(usize, Tree) -> Result<()>,
) -> Result<()> {
    if batch.is_empty() {
        return Ok(());
    }
    let start = batch[0].index;
    let trees: Vec<_> = pool.install(|| batch.par_drain(..).map(|j| j.run::<ATTRS>(ctx)).collect());
    for (i, tree) in trees.into_iter().enumerate() {
        ctx.check()?;
        f(start + i, tree?)?;
    }
    Ok(())
}

fn visit_impl<const ATTRS: bool>(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    mut f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    ensure!((1..=1024).contains(&threads), "invalid parser thread count");
    ensure!(max_bytes > 0, "empty tree memory budget");
    let pool = if threads > 1 {
        Some(
            rayon::ThreadPoolBuilder::new()
                .start_handler(sophy_model::precision::start_worker)
                .num_threads(threads)
                .build()?,
        )
    } else {
        None
    };
    let mut pending = vec![];
    let mut cost = 0u64;
    let count = records(path, ctx, max_bytes, |record, taxa| {
        // A bare Newick file has no dictionary. Discover it in the first tree.
        if !taxa.frozen || pool.is_none() {
            let tree = decode::<true, ATTRS>(record, taxa, |_, _, _| Ok(()))?;
            let size = tree.nodes.iter().fold(0usize, |total, n| {
                total
                    + std::mem::size_of_val(n)
                    + n.children.len() * 8
                    + n.label.len()
                    + n.node_attrs
                        .iter()
                        .chain(&n.edge_attrs)
                        .map(|a| 24 + a.len())
                        .sum::<usize>()
            });
            ensure!(
                size as u64 <= max_bytes,
                "tree exceeds parser memory budget"
            );
            return f(record.index, tree);
        }
        let pool = pool.as_ref().unwrap();
        // Includes terminal labels, arena, per-child buffers, annotation
        // strings, the owned statement, and duplicate checks.
        let size = (record.raw.len() as u64)
            .saturating_mul(4)
            .saturating_add((taxa.names.len() as u64).saturating_mul(512))
            .saturating_add(taxa.label_bytes as u64);
        ensure!(
            size <= max_bytes,
            "tree needs about {size} bytes, parser budget is {max_bytes}"
        );
        if pending.len() >= threads * 4 || cost > max_bytes - size {
            flush::<ATTRS>(pool, ctx, &mut pending, &mut f)?;
            cost = 0;
        }
        pending.push(Job {
            raw: record.raw.to_owned(),
            namespace: taxa.namespace.clone(),
            index: record.index,
            offset: record.offset,
            state: record.state,
            explicit_state: record.explicit_state,
            body: record.body,
        });
        cost += size;
        Ok(())
    })?;
    if let Some(pool) = pool {
        flush::<ATTRS>(&pool, ctx, &mut pending, &mut f)?;
    }
    Ok(count)
}

/// Parse in bounded batches and restore the input order before delivering
/// complete trees. An error never silently drops a tree.
pub fn visit_parallel(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    visit_impl::<true>(path, ctx, threads, max_bytes, f)
}
/// As visit_parallel but omit internal labels and attributes. Leaf names,
/// branch lengths, shape and all syntax checks are unchanged.
pub fn visit_topologies(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    visit_impl::<false>(path, ctx, threads, max_bytes, f)
}
