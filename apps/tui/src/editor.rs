//! Single-line editing is grapheme based. The caret is a byte boundary,
//! the viewport and the terminal cursor use display cells.
use super::{K, KeyEvent, Mod};
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const LIMIT: usize = 256 * 1024;

pub struct Editor {
    pub key: &'static str,
    pub text: String,
    pub at: usize,
    // Some consoles turn a single paste into ordinary key events. In
    // particular, ConPTY sends CR/LF as Enter followed by Ctrl+Enter.
    lines: String,
    pending: Option<Instant>,
}
impl Editor {
    pub fn new(key: &'static str, text: String) -> Self {
        Self {
            key,
            at: text.len(),
            text,
            lines: String::new(),
            pending: None,
        }
    }
    pub fn paths(&self) -> bool {
        matches!(self.key, "inputs" | "add")
    }
    pub fn path_enter(&mut self) {
        self.pending = Some(Instant::now());
    }
    // Raw Unix terminals report LF as Ctrl+J. ConPTY reports Ctrl+Enter.
    // This is a line separator even if the next line arrives much later.
    pub fn path_newline(&mut self) {
        self.path_enter();
        self.continue_paste()
    }
    pub fn remaining(&self) -> Option<Duration> {
        self.pending
            .map(|t| Duration::from_millis(35).saturating_sub(t.elapsed()))
    }
    pub fn preceding_lines(&self) -> usize {
        self.lines.lines().count()
    }
    fn continue_paste(&mut self) {
        if self.pending.take().is_some() && !self.text.is_empty() {
            self.lines.push_str(&self.text);
            self.lines.push('\n');
            self.text.clear();
            self.at = 0;
        }
    }
    pub fn submit(&mut self) -> Result<String> {
        self.pending = None;
        if self.lines.is_empty() {
            return Ok(self.text.clone());
        }
        let mut files = Vec::new();
        for line in self
            .lines
            .lines()
            .chain(std::iter::once(self.text.as_str()))
        {
            files.extend(super::form::paths(line)?);
        }
        Ok(serde_json::to_string(&files)?)
    }
    fn back(&self) -> usize {
        self.text[..self.at]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |g| g.0)
    }
    fn next(&self) -> usize {
        self.at
            + self.text[self.at..]
                .graphemes(true)
                .next()
                .map_or(0, str::len)
    }
    fn insert(&mut self, text: &str) -> Result<()> {
        ensure!(
            self.lines
                .len()
                .saturating_add(self.text.len())
                .saturating_add(text.len())
                <= LIMIT,
            "Field exceeds 256 KiB"
        );
        ensure!(
            !text.chars().any(char::is_control),
            "Use one line or a JSON list of paths"
        );
        self.text.insert_str(self.at, text);
        self.at += text.len();
        Ok(())
    }
    pub fn paste(&mut self, text: &str) -> Result<()> {
        ensure!(text.len() <= LIMIT, "Field exceeds 256 KiB");
        self.continue_paste();
        let text = text.trim_end_matches(['\r', '\n']);
        if matches!(self.key, "inputs" | "add")
            && self.at == self.text.len()
            && (text.contains(['\r', '\n']) || self.text.trim_start().starts_with('['))
        {
            let mut files = super::form::paths(&self.text)?;
            files.extend(super::form::paths(text)?);
            let combined = serde_json::to_string(&files)?;
            ensure!(
                self.lines.len().saturating_add(combined.len()) <= LIMIT,
                "Field exceeds 256 KiB"
            );
            self.text = combined;
            self.at = self.text.len();
            Ok(())
        } else {
            self.insert(text)
        }
    }
    pub fn apply(&mut self, e: KeyEvent) -> Result<()> {
        let ctrl = e.modifiers.contains(Mod::CONTROL);
        if matches!(e.code, K::Modifier(_)) {
            return Ok(());
        }
        if matches!(e.code, K::Char(_)) && !e.modifiers.intersects(Mod::CONTROL | Mod::ALT) {
            self.continue_paste();
        } else {
            self.pending = None;
        }
        match e.code {
            K::Left => self.at = self.back(),
            K::Right => self.at = self.next(),
            K::Home => self.at = 0,
            K::End => self.at = self.text.len(),
            K::Char('a') if ctrl => self.at = 0,
            K::Char('e') if ctrl => self.at = self.text.len(),
            K::Char('u') if ctrl => {
                self.text.clear();
                self.lines.clear();
                self.at = 0;
            }
            K::Char('k') if ctrl => self.text.truncate(self.at),
            K::Char('w') if ctrl => {
                let left = self.text[..self.at].trim_end();
                let pos = left.trim_end_matches(|c: char| !c.is_whitespace()).len();
                self.text.drain(pos..self.at);
                self.at = pos;
            }
            K::Backspace if self.text.is_empty() && !self.lines.is_empty() => {
                self.lines.pop();
                let at = self.lines.rfind('\n').map_or(0, |i| i + 1);
                self.text = self.lines.split_off(at);
                self.at = self.text.len();
            }
            K::Backspace => {
                let pos = self.back();
                self.text.drain(pos..self.at);
                self.at = pos;
            }
            K::Delete => {
                self.text.drain(self.at..self.next());
            }
            K::Char(c) if !ctrl && !e.modifiers.contains(Mod::ALT) => {
                self.insert(c.encode_utf8(&mut [0; 4]))?
            }
            _ => {}
        }
        Ok(())
    }
    pub fn visible(&self, width: usize) -> (&str, usize) {
        let mut left = self.at;
        let mut cells = 0;
        for g in self.text[..self.at].graphemes(true).rev() {
            let next = cells + g.width();
            if next >= width {
                break;
            }
            cells = next;
            left -= g.len();
        }
        (&self.text[left..], cells)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn caret_follows_text_across_utf8_and_combining_marks() {
        let mut e = Editor::new("add", "a中e\u{301}c".into());
        let key = |code| KeyEvent::new(code, Mod::empty());
        e.apply(key(K::Left)).unwrap();
        assert_eq!(e.visible(4), ("中e\u{301}c", 3));
        e.apply(key(K::Backspace)).unwrap();
        e.paste("X").unwrap();
        assert_eq!(e.text, "a中Xc");
        e.apply(key(K::Home)).unwrap();
        e.apply(key(K::Delete)).unwrap();
        assert_eq!(e.text, "中Xc");
        assert!(e.paste("\x1b[1;2H").is_err());
        assert_eq!(e.at, 0);
    }
    #[test]
    fn bracketed_path_paste_is_atomic() {
        let mut e = Editor::new("add", String::new());
        e.paste("chain 1.log\r\nβ.log\r\n").unwrap();
        assert_eq!(e.text, r#"["chain 1.log","β.log"]"#);
        assert!(e.paste("x\n\x1by").is_err());
        assert_eq!(e.text, r#"["chain 1.log","β.log"]"#);
        e.paste("x\ny").unwrap();
        e.paste("\"path with space.log\"").unwrap();
        assert_eq!(
            e.text,
            r#"["chain 1.log","β.log","x","y","path with space.log"]"#
        );
    }
    #[test]
    fn windows_crlf_keeps_shortcut_letters_in_the_same_file_edit() {
        let mut e = Editor::new("inputs", r#"["a.log"]"#.into());
        e.path_enter();
        e.path_enter();
        for c in "xexport/sécond.log".chars() {
            e.apply(KeyEvent::new(K::Char(c), Mod::NONE)).unwrap();
        }
        assert_eq!(e.preceding_lines(), 1);
        assert!(e.remaining().is_none());
        e.path_enter();
        e.paste("third file.log\r\nlast.log").unwrap();
        assert_eq!(
            e.submit().unwrap(),
            r#"["a.log","xexport/sécond.log","third file.log","last.log"]"#
        );
        e.apply(KeyEvent::new(K::Char('u'), Mod::CONTROL)).unwrap();
        assert_eq!(e.submit().unwrap(), "");
    }
    #[test]
    fn backspace_can_fix_an_earlier_pasted_path_without_committing() {
        let mut e = Editor::new("add", r#""a.log"#.into());
        e.path_enter();
        e.apply(KeyEvent::new(K::Char('b'), Mod::NONE)).unwrap();
        assert!(e.submit().is_err());
        for _ in 0..2 {
            e.apply(KeyEvent::new(K::Backspace, Mod::NONE)).unwrap();
        }
        assert_eq!(e.text, r#""a.log"#);
        assert_eq!(e.preceding_lines(), 0);
        e.paste(r#"" "b.log""#).unwrap();
        assert_eq!(
            super::super::form::paths(&e.submit().unwrap())
                .unwrap()
                .len(),
            2
        );
    }
}
