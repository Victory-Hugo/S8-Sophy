//! Topology diagnostics keep the chains distinct at every stage. A within-
//! chain comparison visits only the upper triangle. Between chains it must
//! visit the entire Cartesian product, including equal local indices.
use crate::clades::{Catalog, Id, NONE};
use crate::frechet::{Frechet, frechet, rf_sides};
use crate::options::Settings;
use crate::selection::{Chain, Plan, Source, single};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use serde::Serialize;
use sophy_model::{Context, Format};
use std::collections::BTreeMap;
use std::io::Write;

struct Sample {
    source: Source,
    splits: Vec<Id>,
}
#[derive(Serialize)]
struct RefDistance {
    source: Source,
    symmetric_rf: usize,
    x_one_sided_rf: usize,
}
#[derive(Serialize)]
struct Trace<'a> {
    #[serde(flatten)]
    chain: &'a Chain,
    #[serde(flatten)]
    frechet: Frechet,
    within_rf: BTreeMap<usize, u64>,
    distance_trace: Vec<RefDistance>,
}
#[derive(Serialize)]
struct Between {
    chain_a: usize,
    chain_b: usize,
    pairs: u128,
    rf: BTreeMap<usize, u64>,
}
#[derive(Serialize)]
struct Frequency<'a> {
    id: Id,
    #[serde(skip_serializing_if = "Option::is_none")]
    clade: Option<Vec<&'a str>>,
    sampled_ancestor: Option<&'a str>,
    count: Vec<usize>,
    frequency: Vec<f64>,
    max_difference: f64,
}
#[derive(Serialize)]
struct Report<'a> {
    metric: &'static str,
    pairs: u128,
    settings: &'a Settings,
    passes: usize,
    index_bytes: u64,
    reference: Option<Source>,
    chains: Vec<Trace<'a>>,
    between: Vec<Between>,
    clades: Vec<Frequency<'a>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    taxa: Option<&'a [String]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    children: Option<Vec<&'a [Id]>>,
}

pub(crate) fn run(plan: &mut Plan<'_>, opt: &mut Settings, w: &mut dyn Write) -> Result<()> {
    let req = plan.req;
    let ctx = plan.ctx;
    let mut cat = Catalog::new(false, opt.sampled_ancestors, req.memory_limit);
    let mut groups: Vec<Vec<Sample>> = (0..plan.chains.len()).map(|_| Vec::new()).collect();
    let mut bytes = 0u64;
    plan.packed("Index rooted splits", false, |source, t| {
        let layout = cat.index(&t, true, false)?;
        let splits = layout.splits(cat.names.len());
        bytes += 64 + splits.capacity() as u64 * 4;
        ensure!(
            cat.bytes() + bytes <= req.memory_limit,
            "tree trace split index exceeds memory limit; need at least {} bytes",
            cat.bytes() + bytes
        );
        groups[source.chain - 1].push(Sample { source, splits });
        Ok(())
    })?;
    if cat.names.len() > 4096 || cat.entries.iter().map(|c| c.size as u64).sum::<u64>() > 2_000_000
    {
        opt.compact = true;
    }
    let mut reference = None;
    let reference_splits = if let Some(file) = req.opt("reference") {
        cat.map(&single(file, ctx)?, false)?.splits(cat.names.len())
    } else {
        reference = Some(groups[0][0].source);
        groups[0][0].splits.clone()
    };
    let n = plan.count as u128;
    let pairs = n * (n - 1) / 2;
    let total = u64::try_from(pairs)?;
    ctx.update("Exact rooted RF pairs", 0, Some(total))?;
    let mut chains = vec![];
    let mut between = vec![];
    let mut done = 0;
    let pool = Pairs {
        ctx,
        block: opt.block,
        total,
        threads: req.threads,
        pool: (req.threads > 1)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .num_threads(req.threads)
                    .build()
            })
            .transpose()?,
    };
    for (i, g) in groups.iter().enumerate() {
        let (hist, sums) = pool.compare(g, g, true, &mut done)?;
        let trace = g
            .iter()
            .map(|s| {
                let (left, right) = rf_sides(&s.splits, &reference_splits);
                RefDistance {
                    source: s.source,
                    symmetric_rf: left + right,
                    x_one_sided_rf: left,
                }
            })
            .collect();
        chains.push(Trace {
            chain: &plan.chains[i],
            frechet: frechet(sums),
            within_rf: hist,
            distance_trace: trace,
        });
        for (j, other) in groups.iter().enumerate().skip(i + 1) {
            let (hist, _) = pool.compare(g, other, false, &mut done)?;
            between.push(Between {
                chain_a: i + 1,
                chain_b: j + 1,
                pairs: g.len() as u128 * other.len() as u128,
                rf: hist,
            });
        }
    }
    ensure!(done == total, "pair count mismatch");
    let mut clades = vec![];
    let mut by_chain = vec![vec![0usize; cat.entries.len()]; groups.len()];
    for (chain, samples) in groups.iter().enumerate() {
        for sample in samples {
            for &id in &sample.splits {
                by_chain[chain][id as usize] += 1;
            }
        }
    }
    for id in cat.internal() {
        let count = by_chain.iter().map(|c| c[id as usize]).collect::<Vec<_>>();
        if count.iter().all(|&v| v == 0) {
            continue;
        }
        let frequency = count
            .iter()
            .zip(&groups)
            .map(|(&k, c)| k as f64 / c.len() as f64)
            .collect::<Vec<_>>();
        let max_difference = frequency.iter().copied().fold(0., f64::max)
            - frequency.iter().copied().fold(1., f64::min);
        let ancestor = cat[id].ancestor;
        clades.push(Frequency {
            id,
            clade: (!opt.compact).then(|| cat.labels(id)),
            sampled_ancestor: (ancestor != NONE).then(|| cat.names[ancestor as usize].as_str()),
            count,
            frequency,
            max_difference,
        });
    }
    clades.sort_by(|a, b| {
        b.max_difference
            .total_cmp(&a.max_difference)
            .then(a.id.cmp(&b.id))
    });
    let report = Report {
        metric: "rooted symmetric RF",
        pairs,
        settings: opt,
        passes: plan.passes,
        index_bytes: cat.bytes() + bytes,
        reference,
        chains,
        between,
        clades,
        taxa: opt.compact.then_some(cat.names.as_slice()),
        children: opt
            .compact
            .then(|| cat.entries.iter().map(|x| x.children.as_ref()).collect()),
    };
    if let Some(path) = req.opt("matrix") {
        ctx.atomic(path.as_ref(), |out| write_matrix(&groups, ctx, out))?;
    }
    if let Some(path) = req.opt("clade-sources") {
        ctx.atomic(path.as_ref(), |out| {
            writeln!(out, "clade_id\tchain\tindex\tstate")?;
            for s in groups.iter().flatten() {
                ctx.check()?;
                for id in &s.splits {
                    writeln!(
                        out,
                        "{id}\t{}\t{}\t{}",
                        s.source.chain, s.source.index, s.source.state
                    )?;
                }
            }
            Ok(())
        })?;
    }
    if let Some(path) = req.opt("clade-report") {
        ctx.atomic(path.as_ref(), |out| write_clades(&report.clades, out))?;
    }
    if let Some(path) = req.opt("tree-summary") {
        ctx.atomic(path.as_ref(), |out| {
            Ok(serde_json::to_writer(out, &report)?)
        })?;
    }
    match req.format {
        Format::Json => {
            serde_json::to_writer(&mut *w, &report)?;
            writeln!(w)?;
        }
        Format::Native | Format::Tsv => {
            writeln!(
                w,
                "chain\tretained\tpairs\tvariance\tcutoff\tact\tess\treason"
            )?;
            fn display<T: ToString>(x: Option<T>) -> String {
                x.map_or_else(|| "NA".into(), |v| v.to_string())
            }
            for x in &report.chains {
                let f = &x.frechet;
                writeln!(
                    w,
                    "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                    x.chain.chain,
                    f.samples,
                    f.pairs,
                    display(f.variance),
                    display(f.cutoff),
                    display(f.act),
                    display(f.ess),
                    f.reason.unwrap_or("")
                )?;
            }
        }
    }
    Ok(())
}

fn write_clades(clades: &[Frequency<'_>], out: &mut dyn Write) -> Result<()> {
    writeln!(
        out,
        "clade_id\tclade\tchain\tcount\tfrequency\tmax_difference"
    )?;
    for f in clades {
        let label = serde_json::to_string(&f.clade)?;
        for (i, &p) in f.frequency.iter().enumerate() {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}",
                f.id,
                label,
                i + 1,
                f.count[i],
                p,
                f.max_difference
            )?;
        }
    }
    Ok(())
}
fn write_matrix(groups: &[Vec<Sample>], ctx: &Context, w: &mut dyn Write) -> Result<()> {
    let label = |s: &Sample| format!("{}:{}:{}", s.source.chain, s.source.index, s.source.state);
    write!(w, "chain:index:state")?;
    for s in groups.iter().flatten() {
        write!(w, "\t{}", label(s))?;
    }
    writeln!(w)?;
    for s in groups.iter().flatten() {
        ctx.check()?;
        write!(w, "{}", label(s))?;
        for other in groups.iter().flatten() {
            let (a, b) = rf_sides(&s.splits, &other.splits);
            write!(w, "\t{}", a + b)?;
        }
        writeln!(w)?;
    }
    Ok(())
}
type Histogram = BTreeMap<usize, u64>;
struct Pairs<'a> {
    ctx: &'a Context,
    block: usize,
    total: u64,
    threads: usize,
    pool: Option<rayon::ThreadPool>,
}
impl Pairs<'_> {
    /// Parallelize disjoint row tiles. A tile only needs the lags
    /// intersecting its diagonal range and a sparse histogram.
    fn compare(
        &self,
        a: &[Sample],
        b: &[Sample],
        same: bool,
        done: &mut u64,
    ) -> Result<(Histogram, Vec<u128>)> {
        let mut hist = Histogram::new();
        let mut sums = if same { vec![0u128; a.len()] } else { vec![] };
        let block = self.block.min(a.len().max(b.len())).clamp(1, 4096);
        let width = block * self.threads.clamp(1, 1024);
        for first in (0..a.len()).step_by(width) {
            let end = (first + width).min(a.len());
            let rows: Vec<_> = (first..end).step_by(block).collect();
            let tile = |&i: &usize| -> Result<(Histogram, Vec<u128>)> {
                let mut local = Histogram::new();
                let mut lag = if same {
                    vec![0u128; a.len() - i]
                } else {
                    vec![]
                };
                let stop = (i + block).min(end);
                for j in ((if same { i } else { 0 })..b.len()).step_by(block) {
                    self.ctx.check()?;
                    for (x, s) in a.iter().enumerate().take(stop).skip(i) {
                        let start = if same { j.max(x + 1) } else { j };
                        for (y, t) in b.iter().enumerate().take(j + block).skip(start) {
                            let (l, r) = rf_sides(&s.splits, &t.splits);
                            let d = l + r;
                            *local.entry(d).or_default() += 1;
                            if same {
                                lag[y - x] += (d as u128).pow(2);
                            }
                        }
                    }
                }
                Ok((local, lag))
            };
            let results = if rows.len() > 1 {
                self.pool
                    .as_ref()
                    .unwrap()
                    .install(|| rows.par_iter().map(tile).collect::<Result<Vec<_>>>())?
            } else {
                vec![tile(&rows[0])?]
            };
            for (h, lag) in results {
                for (d, count) in h {
                    *hist.entry(d).or_default() += count;
                    *done += count;
                }
                for (s, x) in sums.iter_mut().zip(lag) {
                    *s += x;
                }
            }
            self.ctx
                .update("Exact rooted RF pairs", *done, Some(self.total))?;
        }
        Ok((hist, sums))
    }
}
