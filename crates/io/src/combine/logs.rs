use super::{
    numbers::Transform,
    options::Options,
    select::{Position, Selection},
};
use crate::{LogDecoder, LogRecord, log::Delimiter};
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Compat, Context, InputFormat, reader};
use std::{
    collections::HashSet,
    io::{BufRead, Write},
    path::Path,
};

/// Borrow complete lines from the reader unless a line crosses its buffer.
fn lines(
    path: &Path,
    ctx: &Context,
    limit: u64,
    mut f: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    let mut input = reader(path)?;
    let mut pending = Vec::new();
    loop {
        ctx.check()?;
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        let mut start = 0;
        for end in memchr::memchr_iter(b'\n', bytes) {
            let part = &bytes[start..=end];
            ensure!(
                (pending.len() + part.len()) as u64 <= limit,
                "log record exceeds memory budget"
            );
            if pending.is_empty() {
                f(part)?
            } else {
                pending.extend_from_slice(part);
                f(&pending)?;
                pending.clear();
            }
            start = end + 1;
        }
        ensure!(
            (pending.len() + bytes.len() - start) as u64 <= limit,
            "log record exceeds memory budget"
        );
        pending.extend_from_slice(&bytes[start..]);
        let n = bytes.len();
        input.consume(n);
    }
    if !pending.is_empty() {
        f(&pending)?
    }
    Ok(())
}

/// Count candidate samples only. Structural errors are never ignored in the
/// validating pass. A repeated header is not a sample.
pub(super) fn count(
    path: &Path,
    ctx: &Context,
    limit: u64,
    meter: &mut super::Meter<'_>,
) -> Result<usize> {
    let mut rows = 0;
    lines(path, ctx, limit, |s| {
        let line = s
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(s)
            .trim_ascii_start();
        if line.is_empty() || matches!(line[0], b'#' | b'[' | b'/') {
            return Ok(());
        }
        let first = line
            .strip_prefix(b"\"")
            .or_else(|| line.strip_prefix(b"'"))
            .unwrap_or(line);
        if first
            .get(..5)
            .is_some_and(|p| p.eq_ignore_ascii_case(b"state"))
            || first
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case(b"sample"))
        {
            return Ok(());
        }
        rows += 1;
        meter.record()
    })?;
    Ok(rows)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Unknown,
    Number,
    Boolean,
    Label,
    Date,
    Array,
}
/// The combiner only needs a type tag when it copies an untouched number.
/// Certify fixed-point decimal tokens directly and leave every other spelling
/// (whitespace, scientific notation, missing values) to the full classifier.
#[inline]
fn fixed_decimal(value: &[u8]) -> bool {
    let bytes = match value {
        [b'-' | b'+', digits @ ..] => digits,
        _ => value,
    };
    let mut n = 0;
    while n < bytes.len() && bytes[n].is_ascii_digit() {
        n += 1;
    }
    if n == bytes.len() {
        return n > 0;
    }
    if bytes[n] != b'.' || bytes.len() < 2 {
        return false;
    }
    let (chunks, tail) = bytes[n + 1..].as_chunks::<8>();
    for chunk in chunks {
        let word = u64::from_ne_bytes(*chunk);
        // A byte < '0' sets its high bit on subtraction. A byte > '9'
        // sets it in the sum or the difference. All-ASCII digits generate
        // no cross-byte carries and cannot set a high bit.
        if (word.wrapping_sub(0x3030_3030_3030_3030) | word.wrapping_add(0x4646_4646_4646_4646))
            & 0x8080_8080_8080_8080
            != 0
        {
            return false;
        }
    }
    tail.iter().all(u8::is_ascii_digit)
}
fn classify(value: &str) -> Result<Kind> {
    if fixed_decimal(value.as_bytes()) {
        return Ok(Kind::Number);
    }
    let value = value.trim();
    if value.is_empty() || matches!(value, "NA" | "N/A" | "null" | "?" | ".") {
        return Ok(Kind::Unknown);
    }
    if value.parse::<f64>().is_ok() {
        return Ok(Kind::Number);
    }
    if value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("false") {
        return Ok(Kind::Boolean);
    }
    if value.starts_with('{') {
        ensure!(value.ends_with('}'), "unfinished log array");
        return Ok(Kind::Array);
    }
    let bytes = value.as_bytes();
    if bytes.len() >= 10
        && bytes[4] == b'-'
        && bytes[7] == b'-'
        && bytes[..4].iter().all(u8::is_ascii_digit)
    {
        return Ok(Kind::Date);
    }
    Ok(Kind::Label)
}

#[derive(Default)]
pub(super) struct Layout {
    names: Vec<String>,
    types: Vec<Kind>,
    output: Vec<usize>,
    transforms: Vec<Transform>,
    delphy: bool,
    units: Option<String>,
}
fn write_cell(w: &mut dyn Write, v: &str) -> Result<()> {
    if v.contains(['\t', '\n', '\r', '"']) || v.starts_with('\'') {
        write!(w, "\"{}\"", v.replace('"', "\"\""))?
    } else {
        w.write_all(v.as_bytes())?
    }
    Ok(())
}
impl Layout {
    fn header(
        &mut self,
        names: &[String],
        opt: &Options<'_>,
        w: &mut dyn Write,
    ) -> Result<Vec<usize>> {
        let first = self.names.is_empty();
        let delphy = crate::delphy::is_header(names);
        if opt.r.input_format == InputFormat::Delphy {
            ensure!(
                delphy,
                "missing Delphy numMuts or likelihood_really_logG field"
            )
        }
        if first {
            self.delphy = delphy;
            self.names = names.to_vec();
            self.types = vec![Kind::Unknown; names.len()];
            self.transforms = names
                .iter()
                .map(|name| Transform::column(name, opt))
                .collect();
            self.output = if opt.r.columns.is_empty() {
                (1..names.len()).collect()
            } else {
                let mut seen = HashSet::new();
                let mut chosen = vec![];
                for name in &opt.r.columns {
                    let pos = names
                        .iter()
                        .position(|n| n == name)
                        .context("missing selected log column")?;
                    ensure!(
                        pos > 0 && seen.insert(pos),
                        "state or duplicate in selected parameters"
                    );
                    chosen.push(pos);
                }
                chosen
            };
            ensure!(
                opt.categorical
                    .iter()
                    .all(|c| names[1..].iter().any(|x| x == c)),
                "missing categorical log column"
            );
            if !opt.preview && !opt.lossless {
                write_cell(w, &names[0])?;
                for &index in &self.output {
                    w.write_all(b"\t")?;
                    write_cell(w, &names[index])?;
                }
                if opt.r.compat == Compat::Beast2 {
                    w.write_all(b"\t")?
                }
                writeln!(w)?;
            }
        }
        ensure!(
            self.delphy == delphy,
            "incompatible Delphy and generic log semantics"
        );
        ensure!(names.len() == self.names.len(), "incompatible log widths");
        let mut indices = vec![0];
        if names == self.names {
            return Ok((0..names.len()).collect());
        }
        let lookup: std::collections::HashMap<_, _> = names
            .iter()
            .enumerate()
            .skip(1)
            .map(|(i, n)| (n, i))
            .collect();
        for name in self.names.iter().skip(1) {
            indices.push(*lookup.get(name).context("incompatible log column names")?);
        }
        Ok(indices)
    }
    fn validate(&mut self, row: LogRecord<'_>, order: &[usize], opt: &Options<'_>) -> Result<()> {
        for (i, &source) in order.iter().enumerate().skip(1) {
            let value = row.values[source];
            let current = if !opt.categorical.is_empty()
                && opt.categorical.contains(self.names[i].as_str())
            {
                Kind::Label
            } else {
                classify(value)?
            };
            if current == Kind::Unknown {
                continue;
            }
            let expected = &mut self.types[i];
            if *expected == Kind::Unknown {
                *expected = current
            }
            ensure!(
                *expected == current,
                "incompatible type in column {} (use --categorical for label codes)",
                source + 1
            );
        }
        Ok(())
    }
}

pub(super) fn write(
    path: &Path,
    ctx: &Context,
    sel: &mut Selection<'_, '_>,
    layout: &mut Layout,
    w: &mut dyn Write,
    meter: &mut super::Meter<'_>,
) -> Result<()> {
    let opt = sel.opt;
    let chain = sel.report.chain;
    let mut decoder = LogDecoder::with_limit(opt.r.memory_limit);
    let mut order = vec![];
    let mut copy_suffix = false;
    let mut units = None;
    lines(path, ctx, opt.r.memory_limit, |raw| {
        let was_header = decoder.names().is_empty();
        let mut emitted = false;
        decoder.line(raw, &mut |_, row| {
            emitted = true;
            layout.validate(row, &order, opt)?;
            let pos = Position {
                index: row.index,
                state: row.state,
                offset: row.offset,
                segment: row.segment,
            };
            let Some(out) = sel.next(pos)? else {
                return Ok(());
            };
            if opt.preview || opt.lossless {
                return Ok(());
            }
            let fx = opt.r.compat == Compat::Beast2;
            if out == row.state && (opt.r.compat == Compat::Sophy || opt.keep) {
                w.write_all(row.values[0].as_bytes())?
            } else {
                write!(w, "{out}")?
            }
            if copy_suffix {
                let s = raw.strip_suffix(b"\n").unwrap_or(raw);
                let s = s.strip_suffix(b"\r").unwrap_or(s);
                if let Some(i) = memchr::memchr(b'\t', s) {
                    let suffix = &s[i..];
                    w.write_all(suffix)?;
                    if fx && !suffix.ends_with(b"\t") {
                        w.write_all(b"\t")?
                    }
                } else if fx {
                    w.write_all(b"\t")?
                }
            } else {
                for &index in &layout.output {
                    let value = row.values[order[index]];
                    let value = if layout.types[index] == Kind::Number
                        || layout.types[index] == Kind::Array
                    {
                        layout.transforms[index].apply(value, opt)?
                    } else {
                        value.into()
                    };
                    w.write_all(b"\t")?;
                    write_cell(w, &value)?;
                }
                if fx {
                    w.write_all(b"\t")?
                }
            }
            writeln!(w)?;
            Ok(())
        })?;
        if opt.lossless {
            w.write_all(raw)?
        }
        if emitted {
            return meter.record();
        }
        if was_header && !decoder.names().is_empty() {
            order = layout.header(decoder.names(), opt, w)?;
            if chain == 1 {
                layout.units = units.clone()
            } else {
                ensure!(layout.units == units, "incompatible units metadata")
            }
            if decoder.is_delphy() {
                sel.report
                    .warnings
                    .push("Delphy logG retained without conversion to a BEAST likelihood".into());
            }
            copy_suffix = decoder.delimiter() == Delimiter::Byte(b'\t')
                && !opt.decimal
                && opt.scale.is_none()
                && opt.r.columns.is_empty()
                && order.iter().copied().eq(0..order.len());
            sel.report.width = order.len();
            sel.report.order = order.clone();
        } else {
            let text = std::str::from_utf8(raw)?
                .trim_start_matches('\u{feff}')
                .trim();
            if let Some(comment) = text.strip_prefix('#') {
                let directive = comment.trim_start().to_ascii_lowercase();
                if directive.starts_with("units:")
                    || directive.starts_with("units=")
                    || directive.starts_with("units\t")
                {
                    ensure!(was_header, "units after log header");
                    units = Some(comment.trim_start().to_owned());
                }
            }
            let comment = text.is_empty() || text.starts_with(['#', '[']) || text.starts_with("//");
            if comment
                && !opt.preview
                && !opt.lossless
                && (opt.r.compat == Compat::Sophy || (opt.r.compat == Compat::Beast2 && chain == 1))
            {
                w.write_all(raw.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(raw))?;
                if !raw.ends_with(b"\n") {
                    w.write_all(b"\n")?
                }
            }
        }
        Ok(())
    })?;
    decoder.finish()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fixed_numbers_match_bytewise_classification() {
        fn scalar(v: &[u8]) -> bool {
            let v = match v {
                [b'+' | b'-', rest @ ..] => rest,
                _ => v,
            };
            let mut dots = 0;
            for &byte in v {
                if byte == b'.' {
                    dots += 1;
                } else if !byte.is_ascii_digit() {
                    return false;
                }
            }
            dots <= 1 && v.len() > dots
        }
        for v in [
            "-0.1", "+2", "3.", ".4", ".", "-", "+", ".e5", "-1.2.3", "NaN", "∞", "425e-21",
        ] {
            assert_eq!(fixed_decimal(v.as_bytes()), scalar(v.as_bytes()));
        }
        for len in 0..=40 {
            let mut v = vec![b'9'; len + 2];
            v[..2].copy_from_slice(b"1.");
            assert!(fixed_decimal(&v));
            for n in 2..v.len() {
                for byte in 0..=255u8 {
                    v[n] = byte;
                    assert_eq!(fixed_decimal(&v), scalar(&v));
                }
                v[n] = b'9';
            }
        }
        let mut v = *b"-1.0000000000000000";
        for x in 0..=u16::MAX {
            v[10..12].copy_from_slice(&x.to_le_bytes());
            assert_eq!(fixed_decimal(&v), scalar(&v));
        }
    }
}
