//! Per-chain selection precedes global numbering. A percentage incurs an
//! indexing pass, other burn-ins work online. Primary output is owned by
//! the caller, optional mapping output uses an independent atomic writer.
mod logs;
mod numbers;
mod options;
mod select;
mod trees;

use anyhow::{Context as _, Result, ensure};
pub use options::SPECS;
use options::{Kind, Options};
use select::{OutputClock, Report, Selection};
use sophy_model::{Burnin, Compat, Context, Format, Request, atomic};
use std::{io::Write, path::Path, time::SystemTime};

#[derive(PartialEq, Eq)]
struct Stamp {
    length: u64,
    modified: Option<SystemTime>,
    #[cfg(unix)]
    dev: u64,
    #[cfg(unix)]
    inode: u64,
}
fn stamp(p: &Path) -> Result<Stamp> {
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    let m = p.metadata()?;
    ensure!(m.is_file(), "expected a regular file");
    Ok(Stamp {
        length: m.len(),
        modified: m.modified().ok(),
        #[cfg(unix)]
        dev: m.dev(),
        #[cfg(unix)]
        inode: m.ino(),
    })
}

fn preview(w: &mut dyn Write, opt: &Options<'_>, reports: &[Report], total: usize) -> Result<()> {
    let name = if opt.kind == Kind::Log { "log" } else { "tree" };
    if opt.r.format == Format::Tsv {
        writeln!(
            w,
            "chain\tkind\tinput\tburned\tthinned\tretained\tfirst_state\tlast_state\tfirst_output\tlast_output\tsegments\tinterval_changes\twidth\twarnings"
        )?;
        let val = |s: Option<i128>| s.map(|v| v.to_string()).unwrap_or_default();
        for r in reports {
            writeln!(
                w,
                "{}\t{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.chain,
                r.input,
                r.burned,
                r.thinned,
                r.retained,
                val(r.first_state),
                val(r.last_state),
                val(r.first_output),
                val(r.last_output),
                r.segments,
                r.interval_changes,
                r.width,
                r.warnings.join(" | ")
            )?
        }
    } else {
        #[derive(serde::Serialize)]
        struct Preview<'a> {
            kind: &'a str,
            compat: Compat,
            total: usize,
            chains: &'a [Report],
        }
        serde_json::to_writer_pretty(
            &mut *w,
            &Preview {
                kind: name,
                compat: opt.r.compat,
                total,
                chains: reports,
            },
        )?;
        writeln!(w)?
    }
    Ok(())
}
fn merge(
    opt: &Options<'_>,
    ctx: &Context,
    w: &mut dyn Write,
    mut map: Option<&mut dyn Write>,
) -> Result<()> {
    let mut layout = logs::Layout::default();
    let mut labels = trees::Labels::default();
    let mut across = OutputClock::default();
    let mut reports = vec![];
    if let Some(stream) = map.as_mut() {
        writeln!(
            stream,
            "output\tchain\tindex\tstate\toutput_state\tsegment\tbyte\treason"
        )?;
    }
    let mut origins = vec![];
    for (i, path) in opt.paths.iter().enumerate() {
        origins.push(stamp(path).with_context(|| format!("input {}", i + 1))?);
    }
    for (i, path) in opt.paths.iter().enumerate() {
        let chain = i + 1;
        let process = || -> Result<Report> {
            ctx.update("indexing", i as u64, Some(opt.paths.len() as u64))?;
            let count = if matches!(opt.burn(chain),Burnin::Percent(p) if p>0) {
                Some(match opt.kind {
                    Kind::Log => logs::count(path, ctx, opt.r.memory_limit)?,
                    Kind::Tree => {
                        crate::newick::records(path, ctx, opt.r.memory_limit, |_, _| Ok(()))?
                    }
                })
            } else {
                None
            };
            ctx.update("combining", i as u64, Some(opt.paths.len() as u64))?;
            let mapping = map.as_mut().map(|m| &mut **m as &mut dyn Write);
            let mut sel = Selection::new(opt, &mut across, chain, count, mapping)?;
            if opt.r.compat == Compat::Beast2 && opt.interval.is_some() && opt.every.is_some() {
                sel.report.warnings.push("FX renumbering prevents includeEvery initialization; use --thin for actual record thinning".into())
            }
            match opt.kind {
                Kind::Log => logs::write(path, ctx, &mut sel, &mut layout, w)?,
                Kind::Tree => trees::write(path, ctx, &mut sel, &mut labels, w)?,
            }
            sel.finish()
        };
        let mut process = process;
        let report = process().with_context(|| format!("input chain {chain}"))?;
        if opt.preview {
            reports.push(report)
        }
    }
    for (i, (path, expected)) in opt.paths.iter().zip(origins).enumerate() {
        ensure!(
            stamp(path)? == expected,
            "input {} changed during merge",
            i + 1
        );
    }
    if opt.preview {
        preview(w, opt, &reports, across.total)?
    } else {
        ensure!(
            across.total > 0,
            "empty selection, check burn-in and thinning"
        );
        if opt.kind == Kind::Tree && !opt.lossless {
            writeln!(w, "End;")?
        }
    }
    ctx.check()?;
    w.flush()?;
    if let Some(stream) = map {
        stream.flush()?
    }
    Ok(())
}
pub fn run(r: &Request, ctx: &Context, w: &mut dyn Write) -> Result<()> {
    r.validate()?;
    ctx.check()?;
    let opt = Options::new(r)?;
    if let Some(path) = r.opt("mapping").or_else(|| r.opt("audit")) {
        atomic(path.as_ref(), |map| merge(&opt, ctx, w, Some(map)))
    } else {
        merge(&opt, ctx, w, None)
    }
}
