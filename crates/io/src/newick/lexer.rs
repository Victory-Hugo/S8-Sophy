//! NEXUS statement boundaries and Newick tokens. No recursion and no physical
//! line assumptions. The byte splitter never tries to decode an incomplete
//! UTF-8 character.
use anyhow::{Context as _, Result, bail, ensure};
use std::borrow::Cow;

/// A caller using a smaller per-worker budget can retry on the coordinator.
#[derive(Debug)]
pub(crate) struct StatementLimit;
impl std::fmt::Display for StatementLimit {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("tree statement exceeds memory budget")
    }
}
impl std::error::Error for StatementLimit {}

#[derive(Debug, Default)]
pub(super) struct Statements {
    pending: Vec<u8>,
    pub offset: u64,
    depth: usize,
    quote: u8,
    escape: bool,
    // 0 when parsing statements, 1..=6 while recognizing "#NEXUS", 7
    // while ignoring a line directive such as Delphy's invocation string.
    directive: usize,
    have_text: bool,
    previous: u8,
}
impl Statements {
    pub fn pending(&self) -> &[u8] {
        &self.pending
    }
    #[inline]
    fn delimiter(&mut self, b: u8) -> Result<bool> {
        if self.directive != 0 {
            if matches!(b, b'\n' | b'\r') {
                self.directive = 0;
                self.have_text = false;
                return Ok(false);
            }
            if self.directive == MAGIC.len() && after_magic(b) {
                self.directive = 0;
                self.have_text = false;
            } else {
                self.directive = if MAGIC
                    .get(self.directive)
                    .is_some_and(|next| next.eq_ignore_ascii_case(&b))
                {
                    self.directive + 1
                } else {
                    MAGIC.len() + 1
                };
                return Ok(false);
            }
        }
        if self.quote != 0 {
            if self.escape {
                self.escape = false;
            } else if b == b'\\' && self.quote == b'"' {
                self.escape = true;
            } else if b == self.quote {
                self.quote = 0;
            }
            self.previous = b;
            return Ok(false);
        }
        if b == b'#' && !self.have_text && self.depth == 0 {
            self.directive = 1;
            return Ok(false);
        }
        if matches!(b, b'\n' | b'\r') {
            self.have_text = false
        } else if !b.is_ascii_whitespace() {
            self.have_text = true
        }
        match b {
            b'[' => self.depth += 1,
            b']' => {
                ensure!(self.depth > 0, "unmatched closing comment");
                self.depth -= 1;
            }
            b'\'' | b'"' if self.depth == 0 || quote_in_comment(self.previous, b) => self.quote = b,
            b';' if self.depth == 0 => {
                self.previous = b;
                return Ok(true);
            }
            _ => {}
        }
        self.previous = b;
        Ok(false)
    }
    pub fn push(
        &mut self,
        bytes: &[u8],
        limit: u64,
        mut f: impl FnMut(u64, &str) -> Result<()>,
    ) -> Result<()> {
        self.push_until(bytes, limit, |i, s| {
            f(i, s)?;
            Ok(false)
        })?;
        Ok(())
    }
    pub fn push_until(
        &mut self,
        bytes: &[u8],
        limit: u64,
        mut f: impl FnMut(u64, &str) -> Result<bool>,
    ) -> Result<bool> {
        let mut start = 0;
        let mut i = 0;
        // Retain the original bytes and offsets, but the initial UTF-8 BOM
        // must not suppress a directive on the first line. It can straddle
        // any number of the caller's chunks.
        const BOM: &[u8] = b"\xef\xbb\xbf";
        if self.offset == 0 && BOM.starts_with(&self.pending) {
            i = bytes
                .iter()
                .zip(&BOM[self.pending.len()..])
                .take_while(|(a, b)| a == b)
                .count();
        }
        let mut plain_end = 0;
        while i < bytes.len() {
            // Skip expensive quote and directive handling in runs containing
            // neither. Avoid re-scanning the rest of a buffer at every ';'.
            if i >= plain_end && self.quote == 0 && self.directive == 0 {
                plain_end =
                    memchr::memchr3(b'\'', b'"', b'#', &bytes[i..]).map_or(bytes.len(), |n| i + n);
            }
            let mut boundary = false;
            if i < plain_end {
                let begin = i;
                i = plain_end;
                for n in memchr::memchr3_iter(b'[', b']', b';', &bytes[begin..plain_end]) {
                    let point = begin + n;
                    match bytes[point] {
                        b'[' => self.depth += 1,
                        b']' if self.depth == 0 => {
                            let pos = self.offset + (self.pending.len() + point - start) as u64;
                            bail!("byte {pos}: unmatched closing comment")
                        }
                        b']' => self.depth -= 1,
                        b';' if self.depth == 0 => {
                            i = point + 1;
                            boundary = true;
                            break;
                        }
                        _ => {}
                    }
                }
                // For the lexical state at the end of a plain run, only its
                // last byte and the last non-horizontal-space byte matter.
                self.previous = bytes[i - 1];
                if let Some(last) = bytes[begin..i]
                    .iter()
                    .rev()
                    .find(|&&b| !b.is_ascii_whitespace() || matches!(b, b'\n' | b'\r'))
                {
                    self.have_text = !matches!(last, b'\n' | b'\r');
                }
            } else {
                boundary = self.delimiter(bytes[i]).with_context(|| {
                    format!(
                        "byte {}",
                        self.offset + (self.pending.len() + i - start) as u64
                    )
                })?;
                i += 1;
            }
            if !boundary {
                continue;
            }
            let line = &bytes[start..i];
            let size = self.pending.len() + line.len();
            ensure!(size as u64 <= limit, StatementLimit);
            let statement = if self.pending.is_empty() {
                line
            } else {
                self.pending.extend_from_slice(line);
                &self.pending
            };
            let text = std::str::from_utf8(statement).map_err(|e| {
                anyhow::anyhow!(
                    "invalid UTF-8 at byte {}",
                    self.offset + e.valid_up_to() as u64
                )
            })?;
            let stop = f(self.offset, text)?;
            self.offset += size as u64;
            start = i;
            self.pending.clear();
            if stop {
                return Ok(true);
            }
        }
        ensure!(
            (self.pending.len() + bytes.len() - start) as u64 <= limit,
            StatementLimit
        );
        self.pending.extend_from_slice(&bytes[start..]);
        Ok(false)
    }
    pub fn finish(&self) -> Result<()> {
        let mut tail = Cursor::new(std::str::from_utf8(&self.pending)?);
        tail.skip()?;
        ensure!(
            tail.eof() && self.depth == 0 && self.quote == 0,
            "unfinished tree statement at byte {}",
            self.offset
        );
        Ok(())
    }
}
const MAGIC: &[u8] = b"#NEXUS";
fn after_magic(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'[' | b';')
}
#[inline]
fn quote_in_comment(previous: u8, b: u8) -> bool {
    previous.is_ascii_whitespace()
        || previous == b
        || matches!(previous, b'=' | b'{' | b'[' | b',' | b':')
}

#[derive(Clone, Copy)]
pub(super) struct Cursor<'a> {
    pub s: &'a str,
    pub pos: usize,
}
impl<'a> Cursor<'a> {
    pub fn new(s: &'a str) -> Self {
        Self {
            s,
            pos: usize::from(s.starts_with('\u{feff}')) * 3,
        }
    }
    #[inline]
    pub fn eof(&self) -> bool {
        self.pos == self.s.len()
    }
    #[inline]
    pub fn peek(&self) -> Option<u8> {
        self.s.as_bytes().get(self.pos).copied()
    }
    #[inline]
    pub fn take(&mut self, b: u8) -> bool {
        if self.peek() == Some(b) {
            self.pos += 1;
            true
        } else {
            false
        }
    }
    #[inline]
    pub fn spaces(&mut self) {
        while self.peek().is_some_and(|b| b.is_ascii_whitespace()) {
            self.pos += 1;
        }
    }
    pub fn directive(&mut self) {
        let rest = &self.s[self.pos..];
        self.pos += if rest
            .as_bytes()
            .get(..MAGIC.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(MAGIC))
            && rest
                .as_bytes()
                .get(MAGIC.len())
                .is_none_or(|&b| after_magic(b))
        {
            MAGIC.len()
        } else {
            rest.find(['\n', '\r']).unwrap_or(rest.len())
        }
    }
    pub fn skip(&mut self) -> Result<()> {
        loop {
            self.spaces();
            match self.peek() {
                Some(b'[') => {
                    self.comment()?;
                }
                Some(b'#') => self.directive(),
                _ => break,
            }
        }
        Ok(())
    }
    /// Keep nested bracket comments intact, including brackets inside quoted
    /// annotations. Curly arrays are balanced only for structured metadata.
    pub fn comment(&mut self) -> Result<&'a str> {
        let start = self.pos;
        ensure!(self.take(b'['), "expected '[' at byte {start}");
        let attrs = self.peek() == Some(b'&');
        let mut depth = 1usize;
        let mut braces = 0usize;
        let mut quote = 0;
        let mut previous = b'[';
        while let Some(b) = self.peek() {
            self.pos += 1;
            if quote == 0 {
                match b {
                    b'\'' | b'"' if quote_in_comment(previous, b) => quote = b,
                    b'[' => depth += 1,
                    b']' => {
                        depth -= 1;
                        if depth == 0 {
                            ensure!(braces == 0, "unfinished metadata array at byte {start}");
                            return Ok(&self.s[start..self.pos]);
                        }
                    }
                    b'{' if attrs => braces += 1,
                    b'}' if attrs => {
                        ensure!(braces > 0, "invalid metadata array");
                        braces -= 1;
                    }
                    _ => {}
                }
            } else if b == quote {
                quote = 0
            } else if b == b'\\' && quote == b'"' && self.peek().is_some() {
                self.pos += 1;
            }
            previous = b;
        }
        bail!("unfinished comment at byte {start}")
    }
    pub fn word(&mut self) -> Result<Cow<'a, str>> {
        let start = self.pos;
        if let Some(q @ (b'\'' | b'"')) = self.peek() {
            self.pos += 1;
            let mut doubled = false;
            while let Some(b) = self.peek() {
                self.pos += 1;
                if q == b'"' && b == b'\\' && self.peek().is_some() {
                    self.pos += 1;
                    continue;
                }
                if b != q {
                    continue;
                }
                if self.take(q) {
                    doubled = true;
                    continue;
                }
                let text = &self.s[start + 1..self.pos - 1];
                return Ok(if doubled {
                    text.replace(&format!("{0}{0}", q as char), &(q as char).to_string())
                        .into()
                } else {
                    text.into()
                });
            }
            bail!("unfinished quoted name at byte {start}")
        }
        while let Some(b) = self.peek() {
            if b.is_ascii_whitespace()
                || matches!(b, b'(' | b')' | b'[' | b']' | b',' | b':' | b';' | b'=')
            {
                break;
            }
            self.pos += 1;
        }
        ensure!(self.pos > start, "expected token at byte {start}");
        Ok(self.s[start..self.pos].into())
    }
    pub fn next(&mut self) -> Result<Cow<'a, str>> {
        self.skip()?;
        self.word()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fast_scanner_matches_scalar_for_all_chunk_boundaries() -> Result<()> {
        let patterns = [
            "#NEXUS\r\nBegin trees;   #not-a-directive\n  # invocation ; [\r\n",
            "#nExUs Begin trees;tree t=(a,b);end;",
            "#Nexus[header;]begin trees;\n#NEXUS-extra ; [\ntree t=(a,b);end;",
            "Translate 1 'A;B''C', 2 'δ';tree STATE_7 = [&R] (1[&x={\";]\",3}]:1, 2:2); End;",
            "  [a; [nested] D'Artagnan] 'A;B'; [\n'x]y'] [z] ; ; # comment\n",
            "tree t=[&R](a:[&x={\"a\\\";]\", 'q''[r;s'}]0, [;]'b,b':0);",
        ];
        for text in patterns {
            let mut scalar = Statements::default();
            let mut expected = vec![];
            let mut from = 0;
            for (at, b) in text.bytes().enumerate() {
                if scalar.delimiter(b)? {
                    expected.push((from as u64, &text[from..=at]));
                    from = at + 1;
                }
            }
            for size in 1..=text.len() {
                let mut fast = Statements::default();
                let mut count = 0;
                for chunk in text.as_bytes().chunks(size) {
                    fast.push(chunk, u64::MAX, |offset, statement| {
                        assert_eq!(expected[count], (offset, statement));
                        count += 1;
                        Ok(())
                    })?;
                }
                assert_eq!(count, expected.len());
                assert_eq!(fast.pending(), &text.as_bytes()[from..]);
                assert_eq!(fast.depth, scalar.depth);
                assert_eq!(fast.quote, scalar.quote);
                assert_eq!(fast.escape, scalar.escape);
                assert_eq!(fast.directive, scalar.directive);
                assert_eq!(fast.previous, scalar.previous);
                assert_eq!(fast.have_text, scalar.have_text);
            }
        }
        Ok(())
    }
}
