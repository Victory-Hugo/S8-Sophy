//! Posterior draws partitioned by contiguous target postorder. One sequential
//! pass through the original files supplies every partition. Each partition
//! is read once. The fixed layout stores heights, only the lengths that
//! cross partition boundaries, and sparse unmodified attribute strings.
//! The general layout also records which target clades were present.
//! All floating-point values are binary64, including the MRCA draws.
use crate::clades::{Catalog, Layout};
use crate::collect::Batch;
use crate::options::{Heights, Settings};
use crate::topology::Target;
use crate::traits::{Observations, Schema};
use anyhow::{Context as _, Result, ensure};
use sophy_io::newick::{Node, PackedTree};
use sophy_model::{Compat, Context, Request, Reservation, TempBudget};
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Read, Write};
use std::ops::Range;
use std::path::PathBuf;
use tempfile::TempDir;

const NODE: u32 = 1 << 30;
const EDGE: u32 = 1 << 31;
const INDEX: u32 = NODE - 1;
struct Part {
    path: PathBuf,
    range: Range<usize>,
    buffer: Vec<u8>,
    reserved: Reservation,
}
pub(crate) struct Spool {
    parts: Vec<Part>,
    directory: TempDir,
    capacity: usize,
}
pub(crate) struct Sample<'a> {
    pub tree: &'a PackedTree<'a>,
    pub layout: &'a Layout,
    pub mapped: &'a [usize],
    pub ca: Option<&'a [f64]>,
}
pub(crate) struct Reader<'a> {
    pub target: &'a Target,
    pub opt: &'a Settings,
    pub schema: &'a mut Schema,
    pub ctx: &'a Context,
    pub chains: &'a [crate::selection::Chain],
    pub thin: usize,
    pub n: usize,
}
impl Reader<'_> {
    fn location(&self, mut retained: usize) -> String {
        for chain in self.chains {
            if retained < chain.retained {
                return format!(
                    "chain {}, tree {} (draw partition)",
                    chain.chain,
                    chain.first_index + retained * self.thin + 1
                );
            }
            retained -= chain.retained;
        }
        "posterior draw partition".into()
    }
}
impl Part {
    fn flush(&mut self) -> Result<()> {
        if self.buffer.is_empty() {
            return Ok(());
        }
        self.reserved.grow(self.buffer.len() as u64).context(
            "tree draw partition exceeds temporary space; increase --temp-limit or --memory-limit",
        )?;
        let mut out = OpenOptions::new()
            .append(true)
            .create(true)
            .open(&self.path)
            .context("open tree draw partition")?;
        out.write_all(&self.buffer)
            .context("write tree draw partition")?;
        self.buffer.clear();
        Ok(())
    }
    fn append(&mut self, sample: &Sample<'_>, target: &Target, opt: &Settings) -> Result<()> {
        let out = &mut self.buffer;
        let range = self.range.clone();
        let lengths = opt.compat != Compat::Beastx;
        if opt.fixed {
            for k in range.clone() {
                put_f64(out, sample.layout.heights[sample.mapped[k]]);
            }
            if lengths {
                // All parents follow their children. An internal length can
                // be reconstructed exactly unless its parent is in a later file.
                for k in range.clone() {
                    if target.layout.parent[k] >= range.end {
                        put_f64(out, sample.layout.branch(sample.mapped[k]));
                    }
                }
            }
        }
        let count_pos = out.len();
        put_u32(out, 0);
        let mut count = 0u32;
        for k in range.clone() {
            let i = sample.mapped[k];
            if i == usize::MAX {
                continue;
            }
            let node_attrs = sample.tree.node_attrs(i);
            let edge_attrs = sample.tree.edge_attrs(i);
            let has_node = node_attrs.len() != 0;
            let has_edge = edge_attrs.len() != 0;
            if opt.fixed && !has_node && !has_edge {
                continue;
            }
            count += 1;
            let tag = (k - range.start) as u32
                | if has_node { NODE } else { 0 }
                | if has_edge { EDGE } else { 0 };
            put_u32(out, tag);
            if !opt.fixed {
                put_f64(out, sample.layout.heights[i]);
                if lengths {
                    put_f64(out, sample.layout.branch(i));
                }
            }
            if has_node {
                put_attributes(out, node_attrs)?;
            }
            if has_edge {
                put_attributes(out, edge_attrs)?;
            }
        }
        out[count_pos..count_pos + 4].copy_from_slice(&count.to_le_bytes());
        if let Some(ca) = sample.ca {
            for &h in &ca[range] {
                put_f64(out, h);
            }
        }
        Ok(())
    }

    fn read(&mut self, reader: &mut Reader<'_>, draws: &mut [Observations]) -> Result<()> {
        self.flush()?;
        self.buffer = Vec::new();
        let mut input = BufReader::with_capacity(128 << 10, File::open(&self.path)?);
        let opt = reader.opt;
        let lengths = opt.compat != Compat::Beastx;
        let mut attrs = Node::default();
        let mut h = vec![0.; draws.len()];
        let mut branches = vec![0.; draws.len()];
        for sample in 0..reader.n {
            if sample.is_multiple_of(32) {
                reader.ctx.check()?;
            }
            if opt.fixed {
                for v in &mut h {
                    *v = get_f64(&mut input)?;
                }
                if lengths {
                    for (j, k) in self.range.clone().enumerate() {
                        let p = reader.target.layout.parent[k];
                        branches[j] = if p < self.range.end {
                            h[p - self.range.start] - h[j]
                        } else {
                            get_f64(&mut input)?
                        };
                    }
                }
                let mut remaining = get_u32(&mut input)?;
                let mut next = if remaining > 0 {
                    get_u32(&mut input)?
                } else {
                    u32::MAX
                };
                for (j, draw) in draws.iter_mut().enumerate() {
                    let attached = remaining > 0 && (next & INDEX) as usize == j;
                    if attached {
                        get_attributes(&mut input, next, &mut attrs)?;
                    }
                    draw.observe(
                        attrs.node_attrs.iter().map(String::as_str),
                        attrs.edge_attrs.iter().map(String::as_str),
                        h[j],
                        branches[j],
                        reader.schema,
                        opt,
                    )
                    .with_context(|| reader.location(sample))?;
                    if attached {
                        attrs.node_attrs.clear();
                        attrs.edge_attrs.clear();
                        remaining -= 1;
                        if remaining > 0 {
                            next = get_u32(&mut input)?;
                        }
                    }
                }
                ensure!(remaining == 0, "invalid fixed tree attribute position");
            } else {
                for _ in 0..get_u32(&mut input)? {
                    let tag = get_u32(&mut input)?;
                    let draw = draws
                        .get_mut((tag & INDEX) as usize)
                        .context("invalid draw partition key")?;
                    let height = get_f64(&mut input)?;
                    let length = if lengths { get_f64(&mut input)? } else { 0. };
                    get_attributes(&mut input, tag, &mut attrs)?;
                    draw.observe(
                        attrs.node_attrs.iter().map(String::as_str),
                        attrs.edge_attrs.iter().map(String::as_str),
                        height,
                        length,
                        reader.schema,
                        opt,
                    )
                    .with_context(|| reader.location(sample))?;
                    attrs.node_attrs.clear();
                    attrs.edge_attrs.clear();
                }
                if opt.heights == Heights::Ca {
                    for draw in draws.iter_mut() {
                        draw.observe_ca(get_f64(&mut input)?);
                    }
                }
            }
        }
        ensure!(
            input.read(&mut [0u8; 1])? == 0,
            "extra draws in tree partition"
        );
        drop(input);
        std::fs::remove_file(&self.path)?;
        self.reserved.release(self.reserved.bytes())?;
        Ok(())
    }
}

impl Spool {
    pub fn new(
        req: &Request,
        retained: usize,
        cat: &Catalog,
        target: &Target,
        opt: &Settings,
        groups: &[Batch],
        budget: &TempBudget,
    ) -> Result<Self> {
        ensure!(
            target.layout.ids.len() <= NODE as usize,
            "too many target nodes in draw partition"
        );
        let n = retained as u128;
        let count = target.layout.ids.len() as u128;
        let lengths = opt.compat != Compat::Beastx;
        let mut minimum = n * groups.len() as u128 * 4;
        if opt.fixed {
            minimum += n * count * 8;
            if lengths {
                let crossings = groups
                    .iter()
                    .map(|g| {
                        g.nodes
                            .clone()
                            .filter(|&k| target.layout.parent[k] >= g.nodes.end)
                            .count() as u128
                    })
                    .sum::<u128>();
                minimum += n * crossings * 8;
            }
        } else {
            let matched = if opt.external {
                n * cat.names.len() as u128
            } else {
                target
                    .layout
                    .ids
                    .iter()
                    .map(|&id| cat[id].count as u128)
                    .sum()
            };
            minimum += matched * if lengths { 20 } else { 12 };
            if opt.heights == Heights::Ca {
                minimum += n * count * 8;
            }
        }
        ensure!(
            minimum <= budget.limit() as u128,
            "tree draw partitions need at least {minimum} bytes excluding metadata (temporary space limit {} bytes); increase --temp-limit or --memory-limit",
            budget.limit()
        );
        let directory = tempfile::Builder::new()
            .prefix("sophy-draws-")
            .tempdir_in(&req.temp_dir)?;
        let mut parts = Vec::with_capacity(groups.len());
        for (i, g) in groups.iter().enumerate() {
            parts.push(Part {
                path: directory.path().join(i.to_string()),
                range: g.nodes.clone(),
                buffer: vec![],
                reserved: budget.reserve(0)?,
            });
        }
        // A buffer per group avoids thousands of file descriptors. Flushes
        // open only one private append-only file at a time.
        let capacity = (req.memory_limit as usize / 32 / groups.len()).clamp(512, 512 << 10);
        Ok(Self {
            parts,
            directory,
            capacity,
        })
    }
    pub fn append(&mut self, sample: &Sample<'_>, target: &Target, opt: &Settings) -> Result<()> {
        for part in &mut self.parts {
            part.append(sample, target, opt)?;
            if part.buffer.len() >= self.capacity {
                part.flush()?;
                if part.buffer.capacity() > self.capacity * 2 {
                    part.buffer.shrink_to(self.capacity);
                }
            }
        }
        Ok(())
    }
    pub fn seal(&mut self) -> Result<()> {
        for part in &mut self.parts {
            part.flush()?;
            part.buffer = Vec::new();
        }
        Ok(())
    }
    pub fn read(
        &mut self,
        index: usize,
        reader: &mut Reader<'_>,
        draws: &mut [Observations],
    ) -> Result<()> {
        self.parts[index].read(reader, draws)
    }
    pub fn close(self) -> Result<()> {
        self.directory
            .close()
            .context("clean up tree draw partitions")
    }
}
fn put_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_f64(out: &mut Vec<u8>, v: f64) {
    out.extend_from_slice(&v.to_le_bytes());
}
fn put_attributes<'a>(
    out: &mut Vec<u8>,
    attrs: impl ExactSizeIterator<Item = &'a str>,
) -> Result<()> {
    put_u32(out, attrs.len().try_into()?);
    for text in attrs {
        put_u32(out, text.len().try_into()?);
        out.extend_from_slice(text.as_bytes());
    }
    Ok(())
}
fn get_u32(input: &mut BufReader<File>) -> Result<u32> {
    let mut b = [0; 4];
    input.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}
fn get_f64(input: &mut BufReader<File>) -> Result<f64> {
    let mut b = [0; 8];
    input.read_exact(&mut b)?;
    Ok(f64::from_le_bytes(b))
}
fn get_attributes(input: &mut BufReader<File>, tag: u32, node: &mut Node) -> Result<()> {
    for (mask, attrs) in [(NODE, &mut node.node_attrs), (EDGE, &mut node.edge_attrs)] {
        if tag & mask != 0 {
            for _ in 0..get_u32(input)? {
                let mut raw = vec![0; get_u32(input)? as usize];
                input.read_exact(&mut raw)?;
                attrs.push(String::from_utf8(raw)?);
            }
        }
    }
    Ok(())
}
