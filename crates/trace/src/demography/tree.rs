//! State identity is established on the complete inputs, before burn-in,
//! thinning or filtering. A tree contributes only its event-time vectors.
use super::Frame;
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use sophy_io::{
    delphy::{Key, pair},
    newick::{self, Tree},
};
use sophy_model::{Compat, Context, Request};
use std::path::Path;

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Audit {
    pub matched: usize,
    pub selected: usize,
    pub missing_logs: usize,
    pub missing_trees: usize,
    pub first_missing_log: Option<Key>,
    pub first_missing_tree: Option<Key>,
    pub segments: usize,
    pub log_step: Option<i128>,
    pub tree_step: Option<i128>,
}

pub(super) struct Events {
    pub row: usize,
    pub tips: Vec<f64>,
    pub joins: Vec<f64>,
}
impl Events {
    fn from(tree: Tree, tracer: bool, row: usize) -> Result<Self> {
        let mut depth = vec![0.; tree.nodes.len()];
        let mut root: f64 = 0.;
        for (i, n) in tree.nodes.iter().enumerate().rev() {
            if n.children.is_empty() {
                root = root.max(depth[i]);
            }
            for &child in &n.children {
                let length = tree.nodes[child].length;
                ensure!(
                    length.is_finite() && length >= 0.,
                    "invalid branch at state {}",
                    tree.state
                );
                depth[child] = depth[i] + length;
            }
        }
        ensure!(
            root.is_finite() && root > 0.,
            "missing positive tree height at state {}",
            tree.state
        );
        let mut tips = Vec::with_capacity(tree.nodes.len() / 2 + 1);
        let mut joins = Vec::with_capacity(tree.nodes.len() / 2);
        for (n, d) in tree.nodes.iter().zip(depth) {
            let height = root - d;
            if n.children.is_empty() {
                tips.push(height)
            } else {
                ensure!(
                    !tracer || n.children.len() == 2,
                    "Tracer requires a bifurcating tree at state {}",
                    tree.state
                );
                joins.extend(std::iter::repeat_n(height, n.children.len() - 1));
            }
        }
        ensure!(
            !joins.is_empty(),
            "missing coalescent events at state {}",
            tree.state
        );
        tips.sort_unstable_by(f64::total_cmp);
        joins.sort_unstable_by(f64::total_cmp);
        Ok(Self { row, tips, joins })
    }
    pub fn lineages(&self, t: f64, tracer: bool) -> f64 {
        let samples = if tracer {
            self.tips.len()
        } else {
            self.tips.partition_point(|&a| a <= t)
        };
        let merged = self.joins.partition_point(|&a| a < t);
        (samples - merged) as f64
    }
}
fn key(keys: &[Key], chain: usize, state: i128) -> Result<Key> {
    let mut segment = 1;
    if let Some(prev) = keys.last() {
        ensure!(
            prev.state != state,
            "chain {chain} segment {}: duplicate state {state}",
            prev.segment
        );
        segment = prev.segment + usize::from(state < prev.state);
    }
    Ok(Key {
        chain,
        segment,
        state,
    })
}
fn step(keys: &[Key]) -> Option<i128> {
    let mut increments = keys
        .windows(2)
        .filter(|pair| pair[0].segment == pair[1].segment)
        .map(|pair| pair[1].state.checked_sub(pair[0].state));
    let first = increments.next()??;
    increments.all(|d| d == Some(first)).then_some(first)
}

pub(super) fn events(
    r: &Request,
    ctx: &Context,
    f: &Frame,
    path: &Path,
    budget: u64,
) -> Result<(Vec<Events>, Audit)> {
    let strict = match r.opt("pairing").unwrap_or("strict") {
        "strict" => true,
        "intersect" => false,
        _ => anyhow::bail!("pairing must be strict or intersect"),
    };
    let mut logs = Vec::with_capacity(f.raw_count);
    for &state in &f.original_states {
        logs.push(key(&logs, f.chain, state)?);
    }
    // Keys are ordered by segment then state within this chain.
    let mut keys = Vec::new();
    let mut selected = Vec::with_capacity(f.rows());
    let mut bytes = logs.len() as u64 * 128 + f.rows() as u64 * 64;
    ensure!(bytes <= budget, "log/tree identities exceed memory limit");
    let until = r.opt("until-state").map(str::parse::<i128>).transpose()?;
    let count = newick::visit_identified(path, ctx, |index, tree| {
        if until.is_some_and(|end| tree.state > end) {
            return Ok(());
        }
        let k = key(&keys, f.chain, tree.state)?;
        bytes += 160;
        if let Ok(i) = logs.binary_search(&k)
            && let Ok(j) = f.indices[f.start..].binary_search(&i)
        {
            let event = Events::from(tree, r.compat == Compat::Tracer, j + f.start)?;
            bytes += (event.tips.capacity() + event.joins.capacity()) as u64 * 8;
            selected.push(event);
        }
        ensure!(
            bytes <= budget,
            "tree events exceed memory limit at tree {}",
            index + 1
        );
        keys.push(k);
        if !r.flag("quiet") && (index + 1).is_multiple_of(128) {
            ctx.update("pair posterior trees", (index + 1) as u64, None)?;
        }
        Ok(())
    })?;
    if !r.flag("quiet") {
        ctx.update("pair posterior trees", count as u64, Some(count as u64))?
    }
    let alignment = pair(&logs, &keys)?;
    if strict {
        if let Some(k) = alignment.first_missing_tree {
            anyhow::bail!(
                "chain {} segment {}: missing tree at original state {} ({} unmatched log rows, {} unmatched trees)",
                k.chain,
                k.segment,
                k.state,
                alignment.missing_trees,
                alignment.missing_logs
            )
        }
        if let Some(k) = alignment.first_missing_log {
            anyhow::bail!(
                "chain {} segment {}: missing log at original state {}",
                k.chain,
                k.segment,
                k.state
            );
        }
    }
    ensure!(
        !selected.is_empty(),
        "chain {}: no overlapping tree and log states after selection",
        f.chain
    );
    let audit = Audit {
        matched: alignment.matches.len(),
        selected: selected.len(),
        missing_trees: alignment.missing_trees,
        missing_logs: alignment.missing_logs,
        first_missing_log: alignment.first_missing_log,
        first_missing_tree: alignment.first_missing_tree,
        segments: logs.last().context("empty log")?.segment,
        log_step: step(&logs),
        tree_step: step(&keys),
    };
    Ok((selected, audit))
}
