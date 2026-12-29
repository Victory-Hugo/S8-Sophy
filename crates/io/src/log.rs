//! Incremental delimited logs. Borrowed data cells live for the callback only.
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Context, reader};
use std::{collections::HashSet, io::BufRead, path::Path};

/// Absolute record position in the decompressed stream. Rows start at 0, lines
/// and restart segments at 1. Irregular positive intervals in verified Delphy logs are flagged
/// separately because the writer can cross a checkpoint between two steps.
#[derive(Clone, Copy, Debug)]
pub struct LogRecord<'a> {
    pub index: usize,
    pub state: i128,
    pub values: &'a [&'a str],
    pub offset: u64,
    pub line: usize,
    pub segment: usize,
    pub interval_changed: bool,
}

#[derive(Default, Debug)]
pub(crate) struct Clock {
    pub segment: usize,
    pub last: Option<i128>,
    pub step: Option<i128>,
}
impl Clock {
    pub(crate) fn advance(&mut self, state: i128, allow_irregular: bool) -> Result<bool> {
        let mut changed = false;
        if let Some(last) = self.last {
            let delta = state
                .checked_sub(last)
                .context("state difference overflow")?;
            changed = delta > 0 && self.step.is_some_and(|x| x != delta);
            if delta <= 0 || (changed && !allow_irregular) {
                self.segment += 1;
                self.step = None;
            } else {
                self.step = Some(delta);
            }
        } else {
            self.segment = 1;
        }
        self.last = Some(state);
        Ok(changed)
    }
}

/// Integer parser with exact decimal exponent handling. A fractional or
/// out-of-range state is never rounded to a nearby sample.
pub fn parse_state(value: &str) -> Result<i128> {
    let value = value.trim();
    if let Ok(v) = value.parse() {
        return Ok(v);
    }
    let (mantissa, exponent) = if let Some((a, b)) = value.split_once(['e', 'E']) {
        (a, b.parse::<i32>().context("invalid state exponent")?)
    } else {
        (value, 0)
    };
    let negative = mantissa.starts_with('-');
    let digits = mantissa.strip_prefix(['-', '+']).unwrap_or(mantissa);
    let (whole, frac) = digits.split_once('.').unwrap_or((digits, ""));
    ensure!(!whole.is_empty() || !frac.is_empty(), "empty state");
    ensure!(
        whole
            .bytes()
            .chain(frac.bytes())
            .all(|x| x.is_ascii_digit()),
        "invalid state"
    );
    let digits = format!("{whole}{frac}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Ok(0);
    }
    let shift = i64::from(exponent) - frac.len() as i64;
    let length = digits.len() as i64 + shift;
    ensure!(length > 0, "non-integer state");
    ensure!(length <= 39, "state overflow");
    let len = length as usize;
    ensure!(
        len >= digits.len() || digits[len..].bytes().all(|x| x == b'0'),
        "non-integer state"
    );
    let mut adjusted = String::with_capacity(len + 1);
    if negative {
        adjusted.push('-');
    }
    adjusted.push_str(&digits[..len.min(digits.len())]);
    while adjusted.len() < len + usize::from(negative) {
        adjusted.push('0');
    }
    adjusted.parse().context("state overflow")
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) enum Delimiter {
    #[default]
    White,
    Byte(u8),
}
impl Delimiter {
    pub(crate) fn detect(header: &str) -> Self {
        // Inspect the separator after the only known column, state/Sample.
        // A comma or a tab inside a later quoted parameter is just text.
        let header = header.trim_start_matches(' ');
        let end = if let Some(q @ (b'\'' | b'"')) = header.as_bytes().first() {
            header[1..].find(*q as char).map(|i| i + 2)
        } else {
            header.find([' ', '\t', ',', ';'])
        };
        let rest = header[end.unwrap_or(header.len())..].trim_start_matches(' ');
        match rest.as_bytes().first() {
            Some(ch @ (b'\t' | b',' | b';')) => Self::Byte(*ch),
            _ => Self::White,
        }
    }
    fn separates(self, ch: u8) -> bool {
        match self {
            Self::White => ch.is_ascii_whitespace(),
            Self::Byte(x) => x == ch,
        }
    }
}

/// Separate CSV-like fields only on separators outside quotes. The original
/// spelling is available to the combiner via the raw line.
fn quoted<'a>(mut s: &'a str, sep: Delimiter) -> Result<Vec<std::borrow::Cow<'a, str>>> {
    let mut result = Vec::new();
    loop {
        if sep == Delimiter::White {
            s = s.trim_start();
            if s.is_empty() {
                break;
            }
        } else if s.trim_start_matches(' ').starts_with(['"', '\'']) {
            s = s.trim_start_matches(' ');
        }
        if let Some(q @ (b'"' | b'\'')) = s.as_bytes().first().copied() {
            let mut end = 1;
            let mut doubled = false;
            loop {
                end += s.as_bytes()[end..]
                    .iter()
                    .position(|&b| b == q)
                    .context("unclosed quoted field")?;
                if s.as_bytes().get(end + 1) != Some(&q) {
                    break;
                }
                doubled = true;
                end += 2;
            }
            let content = &s[1..end];
            let cell = if doubled {
                content
                    .replace(&format!("{0}{0}", q as char), &(q as char).to_string())
                    .into()
            } else {
                std::borrow::Cow::Borrowed(content)
            };
            result.push(cell);
            s = &s[end + 1..];
            if sep != Delimiter::White {
                s = s.trim_start_matches(' ')
            }
            ensure!(
                s.is_empty() || sep.separates(s.as_bytes()[0]),
                "characters after quoted field"
            )
        } else {
            let end = s.bytes().position(|b| sep.separates(b)).unwrap_or(s.len());
            result.push(s[..end].into());
            s = &s[end..];
        }
        if s.is_empty() {
            break;
        }
        s = &s[1..];
    }
    Ok(result)
}

fn with_fields<T>(s: &str, sep: Delimiter, f: impl FnOnce(&[&str]) -> Result<T>) -> Result<T> {
    if memchr::memchr2(b'"', b'\'', s.as_bytes()).is_some() {
        let decoded = quoted(s, sep)?;
        let values: Vec<&str> = decoded.iter().map(|v| v.as_ref()).collect();
        return f(&values);
    }
    fn collect<'a, T>(
        mut it: impl Iterator<Item = &'a str>,
        f: impl FnOnce(&[&str]) -> Result<T>,
    ) -> Result<T> {
        let mut small = [""; 64];
        let mut count = 0;
        for slot in &mut small {
            if let Some(x) = it.next() {
                *slot = x;
                count += 1;
            } else {
                return f(&small[..count]);
            }
        }
        if let Some(next) = it.next() {
            let mut large = small.to_vec();
            large.push(next);
            large.extend(it);
            f(&large)
        } else {
            f(&small)
        }
    }
    match sep {
        Delimiter::White => collect(s.split_ascii_whitespace(), f),
        Delimiter::Byte(ch) => {
            // Every separator is ASCII, so both slice endpoints are valid UTF-8.
            let mut from = 0;
            let iter = memchr::memchr_iter(ch, s.as_bytes())
                .chain(std::iter::once(s.len()))
                .map(|end| {
                    let field = &s[from..end];
                    from = end + 1;
                    field
                });
            collect(iter, f)
        }
    }
}

#[derive(Default, Debug)]
pub struct LogDecoder {
    pending: Vec<u8>,
    names: Vec<String>,
    headers: usize,
    offset: u64,
    line: usize,
    count: usize,
    sep: Delimiter,
    clock: Clock,
    trailing_tab: bool,
    delphy: bool,
    limit: Option<u64>,
}
impl LogDecoder {
    pub fn with_limit(bytes: u64) -> Self {
        Self {
            limit: Some(bytes),
            ..Self::default()
        }
    }
    pub fn is_delphy(&self) -> bool {
        self.delphy
    }
    pub(crate) fn delimiter(&self) -> Delimiter {
        self.sep
    }
    pub fn offset(&self) -> u64 {
        self.offset
    }
    pub fn names(&self) -> &[String] {
        &self.names
    }
    /// Number of complete headers seen, including exact repetitions. A
    /// repeated header alone does not change analysis or burn-in semantics.
    pub fn header_count(&self) -> usize {
        self.headers
    }
    pub fn count(&self) -> usize {
        self.count
    }
    pub fn pending_bytes(&self) -> usize {
        self.pending.len()
    }
    /// Accept the state of an all-numeric tab-separated row whose cells
    /// were checked in the percentage pass on the same input snapshot.
    pub(crate) fn accept_validated(
        &mut self,
        state: i128,
        len: usize,
    ) -> Result<(usize, usize, u64)> {
        let index = self.count;
        let offset = self.offset;
        self.clock.advance(state, self.delphy)?;
        self.count += 1;
        self.offset += len as u64;
        self.line += 1;
        Ok((index, self.clock.segment, offset))
    }
    fn line(
        &mut self,
        raw: &[u8],
        f: &mut impl FnMut(&[String], LogRecord<'_>) -> Result<()>,
    ) -> Result<()> {
        self.line_with_terminator(raw, &mut |names, row, _| f(names, row))
    }
    /// Final tabs in a Delphy or FX file are syntax only when a header
    /// declares them and a full row of fields precedes the extra tab.
    pub(crate) fn line_with_terminator(
        &mut self,
        raw: &[u8],
        f: &mut impl FnMut(&[String], LogRecord<'_>, bool) -> Result<()>,
    ) -> Result<()> {
        ensure!(
            self.limit.is_none_or(|limit| raw.len() as u64 <= limit),
            "log line exceeds memory budget"
        );
        let offset = self.offset;
        self.offset += raw.len() as u64;
        self.line += 1;
        let text = std::str::from_utf8(raw).map_err(|err| {
            anyhow::anyhow!(
                "invalid UTF-8 at byte {}",
                offset + err.valid_up_to() as u64
            )
        })?;
        let text = text
            .trim_start_matches('\u{feff}')
            .trim_end_matches(['\n', '\r']);
        let trimmed = text.trim_start();
        if trimmed.is_empty() || trimmed.starts_with(['#', '[']) || trimmed.starts_with("//") {
            return Ok(());
        }
        if self.names.is_empty() {
            self.sep = Delimiter::detect(text)
        }
        with_fields(text, self.sep, |mut cells| {
            if self.names.is_empty() {
                ensure!(
                    cells
                        .first()
                        .is_some_and(|v| v.trim().eq_ignore_ascii_case("state")
                            || v.trim().eq_ignore_ascii_case("sample")),
                    "expected Sample or state"
                );
                self.trailing_tab = self.sep == Delimiter::Byte(b'\t')
                    && text.ends_with('\t')
                    && cells.last() == Some(&"");
                if self.trailing_tab {
                    cells = &cells[..cells.len() - 1]
                }
                let mut unique = HashSet::new();
                for v in cells {
                    ensure!(
                        !v.trim().is_empty() && unique.insert(*v),
                        "empty or repeated column name"
                    );
                    self.names.push((*v).to_owned());
                }
                self.delphy = crate::delphy::is_header(&self.names);
                self.headers += 1;
                return Ok(());
            }
            let terminator = self.trailing_tab
                && text.ends_with('\t')
                && cells.len() == self.names.len() + 1
                && cells.last() == Some(&"");
            if terminator {
                cells = &cells[..cells.len() - 1]
            }
            ensure!(
                cells.len() == self.names.len(),
                "expected {} fields, found {}",
                self.names.len(),
                cells.len()
            );
            if self.names.as_slice() == cells {
                self.headers += 1;
                return Ok(());
            }
            let state = parse_state(cells[0])?;
            let interval_changed = self.clock.advance(state, self.delphy)?;
            if !raw.ends_with(b"\n")
                && let Some(cell) = cells.last()
            {
                let v = cell.trim();
                if let Some((base, exp)) = v.rsplit_once(['e', 'E']) {
                    ensure!(
                        !(matches!(exp, "" | "+" | "-") && base.parse::<f64>().is_ok()),
                        "truncated exponent"
                    );
                }
            }
            f(
                &self.names,
                LogRecord {
                    index: self.count,
                    state,
                    values: cells,
                    offset,
                    line: self.line,
                    segment: self.clock.segment,
                    interval_changed,
                },
                terminator,
            )?;
            self.count += 1;
            Ok(())
        })
        .with_context(|| format!("log line {} at byte {offset}", self.line))
    }
    /// Emit only newline-terminated records, holding a split UTF-8 scalar or
    /// incomplete numeric token until the writer commits the rest.
    pub fn push(
        &mut self,
        mut bytes: &[u8],
        mut f: impl FnMut(&[String], LogRecord<'_>) -> Result<()>,
    ) -> Result<()> {
        while let Some(i) = memchr::memchr(b'\n', bytes) {
            let (line, tail) = bytes.split_at(i + 1);
            ensure!(
                self.limit
                    .is_none_or(|limit| (line.len() + self.pending.len()) as u64 <= limit),
                "log line exceeds memory budget"
            );
            if self.pending.is_empty() {
                self.line(line, &mut f)?
            } else {
                let mut buf = std::mem::take(&mut self.pending);
                buf.extend_from_slice(line);
                self.line(&buf, &mut f)?;
                buf.clear();
                self.pending = buf;
            }
            bytes = tail;
        }
        ensure!(
            self.limit
                .is_none_or(|limit| (bytes.len() + self.pending.len()) as u64 <= limit),
            "log line exceeds memory budget"
        );
        self.pending.extend_from_slice(bytes);
        Ok(())
    }
    /// Finalise a live stream. An uncommitted record is an error. Use
    /// finish_static to accept a complete final row without a newline.
    pub fn finish(&self) -> Result<()> {
        ensure!(
            self.pending.is_empty(),
            "unfinished log line {} at byte {}",
            self.line + 1,
            self.offset
        );
        ensure!(self.count != 0, "no log records");
        Ok(())
    }
    pub fn finish_static(
        &mut self,
        mut f: impl FnMut(&[String], LogRecord<'_>) -> Result<()>,
    ) -> Result<()> {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.line(&line, &mut f)?;
        }
        self.finish()
    }
}

pub fn visit_log(
    path: &Path,
    ctx: &Context,
    mut f: impl FnMut(&[String], LogRecord<'_>) -> Result<()>,
) -> Result<usize> {
    let mut input = reader(path)?;
    let mut decoder = LogDecoder::default();
    loop {
        ctx.check()?;
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        decoder.push(chunk, &mut f)?;
        let n = chunk.len();
        input.consume(n);
    }
    decoder.finish_static(&mut f)?;
    Ok(decoder.count)
}

#[derive(Debug, Clone)]
pub struct Row {
    pub index: usize,
    pub state: i128,
    pub values: Vec<String>,
}
#[derive(Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Row>,
}
pub fn load(path: &Path, ctx: &Context) -> Result<Table> {
    let mut table = Table {
        names: vec![],
        rows: vec![],
    };
    visit_log(path, ctx, |names, row| {
        if table.names.is_empty() {
            table.names = names.to_vec();
        }
        ensure!(row.segment == 1, "state restart or interval changed");
        table.rows.push(Row {
            index: row.index,
            state: row.state,
            values: row.values.iter().map(|x| (*x).into()).collect(),
        });
        Ok(())
    })?;
    Ok(table)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_states() -> Result<()> {
        for (s, v) in [
            ("9007199254740993", 9007199254740993),
            ("-1.230e2", -123),
            (".1e1", 1),
            ("1.0", 1),
        ] {
            assert_eq!(parse_state(s)?, v)
        }
        assert_eq!(parse_state(&i128::MIN.to_string())?, i128::MIN);
        for s in [
            "NaN",
            "e3",
            "1.2",
            "2e-10",
            "1e5000",
            "170141183460469231731687303715884105728",
        ] {
            assert!(parse_state(s).is_err())
        }
        Ok(())
    }
    #[test]
    fn chunks() -> Result<()> {
        let text = "\u{feff}# hello\r\nSample,x,y\n1,\"first, second\",\r\nSample,x,y\n3,\"二\"\"类\",true\n5,a,b";
        for step in 1..=text.len() {
            let mut d = LogDecoder::default();
            let mut values = vec![];
            for chunk in text.as_bytes().chunks(step) {
                d.push(chunk, |_, r| {
                    values.push(r.values[1].to_string());
                    Ok(())
                })?
            }
            assert_eq!(values, ["first, second", "二\"类"]);
            assert_eq!(d.header_count(), 2);
            assert!(d.finish().is_err());
            d.finish_static(|_, r| {
                assert_eq!(r.state, 5);
                Ok(())
            })?;
            assert_eq!(d.offset(), text.len() as u64);
        }
        Ok(())
    }
    #[test]
    fn quoted_headings_do_not_choose_the_separator() -> Result<()> {
        for (sep, label) in [
            (";", "a,b"),
            (",", "a\tb"),
            (" ", "a,b; c"),
            ("\t", "a,b;c"),
        ] {
            let input = format!(" \"Sample\"{sep} \"{label}\"{sep}y\n7{sep} 'x{sep}z'{sep}1\n");
            let mut d = LogDecoder::default();
            d.push(input.as_bytes(), |names, r| {
                assert_eq!(names, ["Sample", label, "y"]);
                assert_eq!(r.state, 7);
                assert_eq!(r.values[1], format!("x{sep}z"));
                assert_eq!(r.values[2], "1");
                Ok(())
            })?;
            d.finish()?;
        }
        Ok(())
    }
}
#[cfg(test)]
mod delphy_tests {
    use super::*;
    #[test]
    fn adjacent_deltas_and_restart() -> Result<()> {
        for head in ["Sample", "state"] {
            let text = format!(
                "{head}\tnumMuts\tlikelihood_really_logG\t\n0\t1\t-0.1\t\n125100\t2\t-0.2\t\n208500\t3\t-0.4\t\n0\t1\t-0.1\t\n"
            );
            let mut d = LogDecoder::default();
            let mut data = vec![];
            d.push(text.as_bytes(), |names, row| {
                assert_eq!(names.len(), 3);
                data.push((row.segment, row.interval_changed));
                Ok(())
            })?;
            assert!(d.is_delphy());
            assert_eq!(data, [(1, false), (1, false), (1, true), (2, false)]);
        }
        Ok(())
    }
}
