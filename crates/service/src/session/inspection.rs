//! Read-only import previews. Preserve input order and expose evidence rather
//! than inferring chain identity from filenames or synthetic tree ordinals.
mod sets;

use super::metadata::Scan;
use anyhow::{Result, ensure};
use serde::{Serialize, Serializer};
use serde_json::{Value, json};
use sets::Sets;
use sophy_io::{LogDecoder, newick};
use sophy_model::Request;
use std::{fs, io::BufRead, path::Path};

pub(super) const PAGE: usize = 256;
const PAGE_BYTES: usize = 32 << 20;
const FILE_BYTES: usize = 4 << 20;
const RECORDS: usize = 4096;
const SEGMENTS: usize = 32;

// Always use the same type, including for small states. A single segment may
// straddle the JavaScript integer precision boundary.
fn state<S: Serializer>(value: &Option<i128>, serializer: S) -> Result<S::Ok, S::Error> {
    value.map(|s| s.to_string()).serialize(serializer)
}

#[derive(Serialize)]
struct Segment {
    index: usize,
    reason: &'static str,
    #[serde(serialize_with = "state")]
    first_state: Option<i128>,
    #[serde(serialize_with = "state")]
    last_state: Option<i128>,
    records: usize,
}

#[derive(Serialize, Default)]
struct File {
    index: usize,
    path: String,
    kind: &'static str,
    source: &'static str,
    chain: Option<usize>,
    columns: usize,
    missing: Vec<String>,
    extra: Vec<String>,
    missing_total: usize,
    extra_total: usize,
    #[serde(serialize_with = "state")]
    first_state: Option<i128>,
    #[serde(serialize_with = "state")]
    last_state: Option<i128>,
    records: usize,
    segment_count: usize,
    segments: Vec<Segment>,
    complete: bool,
    warnings: Vec<&'static str>,
    error: Option<String>,
    #[serde(skip)]
    step: Option<i128>,
}

impl File {
    fn warn(&mut self, warning: &'static str) {
        if !self.warnings.contains(&warning) {
            self.warnings.push(warning);
        }
    }

    fn record(&mut self, value: Option<i128>, repeated_header: bool) {
        let reason = match (self.last_state, value) {
            _ if self.records == 0 => Some("start"),
            (Some(old), Some(new)) if new < old => Some("rollback"),
            (Some(old), Some(new)) if new == old => Some("duplicate"),
            _ if repeated_header => Some("header"),
            (Some(old), Some(new)) => {
                let delta = new.checked_sub(old);
                if self.step.is_some() && self.step != delta {
                    self.warn("Sampling intervals vary. Check gaps before analysis.");
                }
                self.step = delta;
                None
            }
            _ => {
                self.step = None;
                None
            }
        };
        if value.is_none() {
            self.warn("A tree has no explicit state. File order cannot establish log pairing.");
        }
        if self.records == 0 {
            self.first_state = value;
        }
        if let Some(reason) = reason {
            self.segment_count += 1;
            self.step = None;
            if self.segment_count <= SEGMENTS {
                self.segments.push(Segment {
                    index: self.segment_count,
                    reason,
                    first_state: value,
                    last_state: value,
                    records: 0,
                });
            } else {
                self.warn("Only the first 32 candidate segments are listed.");
            }
            if self.segment_count > 1 {
                self.warn(
                    "Check candidate restart boundaries. Segments are not independent chains.",
                );
            }
        }
        if self.segment_count <= SEGMENTS
            && let Some(segment) = self.segments.last_mut()
        {
            segment.last_state = value;
            segment.records += 1;
        }
        self.last_state = value;
        self.records += 1;
    }

    fn log(
        &mut self,
        bytes: &[u8],
        eof: bool,
        scan: &Scan,
        sets: &mut Sets,
        slot: usize,
    ) -> Result<bool> {
        let mut decoder = LogDecoder::with_limit(FILE_BYTES as u64);
        let mut previous_header = 0;
        for (i, line) in bytes.split_inclusive(|&b| b == b'\n').enumerate() {
            if i.is_multiple_of(128) {
                scan.check()?;
            }
            if self.records >= RECORDS {
                self.warn("Preview limited to 4096 records. Last state refers to the preview.");
                return Ok(false);
            }
            let headers = decoder.header_count();
            let final_fragment = !line.ends_with(b"\n") && eof;
            let mut accept = |_: &[String], row: sophy_io::LogRecord<'_>| {
                ensure!(
                    !final_fragment || row.values.last().is_some_and(|v| !v.trim().is_empty()),
                    "incomplete final field, refresh after the line is complete"
                );
                self.record(Some(row.state), headers != previous_header);
                previous_header = headers;
                Ok(())
            };
            decoder.push(line, &mut accept)?;
            let tail = if final_fragment {
                decoder.finish_static(&mut accept)
            } else {
                Ok(())
            };
            if self.kind == "unknown" && decoder.header_count() > 0 {
                self.kind = "log";
                let sample = decoder.names()[0].trim().eq_ignore_ascii_case("sample");
                self.source = match (decoder.is_delphy(), sample) {
                    (true, true) => "Delphy (Sample)",
                    (true, false) => "Delphy (state)",
                    (false, true) => "BEAST 2-style",
                    (false, false) => "BEAST X-style",
                };
                self.columns = decoder.names().len() - 1;
                sets.add(slot, &decoder.names()[1..], scan)?;
            }
            tail?;
        }
        if decoder.header_count() > 1 {
            self.warn("Repeated log headers detected. Confirm the source order.");
        }
        if eof {
            ensure!(self.kind == "log", "no valid Sample or state header");
            decoder.finish()?;
        }
        Ok(eof)
    }

    fn trees(&mut self, bytes: &[u8], eof: bool, scan: &Scan) -> Result<bool> {
        self.kind = "tree";
        let mut decoder = newick::Decoder::with_limit(FILE_BYTES as u64);
        for chunk in bytes.chunks(64 << 10) {
            scan.check()?;
            let mut capped = false;
            let result = decoder.push_states(chunk, |value| {
                capped = self.records >= RECORDS;
                ensure!(!capped, "tree preview complete");
                self.record(value, false);
                Ok(())
            });
            if capped {
                self.warn("Preview limited to 4096 records. Last state refers to the preview.");
                return Ok(false);
            }
            result?;
        }
        if eof && decoder.finish_snapshot()? {
            self.warn("The NEXUS trees block is still open.");
            return Ok(false);
        }
        Ok(eof)
    }
}

// Use content, including compressed input. Comments may precede plain Newick,
// a NEXUS directive or a quoted log header. The codecs validate all records.
fn tree_format(bytes: &[u8]) -> Option<&'static str> {
    for line in bytes.split(|&b| b == b'\n') {
        let mut text = line
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(line)
            .trim_ascii_start();
        while text.starts_with(b"[") {
            let mut depth = 0usize;
            let end = text.iter().position(|b| {
                match b {
                    b'[' => depth += 1,
                    b']' => depth -= 1,
                    _ => {}
                }
                depth == 0
            });
            text = end.map_or(&[][..], |end| text[end + 1..].trim_ascii_start());
        }
        let first = text
            .split(|b| b.is_ascii_whitespace())
            .next()
            .unwrap_or_default();
        if [
            b"#nexus" as &[u8],
            b"begin",
            b"tree",
            b"utree",
            b"translate",
        ]
        .iter()
        .any(|s| first.eq_ignore_ascii_case(s))
        {
            return Some("NEXUS");
        }
        if text.is_empty() || text.starts_with(b"#") || text.starts_with(b"//") {
            continue;
        }
        return text.starts_with(b"(").then_some("Newick");
    }
    None
}

fn inspect_file(
    file: &mut File,
    path: &Path,
    scan: &Scan,
    slot: usize,
    sets: &mut Sets,
    budget: &mut usize,
    files_left: usize,
) -> Result<()> {
    let before = fs::metadata(path)?;
    if before.is_dir() {
        file.kind = "directory";
        file.source = "Directory";
        file.warn("Select individual files for inspection or use recursive log discovery.");
        return Ok(());
    }
    ensure!(before.is_file(), "choose a regular file");
    // Share remaining bytes fairly. A giant input must not starve later files.
    let limit = FILE_BYTES.min(*budget / files_left);
    ensure!(
        limit > 0,
        "preview memory budget is too small, reduce page size"
    );
    let mut input = sophy_model::reader(path)?;
    let mut bytes = Vec::new();
    while bytes.len() < limit {
        scan.check()?;
        let buf = input.fill_buf()?;
        if buf.is_empty() {
            break;
        }
        let n = buf.len().min(limit - bytes.len());
        bytes.extend_from_slice(&buf[..n]);
        input.consume(n);
        *budget -= n;
    }
    let eof = input.fill_buf()?.is_empty();
    if !eof {
        file.warn("Preview byte limit reached. Last state refers to the preview.");
    }
    scan.check()?;
    file.complete = if let Some(source) = tree_format(&bytes) {
        file.source = source;
        file.trees(&bytes, eof, scan)?
    } else {
        file.log(&bytes, eof, scan, sets, slot)?
    };
    let after = fs::metadata(path)?;
    if before.len() != after.len() || before.modified().ok() != after.modified().ok() {
        file.complete = false;
        file.warn("Source changed during inspection. Refresh before import.");
    }
    Ok(())
}

pub(super) fn inspect(task: &Request, offset: usize, limit: usize, scan: &Scan) -> Result<Value> {
    let total = task.inputs.len();
    let count = total.saturating_sub(offset).min(limit);
    let mut budget = task.memory_limit.min(PAGE_BYTES as u64) as usize;
    let mut sets = Sets::default();
    let mut files = Vec::with_capacity(count);
    let mut warnings = Vec::new();
    let mut logs = 0usize;
    let mut trees = 0usize;
    if count < total {
        warnings.push("Chain numbers and parameter sets apply to this page only. Review other pages before import.");
    }
    for (slot, path) in task.inputs.iter().skip(offset).take(count).enumerate() {
        scan.update("inspect inputs", slot as u64, Some(count as u64))?;
        let mut file = File {
            index: offset + slot + 1,
            path: path.to_string_lossy().into_owned(),
            kind: "unknown",
            source: "Unknown",
            ..File::default()
        };
        if let Err(error) = inspect_file(
            &mut file,
            path,
            scan,
            slot,
            &mut sets,
            &mut budget,
            count - slot,
        ) {
            scan.check()?;
            file.complete = false;
            // Do not expose an inner parser diagnostic containing a taxon label.
            file.error = Some(error.to_string().chars().take(512).collect());
        }
        if file.kind == "log" {
            logs += 1;
            file.chain = Some(logs);
        } else if file.kind == "tree" {
            trees += 1;
            file.chain = Some(trees);
        }
        files.push(file);
    }
    if logs > 0 && trees > 0 {
        warnings
            .push("Log and tree chains are numbered separately. Verify pairing and state ranges.");
    }
    if files.iter().any(|f| f.error.is_some() || !f.complete) {
        warnings.push("Some inputs need review. Parameter sets use recognized log headers only.");
    }
    let summary = sets.finish(&mut files, scan, &mut warnings)?;
    scan.update("inspect inputs", count as u64, Some(count as u64))?;
    Ok(json!({
        "offset":offset, "total":total, "files":files, "warnings":warnings,
        "intersection":summary.intersection,"intersection_total":summary.intersection_total,
        "difference":summary.difference,"difference_total":summary.difference_total,
        "sets_complete":summary.complete,
    }))
}
