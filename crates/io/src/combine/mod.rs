//! Per-chain selection precedes global numbering. A percentage incurs an
//! indexing pass, other burn-ins work online. Primary output is owned by
//! the caller, optional mapping output uses an independent atomic writer.
mod index;
mod logs;
mod numbers;
mod options;
mod select;
mod trees;

use anyhow::{Context as _, Result, ensure};
use options::{Kind, Options};
pub use options::{SPECS, expand as combine_inputs, first_combine_input};
use select::{OutputClock, Report, Selection};
use sophy_model::{Burnin, Compat, Context, Format, Request};
use std::{io::Write, path::Path, time::SystemTime};

pub fn validate_options(r: &Request) -> Result<()> {
    Options::parameters(r).map(|_| ())
}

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
            "chain\tkind\tinput\tburned\tthinned\tretained\tfirst_state\tlast_state\tfirst_output\tlast_output\tsegments\tinterval_changes\twidth\twarnings\tsource_width\torder\tdelphy_columns"
        )?;
        let val = |s: Option<i128>| s.map(|v| v.to_string()).unwrap_or_default();
        for r in reports {
            write!(
                w,
                "{}\t{name}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t",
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
                r.warnings.join(" | "),
                r.source_width,
            )?;
            serde_json::to_writer(&mut *w, &r.order)?;
            w.write_all(b"\t")?;
            serde_json::to_writer(&mut *w, &r.delphy_columns)?;
            writeln!(w)?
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
/// Counters are shared across input files and touched by the coordinator
/// only. Never add an indexing pass just to obtain a total.
struct Meter<'a> {
    ctx: &'a Context,
    stage: &'static str,
    period: u64,
    done: u64,
    total: Option<u64>,
}
impl<'a> Meter<'a> {
    fn new(ctx: &'a Context, stage: &'static str, kind: Kind, total: Option<u64>) -> Self {
        Self {
            ctx,
            stage,
            period: match kind {
                Kind::Log => 8192,
                Kind::Tree => 64,
            },
            done: 0,
            total,
        }
    }
    #[inline]
    fn record(&mut self) -> Result<()> {
        self.done += 1;
        if self.done.is_multiple_of(self.period) {
            self.ctx.update(self.stage, self.done, self.total)?
        }
        Ok(())
    }
    fn finish(&self) -> Result<()> {
        self.ctx.update(self.stage, self.done, Some(self.done))
    }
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
    let mut counts = vec![None; opt.paths.len()];
    let mut indexing = Meter::new(ctx, "index records", opt.kind, None);
    let indexed = index::parallel(opt, ctx, &mut counts, &mut indexing)?;
    for (i, path) in opt.paths.iter().enumerate() {
        if counts[i].is_none() && matches!(opt.burn(i+1),Burnin::Percent(p) if p>0) {
            let count = match opt.kind {
                Kind::Log => logs::count(path, ctx, opt.r.memory_limit, &mut indexing, 0),
                Kind::Tree => {
                    crate::newick::records(path, ctx, opt.r.memory_limit, |_, _| indexing.record())
                }
            };
            counts[i] = Some(count.with_context(|| format!("indexing input chain {}", i + 1))?);
        }
    }
    if indexing.done > 0 {
        indexing.finish()?
    }
    let total = counts.iter().all(Option::is_some).then_some(indexing.done);
    let mut combining = Meter::new(ctx, "combine records", opt.kind, total);
    for (i, path) in opt.paths.iter().enumerate() {
        let chain = i + 1;
        let count = counts[i];
        let mut process = || -> Result<Report> {
            let mapping = map.as_mut().map(|m| &mut **m as &mut dyn Write);
            let mut sel = Selection::new(opt, &mut across, chain, count, mapping)?;
            if opt.r.compat == Compat::Beast2
                && opt.r.opt("particles").is_some()
                && opt.r.opt("particle-dir").is_none()
            {
                sel.report.warnings.push(
                    "BEAST.app ignores the particle count without a particle directory".into(),
                )
            }
            if opt.r.flag("fx-gui-renumber") {
                sel.report.warnings.push("The BEAST.app GUI checkbox does not set the interval to one. Use --renumber to request unit numbering.".into())
            }
            if opt.r.compat == Compat::Beast2 && opt.interval.is_some() && opt.every.is_some() {
                sel.report.warnings.push("FX renumbering prevents includeEvery initialization; use --thin for actual record thinning".into())
            }
            let plan = indexed.get(i).and_then(Option::as_ref);
            if count.is_some() {
                ensure!(
                    stamp(path)? == origins[i],
                    "input {chain} changed between passes"
                );
            }
            match opt.kind {
                Kind::Log => {
                    let width = match plan {
                        Some(index::Plan::Numeric(width)) => Some(*width),
                        _ => None,
                    };
                    logs::write(path, ctx, &mut sel, &mut layout, w, &mut combining, width)?
                }
                Kind::Tree => {
                    if let Some(index::Plan::Tree(plan)) = plan
                        && plan.compatible(&labels)
                    {
                        plan.write(path, ctx, &mut sel, &mut labels, w, &mut combining)?
                    } else {
                        trees::write(path, ctx, &mut sel, &mut labels, w, &mut combining)?
                    }
                }
            }
            sel.finish()
        };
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
    combining.finish()
}
pub fn run(r: &Request, ctx: &Context, w: &mut dyn Write) -> Result<()> {
    r.validate()?;
    ctx.check()?;
    let opt = Options::new(r)?;
    if let Some(path) = r.opt("mapping").or_else(|| r.opt("audit")) {
        ctx.atomic(path.as_ref(), |map| merge(&opt, ctx, w, Some(map)))
    } else {
        merge(&opt, ctx, w, None)
    }
}
