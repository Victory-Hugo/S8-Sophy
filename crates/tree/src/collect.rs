//! Bounded exact posterior attribute reductions. A batch contains whole target
//! clades, including all their draws. Under memory pressure a single stream
//! of posterior trees supplies all exact draw partitions.
use crate::clades::{Catalog, Id, Lca, NONE};
use crate::matching::Matcher;
use crate::options::{Heights, Settings};
use crate::selection::Plan;
use crate::spool::{Reader, Sample, Spool};
use crate::storage::{Builder, Summaries};
use crate::topology::Target;
use crate::traits::{Observations, Schema};
use anyhow::{Result, ensure};
use rayon::prelude::*;
use sophy_model::{Compat, Format};
use std::collections::BTreeMap;
use std::ops::Range;

pub(crate) struct Annotations {
    pub values: Summaries,
    pub warnings: BTreeMap<usize, Vec<String>>,
    pub peak: u64,
    pub positions: Vec<Id>,
    pub common: Option<Vec<f64>>,
    pub negative: Vec<usize>,
    pub batches: usize,
    pub max_batch_bytes: u64,
}
impl Annotations {
    pub fn at(&self, id: Id) -> Option<usize> {
        let i = self.positions[id as usize];
        (i != NONE).then_some(i as usize)
    }
}

pub(crate) struct Batch {
    pub nodes: Range<usize>,
    estimated: u64,
}
fn batches(plan: &Plan<'_>, cat: &Catalog, target: &Target, opt: &Settings) -> Result<Vec<Batch>> {
    let available = plan.req.memory_limit;
    let overhead = cat.bytes() + available / 3 + target.layout.ids.len() as u64 * 384;
    ensure!(
        overhead < available,
        "tree summary index and output require at least {overhead} bytes (limit {available})"
    );
    let mut budget = available - overhead;
    if opt.low_memory {
        budget = budget.min(192 << 20);
    }
    let mut groups = Vec::new();
    let mut start = 0;
    let mut bytes = 0;
    for (k, &id) in target.layout.ids.iter().enumerate() {
        let count = if opt.external {
            plan.count
        } else {
            cat[id].count
        } as u64;
        let mut estimate = 1152 + count * if opt.compat == Compat::Beastx { 24 } else { 32 };
        if opt.heights == Heights::Ca && !opt.fixed {
            estimate += plan.count as u64 * 8;
        }
        if opt.kde {
            estimate = estimate.saturating_add((opt.kde_steps as u64).saturating_mul(128));
        }
        ensure!(
            estimate <= available - overhead,
            "one exact node reduction needs {estimate} bytes beyond the tree index; increase --memory-limit"
        );
        if k != start
            && (bytes + estimate > budget || opt.low_memory && k == target.layout.ids.len() / 2)
        {
            groups.push(Batch {
                nodes: start..k,
                estimated: bytes,
            });
            start = k;
            bytes = 0;
        }
        bytes += estimate;
    }
    groups.push(Batch {
        nodes: start..target.layout.ids.len(),
        estimated: bytes,
    });
    Ok(groups)
}
pub(crate) fn collect(
    plan: &mut Plan<'_>,
    cat: &mut Catalog,
    target: &mut Target,
    opt: &Settings,
) -> Result<Annotations> {
    let n = plan.count;
    let node_count = target.tree.nodes.len();
    let mut positions = vec![NONE; cat.entries.len()];
    for (i, &id) in target.layout.ids.iter().enumerate() {
        positions[id as usize] = i as Id;
    }
    let temp = sophy_model::TempBudget::new(plan.req)?;
    let mut values = Builder::new(plan.req, node_count, &temp)?;
    let mut warnings = BTreeMap::<usize, Vec<String>>::new();
    let native = values.native;
    let pool = (plan.req.threads > 1 && node_count > 16)
        .then(|| {
            rayon::ThreadPoolBuilder::new()
                .num_threads(plan.req.threads)
                .build()
        })
        .transpose()?;
    let need_ca = opt.heights == Heights::Ca && !opt.fixed;
    let report_all = !opt.compact
        && !opt.fixed
        && (plan.req.format != Format::Native || plan.req.opt("clade-report").is_some());
    let matcher = Matcher::new(cat, target, opt.sampled_ancestors);
    let mut common = report_all.then(|| vec![0.; cat.entries.len()]);
    let partitions = batches(plan, cat, target, opt)?;
    let max_batch_bytes = partitions.iter().map(|b| b.estimated).max().unwrap_or(0);
    let mut schema = None;
    let allocate = |batch: &Batch, cat: &Catalog, target: &Target, unknown: bool| {
        batch
            .nodes
            .clone()
            .map(|i| {
                let item = &cat[target.layout.ids[i]];
                Observations::new(if unknown { n } else { item.count }, n, item.leaf(), opt)
            })
            .collect::<Vec<_>>()
    };
    let mut spool = if partitions.len() > 1 {
        Some(Spool::new(plan, cat, target, opt, &partitions, &temp)?)
    } else {
        None
    };
    let mut direct = spool
        .is_none()
        .then(|| allocate(&partitions[0], cat, target, opt.external));
    let mut mapped = vec![usize::MAX; node_count];
    let mut ca = need_ca.then(|| vec![0.; node_count]);
    plan.packed("Collect target clade attributes", true, |_, tree| {
        let layout = matcher.map(cat, target, &tree, opt.fixed)?;
        if opt.sampled_ancestors && need_ca {
            let ancestor = tree
                .nodes
                .iter()
                .enumerate()
                .any(|(i, v)| tree.children(i).is_empty() && v.length.abs() < 1e-16);
            ensure!(
                !ancestor,
                "FX common ancestor heights exclude sampled ancestors; choose --no-sa or other heights"
            );
        }
        if schema.is_none() {
            schema = Some(Schema::first(&tree)?);
        }
        let schema = schema.as_ref().unwrap();
        if spool.is_some() {
            mapped.fill(usize::MAX);
        }
        for (i, &id) in layout.ids.iter().enumerate() {
            if id == NONE {
                continue;
            }
            let k = positions[id as usize] as usize;
            if spool.is_some() {
                mapped[k] = i;
            }
            if opt.fixed || opt.external {
                let item = &mut cat.entries[id as usize];
                item.count += usize::from(opt.external);
                item.total_height += layout.heights[i];
            }
            if let Some(draws) = &mut direct {
                draws[k].observe(
                    tree.node_attrs(i),
                    tree.edge_attrs(i),
                    layout.heights[i],
                    layout.branch(i),
                    schema,
                    opt,
                )?;
            }
        }
        if need_ca || report_all {
            let lca = Lca::new(&layout);
            if let Some(sums) = &mut common {
                let m = lca.all_clades(cat);
                for (s, &i) in sums.iter_mut().zip(&m) {
                    *s += layout.heights[i];
                }
                if let Some(ca) = &mut ca {
                    for (y, &id) in ca.iter_mut().zip(&target.layout.ids) {
                        *y = layout.heights[m[id as usize]];
                    }
                }
            } else if let Some(ca) = &mut ca {
                for (y, i) in ca.iter_mut().zip(lca.embed(&target.tree, &target.layout)) {
                    *y = layout.heights[i];
                }
            }
            if let (Some(draws), Some(ca)) = (&mut direct, &ca) {
                for (draw, &h) in draws.iter_mut().zip(ca) {
                    draw.observe_ca(h);
                }
            }
        }
        if let Some(spool) = &mut spool {
            spool.append(
                &Sample {
                    tree: &tree,
                    layout: &layout,
                    mapped: &mapped,
                    ca: ca.as_deref(),
                },
                target,
                opt,
            )?;
        }
        Ok(())
    })?;
    if let Some(spool) = &mut spool {
        spool.seal()?;
    }
    drop(matcher);
    drop(mapped);
    drop(ca);
    let schema = schema.as_ref().unwrap();
    for (pass, batch) in partitions.iter().enumerate() {
        let start = batch.nodes.start;
        let draws = if let Some(spool) = &mut spool {
            let mut draws = allocate(batch, cat, target, false);
            let reader = Reader {
                target,
                opt,
                schema,
                ctx: plan.ctx,
                n,
            };
            spool.read(pass, &reader, &mut draws)?;
            draws
        } else {
            direct.take().unwrap()
        };
        plan.ctx.update(
            "Sort exact node samples",
            start as u64,
            Some(node_count as u64),
        )?;
        // Keep at most a small window of completed maps live. Rayon returns
        // results in index order, independent of worker scheduling.
        let mut pending = draws.into_iter().enumerate();
        loop {
            let chunk = pending.by_ref().take(1024).collect::<Vec<_>>();
            if chunk.is_empty() {
                break;
            }
            let reduce = |(j, mut v): (usize, Observations)| -> Result<_> {
                plan.ctx.check()?;
                let i = j + start;
                let leaf = target.tree.nodes[i].children.is_empty();
                v.verify_count(cat[target.layout.ids[i]].count, leaf, opt)?;
                let (height, summary) = v.finish(
                    target.layout.heights[i],
                    leaf,
                    i + 1 == node_count,
                    schema,
                    opt,
                )?;
                let bytes = if native {
                    crate::export::native_bytes(&summary, i + 1 == node_count, opt.compat)?
                } else {
                    serde_json::to_vec(&summary)?
                };
                Ok((i, height, bytes, summary.warnings))
            };
            let summaries = if let Some(pool) = &pool {
                pool.install(|| {
                    chunk
                        .into_par_iter()
                        .map(reduce)
                        .collect::<Result<Vec<_>>>()
                })?
            } else {
                chunk.into_iter().map(reduce).collect::<Result<Vec<_>>>()?
            };
            for (i, height, bytes, notes) in summaries {
                target.layout.heights[i] = height;
                values.push(bytes)?;
                if !notes.is_empty() {
                    warnings.insert(i, notes);
                }
            }
        }
    }
    if let Some(spool) = spool {
        spool.close()?;
    }
    if let Some(sums) = &mut common {
        for s in sums {
            *s /= n as f64;
        }
    }
    for (i, &id) in target.layout.ids.iter().enumerate() {
        let sa = cat[id].ancestor;
        if sa != NONE && opt.heights != Heights::Keep {
            target.layout.heights[target.layout.tips[sa as usize]] = target.layout.heights[i];
        }
    }
    let mut negative = vec![];
    for (i, node) in target.tree.nodes.iter_mut().enumerate() {
        node.length = target.layout.branch(i);
        if node.length < 0. {
            negative.push(i);
            warnings
                .entry(i)
                .or_default()
                .push("negative branch after height assignment".into());
        }
    }
    plan.ctx.update(
        "Sort exact node samples",
        node_count as u64,
        Some(node_count as u64),
    )?;
    Ok(Annotations {
        values: values.finish()?,
        warnings,
        peak: temp.peak(),
        positions,
        common,
        negative,
        batches: partitions.len(),
        max_batch_bytes,
    })
}
