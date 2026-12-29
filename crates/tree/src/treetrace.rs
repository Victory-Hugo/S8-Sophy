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
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::sync::Arc;

struct Sample {
    source: Source,
    splits: Arc<[Id]>,
}
impl Sample {
    fn distance(&self, other: &Arc<[Id]>) -> (usize, usize) {
        if Arc::ptr_eq(&self.splits, other) {
            (0, 0)
        } else {
            rf_sides(&self.splits, other)
        }
    }
}
fn constant(g: &[Sample]) -> bool {
    g.iter()
        .skip(1)
        .all(|s| Arc::ptr_eq(&g[0].splits, &s.splits))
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
    distinct_rf_topologies: usize,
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
    let mut variants = HashSet::<Arc<[Id]>>::new();
    let mut first_size = None;
    let mut identical = true;
    plan.packed("Index rooted splits", false, |source, t| {
        let layout = cat.index(&t, true, false)?;
        let size = *first_size.get_or_insert(layout.ids.len());
        // Every indexed clade occurs once in an individual tree. Equal
        // cardinality and no new ID prove exact equality, including the
        // root ancestor (which the RF distance itself ignores).
        identical &= layout.ids.len() == size && cat.entries.len() == size;
        ensure!(
            !opt.fixed || identical,
            "--fixed-topology mismatch: different clade, resolution or sampled ancestor"
        );
        let splits = if identical && !groups[0].is_empty() {
            Arc::clone(&groups[0][0].splits)
        } else {
            let ids = layout.splits(cat.names.len());
            if let Some(seen) = variants.get(ids.as_slice()) {
                Arc::clone(seen)
            } else {
                bytes += 80 + ids.len() as u64 * 4;
                let key = Arc::<[Id]>::from(ids);
                variants.insert(Arc::clone(&key));
                key
            }
        };
        bytes += 96;
        ensure!(
            cat.bytes() + bytes <= req.memory_limit,
            "tree trace split index exceeds memory limit; need at least {} bytes",
            cat.bytes() + bytes
        );
        groups[source.chain - 1].push(Sample { source, splits });
        Ok(())
    })?;
    let distinct_rf_topologies = variants.len();
    drop(variants);
    opt.fixed = identical;
    if cat.names.len() > 4096 || cat.entries.iter().map(|c| c.size as u64).sum::<u64>() > 2_000_000
    {
        opt.compact = true;
    }
    let mut reference = None;
    let reference_splits = if let Some(file) = req.opt("reference") {
        Arc::from(
            cat.index(&single(file, ctx)?, false, false)?
                .splits(cat.names.len()),
        )
    } else {
        reference = Some(groups[0][0].source);
        groups[0][0].splits.clone()
    };
    let output_clades = req.format == Format::Json
        || req.opt("clade-report").is_some()
        || req.opt("tree-summary").is_some();
    let active_clades = cat
        .internal()
        .filter(|&id| {
            let c = &cat[id];
            output_clades && c.count > 0 && c.size < cat.names.len()
        })
        .count();
    let index_bytes = cat.bytes() + bytes;
    let base = index_bytes as u128
        + active_clades as u128 * (160 + 16 * groups.len() as u128)
        + 128 * plan.count as u128
        + 128 * (groups.len() as u128).pow(2);
    ensure!(
        base <= req.memory_limit as u128,
        "tree trace output and index require at least {base} bytes (limit {})",
        req.memory_limit
    );
    if !opt.compact {
        let expanded = cat
            .entries
            .iter()
            .map(|c| c.size as u128 * 16)
            .sum::<u128>();
        opt.compact = base + expanded > req.memory_limit as u128;
    }
    let n = plan.count as u128;
    let pairs = n * (n - 1) / 2;
    let total = u64::try_from(pairs)?;
    ctx.update("Exact rooted RF pairs", 0, Some(total))?;
    let mut chains = vec![];
    let mut between = vec![];
    let mut done = 0;
    let max_chain = groups.iter().map(Vec::len).max().unwrap();
    let threads = if groups.iter().all(|g| constant(g)) || opt.low_memory {
        1
    } else {
        // Each parallel diagonal reduction needs one vector of lag sums.
        let remaining = req.memory_limit.saturating_sub(base as u64);
        req.threads
            .min((remaining / 16 / max_chain as u64).max(1) as usize)
    };
    let pool = Pairs {
        ctx,
        block: opt.block,
        total,
        threads,
        pool: (threads > 1)
            .then(|| {
                rayon::ThreadPoolBuilder::new()
                    .start_handler(sophy_model::precision::start_worker)
                    .num_threads(threads)
                    .build()
            })
            .transpose()?,
    };
    for (i, g) in groups.iter().enumerate() {
        let (hist, sums) = pool.compare(g, g, true, &mut done)?;
        let fixed_distance = constant(g).then(|| g[0].distance(&reference_splits));
        let trace = g
            .iter()
            .map(|s| {
                let (left, right) = fixed_distance.unwrap_or_else(|| s.distance(&reference_splits));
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
    let mut clades = Vec::with_capacity(active_clades);
    if output_clades {
        let mut slots = vec![usize::MAX; cat.entries.len()];
        for id in cat.internal() {
            let item = &cat[id];
            if item.count == 0 || item.size == cat.names.len() {
                continue;
            }
            slots[id as usize] = clades.len();
            let ancestor = item.ancestor;
            clades.push(Frequency {
                id,
                clade: (!opt.compact).then(|| cat.labels(id)),
                sampled_ancestor: (ancestor != NONE).then(|| cat.names[ancestor as usize].as_str()),
                count: vec![0; groups.len()],
                frequency: vec![],
                max_difference: 0.,
            });
        }
        for (chain, samples) in groups.iter().enumerate() {
            let weight = if constant(samples) { samples.len() } else { 1 };
            for sample in samples.iter().step_by(weight) {
                ctx.check()?;
                for &id in sample.splits.iter() {
                    clades[slots[id as usize]].count[chain] += weight;
                }
            }
        }
        for clade in &mut clades {
            let frequency = clade
                .count
                .iter()
                .zip(&groups)
                .map(|(&k, c)| k as f64 / c.len() as f64)
                .collect::<Vec<_>>();
            clade.max_difference = frequency.iter().copied().fold(0., f64::max)
                - frequency.iter().copied().fold(1., f64::min);
            clade.frequency = frequency;
        }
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
        index_bytes,
        distinct_rf_topologies,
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
                for id in s.splits.iter() {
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
        ctx.atomic(path.as_ref(), |out| {
            write_clades(&cat, &report.clades, ctx, out)
        })?;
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

fn write_clades(
    cat: &Catalog,
    clades: &[Frequency<'_>],
    ctx: &Context,
    out: &mut dyn Write,
) -> Result<()> {
    writeln!(
        out,
        "clade_id\tclade\tchain\tcount\tfrequency\tmax_difference\tsampled_ancestor"
    )?;
    for f in clades {
        ctx.check()?;
        let label = if let Some(names) = &f.clade {
            serde_json::to_string(names)?
        } else {
            // Name leaves directly so the compact report is self-contained.
            // Numeric IDs refer to rows, including those sorted later by
            // max_difference. JSON strings can never alias numeric IDs.
            let children = cat[f.id]
                .children
                .iter()
                .map(|&id| {
                    if cat[id].leaf() {
                        serde_json::json!(&cat.names[id as usize])
                    } else {
                        serde_json::json!(id)
                    }
                })
                .collect::<Vec<_>>();
            serde_json::to_string(&serde_json::json!({"children":children}))?
        };
        let ancestor = serde_json::to_string(&f.sampled_ancestor)?;
        for (i, &p) in f.frequency.iter().enumerate() {
            writeln!(
                out,
                "{}\t{}\t{}\t{}\t{}\t{}\t{ancestor}",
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
            let (a, b) = s.distance(&other.splits);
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
        if constant(a) && (same || constant(b)) {
            // All within-chain lags are zero. A constant cross-chain
            // distance still occurs for every ordered pair of sources.
            let pairs = if same {
                a.len() as u128 * (a.len() - 1) as u128 / 2
            } else {
                a.len() as u128 * b.len() as u128
            };
            if pairs != 0 {
                let (l, r) = a[0].distance(&b[0].splits);
                hist.insert(l + r, u64::try_from(pairs)?);
                *done += pairs as u64;
            }
            self.ctx
                .update("Exact rooted RF pairs", *done, Some(self.total))?;
            return Ok((hist, sums));
        }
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
                            let (l, r) = s.distance(&t.splits);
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
