//! Serialization is deliberately separate from numerical estimates.
use crate::data::Frame;
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;
use sophy_model::{Burnin, Compat, Context, Format, Request};
use std::io::Write;

pub(crate) fn quote(v: &str) -> String {
    if v.contains(['\t', '\r', '\n', '"']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.into()
    }
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => "NA".into(),
        Value::String(s) => quote(s),
        _ => quote(&v.to_string()),
    }
}

fn field<'a>(v: &'a Value, name: &str) -> &'a Value {
    name.split('.').fold(v, |v, key| &v[key])
}

fn tsv(r: &Request, rows: &[Value], w: &mut dyn Write) -> Result<()> {
    let fields=r.opt("fields").unwrap_or("chain,file,column,kind,compat,raw,removed,retained,count,missing,first_state,last_state,step_states,mean,mcse,sd,variance,median,min,max,q1,q3,cpd95,hpd50,hpd95,geometric_mean,act,ess,last_lag,cutoff,constant,mode,mode_frequency,mode_probability,unique,credible95,complement95,ess_sum,diagnostics.rhat_rank,diagnostics.rhat_folded,diagnostics.rhat,diagnostics.ess_bulk,diagnostics.ess_tail,diagnostics.mcse_mean,diagnostics.reason,ess_per_hour,runtime_source,marginal.aicm,marginal.bootstrap_se,warnings");
    let names: Vec<_> = fields.split(',').collect();
    if r.opt("fields").is_some() {
        for name in &names {
            ensure!(
                rows.iter()
                    .any(|v| name.split('.').try_fold(v, |a, k| a.get(k)).is_some()),
                "no such output field: {name}"
            );
        }
    }
    writeln!(w, "{}", names.join("\t"))?;
    for row in rows {
        for (i, &name) in names.iter().enumerate() {
            if i > 0 {
                w.write_all(b"\t")?
            }
            write!(w, "{}", cell(field(row, name)))?;
        }
        writeln!(w)?;
    }
    Ok(())
}

fn plain(v: &Value) -> String {
    let Some(v) = v.as_f64() else {
        return "NaN".into();
    };
    if v != 0. && !(1e-3..1e7).contains(&v.abs()) {
        let s = format!("{v:E}");
        let (m, e) = s.split_once('E').unwrap();
        format!("{m}{}E{e}", if m.contains('.') { "" } else { ".0" })
    } else {
        format!("{v:?}")
    }
}

fn trim(v: &str) -> &str {
    v.trim_end_matches('0').trim_end_matches('.')
}

fn x_number(v: &Value) -> String {
    let Some(x) = v.as_f64() else {
        return "NaN".into();
    };
    if x > 0. && !(0.01..1e5).contains(&x) {
        let s = format!("{x:.4E}");
        let (m, e) = s.split_once('E').unwrap();
        format!("{}E{e}", trim(m))
    } else {
        trim(&format!("{x:.4}")).to_owned()
    }
}

fn fx_number(v: &Value) -> String {
    let Some(x) = v.as_f64() else {
        return "NaN     ".into();
    };
    let num = if x.abs() > 1e-4 || x == 0. {
        trim(&format!("{x:.6}")).chars().take(8).collect()
    } else {
        let s = format!("{x:.2E}");
        let (m, e) = s.split_once('E').unwrap();
        let mantissa: String = trim(m).chars().take(7 - e.len()).collect();
        format!("{mantissa}E{e}")
    };
    format!("{num:<8}")
}

fn x_full(r: &Request, f: &Frame, rows: &[Value], w: &mut dyn Write) -> Result<()> {
    let burn = match f.burn {
        Burnin::States(k) => k,
        _ => f
            .step
            .checked_mul(f.burn_count as i128)
            .context("burn-in overflow")?,
    };
    writeln!(w, "burnIn   <= {burn},   maxState  = {}", f.raw_last)?;
    writeln!(
        w,
        "statistic\tmean\tstdErr\tmedian\thpdLower\thpdUpper\tESS\t50hpdLower\t50hpdUpper"
    )?;
    let mut warned = false;
    for v in rows {
        let warn = v["ess"].as_f64().is_some_and(|e| e < 100.);
        warned |= warn;
        write!(w, "{}", cell(&v["column"]))?;
        for x in [
            &v["mean"],
            &v["sd"],
            &v["median"],
            &v["hpd95"][0],
            &v["hpd95"][1],
            &v["ess"],
            &v["hpd50"][0],
            &v["hpd50"][1],
        ] {
            write!(w, "\t{}", x_number(x))?;
        }
        writeln!(w, "\t{}", if warn { "*" } else { "" })?;
    }
    writeln!(w)?;
    if warned {
        writeln!(
            w,
            " * WARNING: The results of this MCMC analysis may be invalid as "
        )?;
        writeln!(
            w,
            "            one or more statistics had very low effective sample sizes (ESS)"
        )?
    }
    if let Some(name) = r.opt("marginal") {
        let m = &rows
            .iter()
            .find(|row| {
                row["source_column"]
                    .as_str()
                    .or_else(|| row["column"].as_str())
                    == Some(name)
            })
            .context("missing marginal column")?["marginal"];
        writeln!(
            w,
            "\nAICM from {name} = {:.4} +/- {:.4} burnin={burn} replicates=1000",
            m["aicm"].as_f64().context("missing AICM")?,
            m["bootstrap_se"]
                .as_f64()
                .context("missing bootstrap error")?
        )?;
    }
    Ok(())
}

fn x_short(r: &Request, f: &Frame, rows: &[Value], w: &mut dyn Write) -> Result<()> {
    if f.chain == 1 {
        write!(w, "file\t")?;
        for c in &f.columns {
            write!(w, "{}\t", quote(&c.name))?;
            if r.flag("std-err") {
                write!(w, "{} stdErr\t", c.name)?
            }
            if r.flag("hpd") {
                write!(w, "{} hpdLower\t{} hpdUpper\t", c.name, c.name)?
            }
            if r.flag("ess") {
                write!(w, "{} ESS\t", c.name)?
            }
        }
        write!(w, "minESS\t")?;
        if r.opt("marginal").is_some() {
            write!(w, "marginal likelihood\tstdErr\t")?
        }
        writeln!(w, "chainLength")?;
    }
    write!(w, "{}\t", quote(&f.path.canonicalize()?.to_string_lossy()))?;
    let mut min = f64::MAX;
    for v in rows {
        write!(w, "{}\t", plain(&v["mean"]))?;
        if r.flag("std-err") {
            write!(w, "{}\t", plain(&v["mcse"]))?
        }
        if r.flag("hpd") {
            write!(w, "{}\t{}\t", plain(&v["hpd95"][0]), plain(&v["hpd95"][1]))?
        }
        if r.flag("ess") {
            write!(w, "{}\t", plain(&v["ess"]))?
        }
        if let Some(x) = v["ess"].as_f64() {
            min = min.min(x)
        }
    }
    write!(w, "{}\t", plain(&min.into()))?;
    if let Some(name) = r.opt("marginal") {
        let m = &rows
            .iter()
            .find(|v| v["source_column"].as_str().or_else(|| v["column"].as_str()) == Some(name))
            .context("missing marginal column")?["marginal"];
        write!(w, "{}\t{}\t", plain(&m["aicm"]), plain(&m["bootstrap_se"]))?;
    }
    writeln!(w, "{}", f.raw_last)?;
    Ok(())
}

const FX: &[&str] = &[
    "mean",
    "stderr",
    "stddev",
    "median",
    "95%HPDlo",
    "95%HPDup",
    "ACT",
    "ESS",
    "geometric-mean",
];
fn fx_values(v: &Value) -> [&Value; 9] {
    [
        &v["mean"],
        &v["mcse"],
        &v["sd"],
        &v["median"],
        &v["hpd95"][0],
        &v["hpd95"][1],
        &v["act"],
        &v["ess"],
        &v["geometric_mean"],
    ]
}

fn fx(r: &Request, f: &Frame, rows: &[Value], w: &mut dyn Write) -> Result<()> {
    if r.flag("oneline") {
        if f.chain == 1 {
            write!(w, "sample\tfilename")?;
            for c in &f.columns {
                for field in FX {
                    write!(w, "\t{}.{field}", c.name)?
                }
            }
            writeln!(w, "\t")?;
        }
        write!(w, "{}\t{}\t", f.chain - 1, quote(&f.path.to_string_lossy()))?;
        for row in rows {
            for x in fx_values(row) {
                let s = if x.is_null()
                    && matches!(row["kind"].as_str(), Some("categorical" | "boolean"))
                {
                    "null".into()
                } else {
                    plain(x)
                };
                write!(w, "{s}\t")?;
            }
        }
        writeln!(w)?;
    } else {
        let width = f
            .columns
            .iter()
            .map(|c| c.name.chars().count())
            .max()
            .unwrap_or(0)
            .max(4);
        write!(w, "{:<width$} ", "item")?;
        if let Some(p) = r.opt("prefix") {
            let count = p.split_whitespace().count();
            if count < 2 {
                write!(w, "prefix ")?
            } else {
                for i in 0..count {
                    write!(w, "prefix{i} ")?
                }
            }
        }
        for field in FX {
            write!(w, "{field:<8} ")?
        }
        writeln!(w)?;
        for (v, c) in rows.iter().zip(&f.columns) {
            if c.categorical() {
                continue;
            }
            write!(w, "{:<width$} ", c.name)?;
            if let Some(p) = r.opt("prefix") {
                write!(w, "{p} ")?
            }
            let vals = fx_values(v).map(fx_number);
            writeln!(w, "{}", vals.join(" "))?;
        }
    }
    Ok(())
}

pub(crate) fn write(
    r: &Request,
    frames: &[Frame],
    rows: &[Value],
    w: &mut dyn Write,
) -> Result<()> {
    if r.format == Format::Json {
        serde_json::to_writer_pretty(&mut *w, rows)?;
        writeln!(w)?;
    } else if r.format == Format::Tsv && !r.flag("short") && !r.flag("oneline") {
        tsv(r, rows, w)?;
    } else {
        let mut start = 0;
        for f in frames {
            let batch = &rows[start..start + f.columns.len()];
            if r.flag("short") {
                x_short(r, f, batch, w)?
            } else if r.flag("oneline") || r.compat == Compat::Beast2 {
                fx(r, f, batch, w)?
            } else if r.compat == Compat::Beastx {
                x_full(r, f, batch, w)?
            } else {
                tsv(r, rows, w)?;
                break;
            }
            start += f.columns.len();
        }
    }
    Ok(())
}

pub(crate) fn traces(r: &Request, ctx: &Context, frames: &[Frame]) -> Result<()> {
    for (key, all) in [("raw-trace", true), ("selected-trace", false)] {
        if let Some(path) = r.opt(key) {
            ctx.atomic(path.as_ref(), |w| {
                for f in frames {
                    if f.chain == 1 {
                        write!(w, "chain\tindex\tstate")?;
                        for c in &f.columns {
                            write!(w, "\t{}", quote(&c.name))?
                        }
                        writeln!(w)?;
                    }
                    let mut idx = f.start;
                    crate::data::visit(&f.path, ctx, r.memory_limit, |_, source| {
                        if source.index >= f.raw_count {
                            return Ok(());
                        }
                        let keep = f.indices.get(idx) == Some(&source.index);
                        if keep {
                            ensure!(
                                f.states[idx] == source.state,
                                "input changed while exporting selected rows"
                            );
                            idx += 1;
                        }
                        if all || keep {
                            write!(w, "{}\t{}\t{}", f.chain, source.index, source.values[0])?;
                            for c in &f.columns {
                                write!(
                                    w,
                                    "\t{}",
                                    quote(if c.absent() {
                                        "NA"
                                    } else {
                                        source.values[c.index]
                                    })
                                )?
                            }
                            writeln!(w)?;
                        }
                        Ok(())
                    })?;
                    ensure!(idx == f.indices.len(), "input shortened while exporting");
                }
                Ok(())
            })?;
        }
    }
    Ok(())
}
