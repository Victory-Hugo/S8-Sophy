//! Posterior topology diagnostics and rooted tree summaries.
mod clades;
mod collect;
mod distribution;
mod export;
mod external;
pub mod frechet;
mod matching;
mod metrics;
mod options;
mod selection;
mod spool;
mod storage;
mod topology;
mod traits;
mod treetrace;
mod view;

use anyhow::{Result, ensure};
use clades::Catalog;
pub use options::SPECS;
use options::{Settings, Topology};
use selection::Plan;
use sophy_model::{Action, Context, Format, Request};
use std::io::Write;

fn validate_plugin_listing(r: &Request) -> Result<()> {
    ensure!(
        !r.flag("include-plugins") || r.flag("services"),
        "--include-plugins requires --services"
    );
    Ok(())
}

pub fn validate_options(r: &Request) -> Result<()> {
    validate_plugin_listing(r)?;
    // The allowlist is a separate input. Track it before parsing its contents.
    if !r.flag("services") && r.opt("version-file").is_none() {
        Settings::read(r)?;
    }
    Ok(())
}

pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    c.check()?;
    validate_plugin_listing(r)?;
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
    let mut opt = Settings::read(r)?;
    let mut plan = Plan::new(r, c)?;
    if r.action == Action::Treetrace {
        return treetrace::run(&mut plan, &mut opt, w);
    }
    ensure!(
        r.action == Action::Annotate,
        "expected annotate or treetrace"
    );
    let keep_splits = matches!(opt.topology, Topology::Hipstr | Topology::Mrhipstr);
    let mut cat = Catalog::new(keep_splits, opt.sampled_ancestors, r.memory_limit);
    let mut target = topology::choose(&mut plan, &mut cat, &mut opt)?;
    // A comb expands to quadratic output if each clade contains its leaf list.
    // Keep a self-contained, linear-size DAG including the tip dictionary.
    if cat.names.len() > 4096 || cat.entries.iter().map(|c| c.size as u64).sum::<u64>() > 2_000_000
    {
        opt.compact = true;
    }
    let comparison = if let Some(path) = r.opt("reference") {
        let layout = cat.map(&selection::single(path, c)?, false)?;
        let mut reference = layout
            .ids
            .into_iter()
            .filter(|&k| !cat[k].leaf())
            .collect::<Vec<_>>();
        let mut chosen = target
            .layout
            .ids
            .iter()
            .copied()
            .filter(|&k| !cat[k].leaf())
            .collect::<Vec<_>>();
        reference.sort_unstable();
        chosen.sort_unstable();
        let (missing, _) = frechet::rf_sides(&chosen, &reference);
        Some(export::Comparison {
            common: chosen.len() - missing,
            target: chosen.len(),
            reference: reference.len(),
        })
    } else {
        None
    };
    let annotations = collect::collect(&mut plan, &mut cat, &mut target, &opt)?;
    if let Some(path) = r.opt("metrics") {
        metrics::export(&mut plan, &mut cat, &target, path)?;
    }
    export::Export {
        plan: &plan,
        cat: &cat,
        target: &target,
        annotations: &annotations,
        opt: &opt,
        comparison,
    }
    .write(w)
}
