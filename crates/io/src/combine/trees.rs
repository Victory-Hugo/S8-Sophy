pub(super) mod index;
use super::{
    numbers::formatted,
    options::Options,
    select::{Position, Selection},
};
use crate::{
    log::Clock,
    newick::{Decoder, Record, Taxa, Token, decode},
};
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Compat, Context, InputFormat, reader};
use std::{
    collections::HashMap,
    io::{BufRead, Read, Write},
    path::Path,
};

fn quote(s: &str) -> String {
    if s.bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        s.to_owned()
    } else {
        format!("'{}'", s.replace('\'', "''"))
    }
}
#[derive(Default)]
pub(super) struct Labels {
    ids: HashMap<String, usize>,
    codes: Vec<String>,
}
impl Labels {
    fn header(
        &mut self,
        path: &Path,
        offset: u64,
        (names, direct): (&[String], bool),
        opt: &Options<'_>,
        w: &mut dyn Write,
    ) -> Result<()> {
        self.ids = names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();
        self.codes = (1..=names.len()).map(|i| i.to_string()).collect();
        if opt.lossless || opt.preview {
            return Ok(());
        }
        if direct && offset != 0 && !(opt.r.compat == Compat::Beastx && (opt.decimal || opt.strip))
        {
            let mut source = reader(path)?;
            let prefix = source.fill_buf()?;
            let prefix = prefix
                .strip_prefix(&[0xef, 0xbb, 0xbf])
                .unwrap_or(prefix)
                .trim_ascii_start();
            if prefix
                .get(..6)
                .is_some_and(|v| v.eq_ignore_ascii_case(b"#nexus"))
            {
                let mut limited = source.take(offset);
                let len = std::io::copy(&mut limited, w)?;
                ensure!(len == offset, "tree header changed during merge");
                writeln!(w)?;
                if opt.r.compat == Compat::Beast2 {
                    writeln!(w)?
                }
                return Ok(());
            }
        }
        writeln!(
            w,
            "#NEXUS\n\nBegin taxa;\n\tDimensions ntax={};\n\tTaxlabels",
            names.len()
        )?;
        for name in names {
            writeln!(w, "\t\t{}", quote(name))?
        }
        writeln!(w, "\t\t;\nEnd;\n\nBegin trees;\n\tTranslate")?;
        for (i, name) in names.iter().enumerate() {
            let separator = if i + 1 == names.len() { "" } else { "," };
            writeln!(w, "\t\t{} {}{separator}", i + 1, quote(name))?
        }
        writeln!(w, "\t\t;")?;
        Ok(())
    }
    fn indices(&self, taxa: &Taxa) -> Result<Vec<usize>> {
        ensure!(self.ids.len() == taxa.names.len(), "different leaf counts");
        taxa.names
            .iter()
            .map(|n| {
                self.ids
                    .get(n)
                    .copied()
                    .context("incompatible taxa in tree files")
            })
            .collect()
    }
}
type Span = (usize, usize, Token);
fn emit(
    w: &mut dyn Write,
    rec: Record<'_>,
    state: i128,
    edits: &[Span],
    codes: &[String],
    order: &[usize],
    opt: &Options<'_>,
) -> Result<()> {
    let x = opt.r.compat == Compat::Beastx;
    if rec.after_id > rec.head && !opt.strip {
        let comments = rec.raw[..rec.head].trim();
        if !comments.is_empty() {
            writeln!(w, "{comments}")?
        }
    }
    write!(w, "tree STATE_{state}")?;
    let mut cursor = if rec.after_id == rec.head || opt.strip && !x {
        write!(w, " = ")?;
        rec.body
    } else {
        rec.after_id
    };
    for &(start, end, token) in edits {
        let replacement;
        let value = match token {
            Token::Leaf(id) => {
                let code = &codes[order[id]];
                if *code == rec.raw[start..end] {
                    continue;
                }
                code.as_str()
            }
            Token::Comment => {
                if !opt.strip || rec.raw[start..end].eq_ignore_ascii_case("[&R]") {
                    continue;
                }
                ""
            }
            Token::Length(v) => {
                let scaled = if x { v } else { v * opt.scale.unwrap_or(1.) };
                ensure!(scaled.is_finite(), "branch scaling overflow");
                replacement = if x {
                    formatted(scaled, opt.decimal)
                } else {
                    scaled.to_string()
                };
                replacement.as_str()
            }
        };
        w.write_all(&rec.raw.as_bytes()[cursor..start])?;
        w.write_all(value.as_bytes())?;
        cursor = end;
    }
    w.write_all(&rec.raw.as_bytes()[cursor..])?;
    writeln!(w)?;
    Ok(())
}

pub(super) fn write(
    path: &Path,
    ctx: &Context,
    sel: &mut Selection<'_, '_>,
    labels: &mut Labels,
    w: &mut dyn Write,
    meter: &mut super::Meter<'_>,
) -> Result<()> {
    let opt = sel.opt;
    let mut decoder = Decoder::with_limit(opt.r.memory_limit);
    let mut input = reader(path)?;
    let first = input.fill_buf()?;
    let delphy = opt.r.input_format == InputFormat::Delphy
        || (opt.r.input_format == InputFormat::Auto
            && first[..first.len().min(1024)]
                .windows(6)
                .any(|w| w.eq_ignore_ascii_case(b"delphy")));
    let mut clock = Clock::default();
    let mut order = vec![];
    let mut edits = Vec::new();
    let fx = opt.r.compat == Compat::Beast2;
    let x = opt.r.compat == Compat::Beastx;
    if x && opt.scale.is_some() {
        sel.report
            .warnings
            .push("BEAST X 10.6.0 leaves tree lengths unchanged for -scale".into())
    }
    if fx && opt.decimal {
        sel.report
            .warnings
            .push("BEAST.app 2.7.8 leaves tree numeric spelling unchanged for -decimal".into())
    }
    let change_lengths = (!fx && opt.decimal) || (x && opt.strip) || (!x && opt.scale.is_some());
    loop {
        ctx.check()?;
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        decoder.records(bytes, |rec, taxa| {
            clock.advance(rec.state, delphy)?;
            let output = sel.next(Position {
                index: rec.index,
                state: rec.state,
                offset: rec.offset + rec.head as u64,
                segment: clock.segment,
            })?;
            let output = output.filter(|_| !opt.lossless && !opt.preview);
            edits.clear();
            decode::<false, false>(rec, taxa, |start, end, token| {
                if output.is_some()
                    && match token {
                        Token::Leaf(_) => true,
                        Token::Comment => opt.strip,
                        Token::Length(_) => change_lengths,
                    }
                {
                    ensure!(
                        (edits.len() + 1) * std::mem::size_of::<Span>()
                            <= opt.r.memory_limit as usize,
                        "tree rewrite exceeds memory budget"
                    );
                    edits.push((start, end, token))
                }
                Ok(())
            })?;
            if rec.index == 0 {
                if labels.ids.is_empty() {
                    labels.header(path, rec.offset, (&taxa.names, taxa.direct_codes()), opt, w)?
                }
                order = labels.indices(taxa)?;
                if opt.preview {
                    let report = &mut sel.report;
                    report.source_width = order.len();
                    report.width = order.len();
                    report.order.resize(order.len(), 0);
                    for (source, &destination) in order.iter().enumerate() {
                        report.order[destination] = source
                    }
                }
            }
            if let Some(state) = output {
                emit(w, rec, state, &edits, &labels.codes, &order, opt)?
            }
            meter.record()
        })?;
        if opt.lossless && !opt.preview {
            w.write_all(bytes)?
        }
        let n = bytes.len();
        input.consume(n);
    }
    decoder.finish()
}
