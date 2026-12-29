//! Canonical ordering of svg2pdf 0.13's named resource references.
//!
//! The writer assigns stable names in drawing order but emits each dictionary
//! by iterating a HashMap. This operates only on our freshly generated PDF.
//! Walk the writer's classical cross-reference table and stop at each stream
//! header. Only permute complete reference lines in one dictionary at a time.
//! Neither object offsets nor stream bytes can change.
use anyhow::{Context as _, Result, ensure};
use std::str::from_utf8;

const REFERENCES: [(&str, &str); 5] = [
    ("    /ExtGState <<\n", "/gs"),
    ("    /Font <<\n", "/fo"),
    ("    /XObject <<\n", "/xo"),
    ("    /Pattern <<\n", "/po"),
    ("    /Shading <<\n", "/sh"),
];

fn offsets(data: &[u8]) -> Result<Vec<usize>> {
    let tail = data.strip_suffix(b"\n%%EOF").context("PDF terminator")?;
    let n = tail
        .rsplit(|&b| b == b'\n')
        .next()
        .context("PDF startxref")?;
    let marker = from_utf8(n)?.parse::<usize>()?;
    let mut lines = from_utf8(data.get(marker..).context("PDF xref offset")?)?.lines();
    ensure!(lines.next() == Some("xref"), "expected a classic PDF xref");
    let size = lines
        .next()
        .and_then(|s| s.strip_prefix("0 "))
        .context("PDF xref size")?
        .parse::<usize>()?;
    let mut offsets = vec![];
    for id in 0..size {
        let line = lines.next().context("PDF xref entry")?;
        if line.ends_with('f') {
            continue;
        }
        let start = line
            .strip_suffix(" 00000 n")
            .context("PDF object generation")?
            .parse::<usize>()?;
        ensure!(
            start < marker && data[start..].starts_with(format!("{id} 0 obj\n").as_bytes()),
            "invalid PDF xref entry"
        );
        offsets.push(start);
    }
    offsets.sort_unstable();
    offsets.push(marker);
    Ok(offsets)
}

fn sort_entries(block: &mut [u8], prefix: &str) -> Result<()> {
    let mut entries = vec![];
    for line in from_utf8(block)?.split_inclusive('\n') {
        let (name, reference) = line
            .strip_prefix("      ")
            .and_then(|s| s.strip_prefix(prefix))
            .and_then(|s| s.strip_suffix(" 0 R\n"))
            .and_then(|s| s.split_once(' '))
            .context("unexpected PDF resource reference")?;
        let key = name.parse::<u32>()?;
        ensure!(
            reference.parse::<u32>()? > 0,
            "invalid PDF resource reference"
        );
        entries.push((key, line));
    }
    if entries.windows(2).all(|p| p[0].0 < p[1].0) {
        return Ok(());
    }
    entries.sort_unstable_by_key(|p| p.0);
    let mut sorted = Vec::with_capacity(block.len());
    for (_, entry) in entries {
        sorted.extend_from_slice(entry.as_bytes());
    }
    block.copy_from_slice(&sorted);
    Ok(())
}

pub(super) fn stable_resources(data: &mut [u8]) -> Result<()> {
    for pair in offsets(data)?.windows(2) {
        let obj = &mut data[pair[0]..pair[1]];
        let mut at = 0;
        let mut resources = false;
        let mut group = None;
        while at < obj.len() {
            let Some(len) = obj[at..].iter().position(|&b| b == b'\n') else {
                break;
            };
            let next = at + len + 1;
            let line = &obj[at..next];
            if matches!(line, b"stream\n" | b"endobj\n") {
                break;
            }
            if line == b"  /Resources <<\n" {
                resources = true;
            } else if resources && line == b"  >>\n" {
                break;
            } else if resources && line == b"    >>\n" {
                if let Some((start, prefix)) = group.take() {
                    sort_entries(&mut obj[start..at], prefix)?;
                }
            } else if resources && group.is_none() {
                group = REFERENCES
                    .iter()
                    .find(|(heading, _)| line == heading.as_bytes())
                    .map(|(_, prefix)| (next, *prefix));
            }
            at = next;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resource_reordering_preserves_stream_and_cross_references() -> Result<()> {
        let heading = "%PDF-1.7\n";
        let refs = "  /Resources <<\n    /ExtGState <<\n      /gs10 99 0 R\n      /gs2 4 0 R\n    >>\n  >>\n";
        let page = format!("1 0 obj\n<<\n{refs}>>\nendobj\n");
        let stream = format!(
            "2 0 obj\n<<\n  /Length {}\n>>\nstream\n{refs}endstream\nendobj\n",
            refs.len()
        );
        let first = heading.len();
        let second = first + page.len();
        let marker = second + stream.len();
        let mut pdf=format!("{heading}{page}{stream}xref\n0 3\n0000000000 65535 f\r\n{first:010} 00000 n\r\n{second:010} 00000 n\r\ntrailer\n<<\n  /Size 3\n>>\nstartxref\n{marker}\n%%EOF").into_bytes();
        let original = pdf.clone();
        stable_resources(&mut pdf)?;
        assert_eq!(&pdf[second..], &original[second..]);
        assert_eq!(offsets(&pdf)?, offsets(&original)?);
        assert!(from_utf8(&pdf[first..second])?.contains("/gs2 4 0 R\n      /gs10 99 0 R"));
        let canonical = pdf.clone();
        stable_resources(&mut pdf)?;
        assert_eq!(canonical, pdf);
        Ok(())
    }
}
