//! NEXUS statement boundaries and Newick tokens. No recursion and no physical
//! line assumptions. The byte splitter never tries to decode an incomplete
//! UTF-8 character.
use anyhow::{Context as _, Result, bail, ensure};
use std::borrow::Cow;

#[derive(Debug, Default)]
pub(super) struct Statements {
    pending: Vec<u8>,
    pub offset: u64,
    depth: usize,
    quote: u8,
    escape: bool,
    directive: bool,
    have_text: bool,
    previous: u8,
}
impl Statements {
    pub fn pending(&self) -> &[u8] {
        &self.pending
    }
    #[inline]
    fn delimiter(&mut self, b: u8) -> Result<bool> {
        if self.directive {
            if matches!(b, b'\n' | b'\r') {
                self.directive = false;
                self.have_text = false
            }
            return Ok(false);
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
            self.directive = true;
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
        for (i, &b) in bytes.iter().enumerate() {
            if !self.delimiter(b).with_context(|| {
                format!(
                    "byte {}",
                    self.offset + (self.pending.len() + i - start) as u64
                )
            })? {
                continue;
            }
            let line = &bytes[start..=i];
            let size = self.pending.len() + line.len();
            ensure!(size as u64 <= limit, "tree statement exceeds memory budget");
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
            start = i + 1;
            self.pending.clear();
            if stop {
                return Ok(true);
            }
        }
        ensure!(
            (self.pending.len() + bytes.len() - start) as u64 <= limit,
            "tree statement exceeds memory budget"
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
    pub fn until_newline(&mut self) {
        let rest = &self.s[self.pos..];
        self.pos += rest.find(['\n', '\r']).unwrap_or(rest.len())
    }
    pub fn skip(&mut self) -> Result<()> {
        loop {
            self.spaces();
            match self.peek() {
                Some(b'[') => {
                    self.comment()?;
                }
                Some(b'#') => self.until_newline(),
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
