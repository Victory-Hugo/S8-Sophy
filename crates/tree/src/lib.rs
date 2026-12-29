//! Posterior topology diagnostics and rooted tree summaries.
mod clades;
pub mod frechet;
mod options;
mod selection;
mod topology;
mod treetrace;

use anyhow::{Result, ensure};
use clades::{Catalog, Lca, NONE};
pub use options::SPECS;
use options::{Settings, Topology};
use selection::Plan;
use sophy_model::{Action, Context, Format, Request};
use std::io::Write;

pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    c.check()?;
    if r.flag("services") {
        let listed = options::services(r)?;
        if r.format == Format::Json {
            serde_json::to_writer(w, &listed)?;
        } else {
            for (kind, name, class) in listed {
                writeln!(w, "{kind}\t{name}\t{class}")?;
            }
        }
        return Ok(());
    }
    let opt = Settings::read(r)?;
    let mut plan = Plan::new(r, c)?;
    if r.action == Action::Treetrace {
        return treetrace::run(&mut plan, &opt, w);
    }
    ensure!(
        r.action == Action::Annotate,
        "expected annotate or treetrace"
    );
    let keep_splits = matches!(opt.topology, Topology::Hipstr | Topology::Mrhipstr);
    let mut cat = Catalog::new(keep_splits, opt.sampled_ancestors, r.memory_limit);
    let target = topology::choose(&mut plan, &mut cat, &opt)?;
    let mut ca = vec![0.; cat.entries.len()];
    plan.visit("Calculate MRCA heights", |_, tree| {
        let layout = cat.map(&tree, false)?;
        ensure!(
            ca.len() == cat.entries.len(),
            "tree input changed during MRCA assignment"
        );
        let mapped = Lca::new(&layout).all_clades(&cat);
        for (i, &node) in mapped.iter().enumerate() {
            ca[i] += layout.heights[node];
        }
        Ok(())
    })?;
    let mut locations = vec![NONE; cat.entries.len()];
    for (i, &id) in target.layout.ids.iter().enumerate() {
        locations[id as usize] = i as u32;
    }
    let mut out = vec![];
    for id in cat.internal() {
        let item = &cat[id];
        let present = locations[id as usize] != NONE;
        out.push(serde_json::json!({"clade":cat.labels(id),"count":item.count,
            "support":item.supports(plan.count),"mean":item.mean(),"ca":ca[id as usize]/plan.count as f64,
            "on_mcc":present&&opt.topology==Topology::Mcc,"on_target":present}));
    }
    serde_json::to_writer_pretty(w, &out)?;
    Ok(())
}
