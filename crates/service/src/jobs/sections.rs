//! Byte-range index of the large vectors in a serialized tree trace. The
//! backing file stays unmodified. Each structured view combines the scalars
//! with the same window in each vector, including each separate chain.
use super::{PAGE_BYTES, Pages};
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_model::Context;
use std::ops::Range;

const ROWS: usize = 256;
const VECTORS: &[&str] = &[
    "lag_pairs",
    "lag_squares",
    "rho",
    "distance_trace",
    "clades",
    "children",
    "taxa",
    "between",
];

#[derive(Default)]
pub(super) struct Sections {
    parts: Vec<Part>,
    pub pages: usize,
}
struct Part {
    name: &'static str,
    body: Range<u64>,
    windows: Vec<Range<u64>>,
    n: usize,
}

impl Sections {
    pub fn slices(&self, page: usize) -> Vec<Value> {
        self.parts
            .iter()
            .map(|a| {
                json!({
                    "name":a.name,"offset":(page*ROWS).min(a.n),"total":a.n
                })
            })
            .collect()
    }
    pub fn ranges(&self, index: usize, bytes: u64) -> Vec<Range<u64>> {
        let mut pos = 0;
        let mut result = Vec::new();
        for a in &self.parts {
            result.push(pos..a.body.start);
            if let Some(span) = a.windows.get(index) {
                result.push(span.clone());
            }
            pos = a.body.end;
        }
        result.push(pos..bytes);
        result
    }
}

impl Pages {
    /// Index only the canonical JSON emitted by our tree writer. A backlog
    /// of tiny ranges or an exceptionally large single record falls back
    /// to bounded raw pages. No input or whole result is deserialized here.
    pub(super) fn index_vectors(&mut self, ctx: &Context) -> Result<()> {
        if self.bytes <= PAGE_BYTES {
            return Ok(());
        }
        let mut index = Sections::default();
        let (mut quoted, mut escaped) = (false, false);
        let mut key = Vec::with_capacity(24);
        let mut candidate = None;
        let mut selected = None;
        let mut active: Option<Part> = None;
        let mut inner = 0usize;
        let mut item = false;
        let mut start = 0;
        let mut memory = 0;
        let mut offset = 0;
        while offset < self.bytes {
            ctx.check()?;
            let chunk = self.read_range(offset, PAGE_BYTES as usize)?;
            for (j, &b) in chunk.iter().enumerate() {
                let pos = offset + j as u64;
                if quoted {
                    if escaped {
                        escaped = false;
                    } else if b == b'\\' {
                        escaped = true;
                    } else if b == b'"' {
                        quoted = false;
                        if active.is_none() {
                            candidate = VECTORS.iter().copied().find(|n| n.as_bytes() == key);
                        }
                    } else if key.len() < 24 && active.is_none() {
                        key.push(b);
                    }
                    continue;
                }
                if b.is_ascii_whitespace() {
                    continue;
                }
                if b == b'"' {
                    key.clear();
                    quoted = true;
                    if active.is_some() {
                        item = true;
                    }
                    continue;
                }
                if let Some(v) = active.as_mut() {
                    if inner == 0 && matches!(b, b',' | b']') {
                        if item {
                            v.n += 1;
                            if b == b']' || v.n.is_multiple_of(ROWS) {
                                v.windows.push(start..pos);
                                memory += 32;
                                start = pos + 1;
                            }
                        }
                        if b == b']' {
                            v.body.end = pos;
                            index.pages = index.pages.max(v.windows.len());
                            index.parts.push(active.take().unwrap());
                        }
                        item = false;
                    } else {
                        item = true;
                        match b {
                            b'[' | b'{' => inner += 1,
                            b']' | b'}' => inner -= 1,
                            _ => {}
                        }
                    }
                } else if b == b':' {
                    selected = candidate.take();
                } else if let (b'[', Some(name)) = (b, selected.take()) {
                    start = pos + 1;
                    active = Some(Part {
                        name,
                        body: start..start,
                        windows: Vec::new(),
                        n: 0,
                    });
                    memory += 192;
                }
                if memory > self.memory {
                    return Ok(());
                }
            }
            offset += chunk.len() as u64;
        }
        if active.is_some() || quoted || index.pages == 0 {
            return Ok(());
        }
        let mut upper = self.bytes;
        for part in &index.parts {
            upper -= part.body.end - part.body.start;
            upper += part
                .windows
                .iter()
                .map(|r| r.end - r.start)
                .max()
                .unwrap_or(0);
        }
        if upper <= self.memory.clamp(PAGE_BYTES, 4 << 20) {
            self.sections = index;
        }
        Ok(())
    }
    pub fn slices(&self, page: usize) -> Vec<Value> {
        self.sections.slices(page)
    }
    pub(super) fn object_page(&mut self, index: usize) -> Result<(u64, Vec<u8>)> {
        let spans = self.sections.ranges(index, self.bytes);
        let mut out = Vec::new();
        for span in spans {
            ensure!(
                span.end >= span.start && span.end <= self.bytes,
                "invalid report range"
            );
            out.extend_from_slice(&self.read_range(span.start, (span.end - span.start) as usize)?);
        }
        Ok(((index * ROWS) as u64, out))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sophy_model::Request;
    use std::io::Write;

    #[test]
    fn reconstruct_every_vector_without_splitting_strings_or_nested_clades() -> Result<()> {
        let clades=(0..5000).map(|i|json!({"id":i,"clade":["a,b","[x]\\","ℱ𝜇","\"lag_pairs\""],"frequency":[0.4,0.6]})).collect::<Vec<_>>();
        let lags = (0..1222).collect::<Vec<_>>();
        let report = json!({"metric":"RF","chains":[{"lag_pairs":lags,"rho":[]},{"lag_pairs":[3,2,1]}],
            "clades":clades,"taxa":["a","b"],"children":[[],[0,1]],"between":[]});
        let raw = serde_json::to_vec_pretty(&report)?;
        let mut pages = Pages::new(&Request::default());
        pages.write_all(&raw)?;
        pages.index_vectors(&Context::default())?;
        assert_eq!(pages.page_count(), 20);
        let mut all = vec![];
        let mut pairs = vec![];
        for page in 0..pages.page_count() {
            let (offset, data) = pages.page(page)?;
            assert_eq!(offset, page as u64 * 256);
            let v: Value = serde_json::from_slice(&data)?;
            all.extend(v["clades"].as_array().unwrap().iter().cloned());
            pairs.extend(
                v["chains"][0]["lag_pairs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .cloned(),
            );
            assert_eq!(v["metric"], "RF");
            assert_eq!(
                v["chains"][1]["lag_pairs"].as_array().unwrap().len(),
                if page == 0 { 3 } else { 0 }
            );
        }
        assert_eq!(all, clades);
        assert_eq!(pairs, lags);
        assert_eq!(pages.read_range(0, raw.len())?, raw);
        Ok(())
    }
}
