//! Exact, external-memory MCC and MSCC selection.
//!
//! A DFS subtree is a contiguous slice of **that sample's** leaf permutation.
//! Store the permutation once and a constant-size descriptor per node. Sorted
//! fingerprints are an index, never an equality test: compare candidate slices
//! by membership, or prove equality by cardinality and a gapless rank interval.
//! A second external sort restores original tree and postorder before summation.
//! This preserves tie-breaking and avoids quadratic bitmaps on comb-shaped trees.
use crate::{
    options::{Settings, Topology},
    selection::{Plan, Source},
};
use anyhow::{Context as _, Result, ensure};
use sophy_io::newick::PackedTree;
use sophy_model::{Context, Reservation, TempBudget};
use std::{
    cmp::Reverse,
    collections::{BinaryHeap, HashMap},
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};
use tempfile::tempfile_in;

#[derive(Debug)]
pub(crate) struct Winner {
    pub index: usize,
    pub source: Source,
    pub score: f64,
    pub peak: u64,
    pub unique: u64,
}

const FAN: usize = 24;
const BUFFER: usize = 16 << 10;
const NONE: u32 = u32::MAX;
const DIRECT: u32 = 1 << 31;
struct Run {
    file: File,
    records: usize,
    _space: Reservation,
}
struct Merge<const N: usize> {
    // Reader space is bounded by FAN * BUFFER.
    readers: Vec<(BufReader<File>, usize, Reservation)>,
    heap: BinaryHeap<Reverse<([u8; N], usize)>>,
}
impl<const N: usize> Merge<N> {
    fn new(runs: Vec<Run>) -> Result<Self> {
        let mut m = Self {
            readers: Vec::with_capacity(runs.len()),
            heap: BinaryHeap::new(),
        };
        for mut run in runs {
            run.file.rewind()?;
            let i = m.readers.len();
            m.readers.push((
                BufReader::with_capacity(BUFFER, run.file),
                run.records,
                run._space,
            ));
            m.fetch(i)?;
        }
        Ok(m)
    }
    fn fetch(&mut self, i: usize) -> Result<()> {
        let (r, n, _) = &mut self.readers[i];
        if *n != 0 {
            let mut key = [0; N];
            r.read_exact(&mut key)?;
            self.heap.push(Reverse((key, i)));
            *n -= 1;
        }
        Ok(())
    }
    fn pop(&mut self) -> Result<Option<[u8; N]>> {
        let Some(Reverse((key, i))) = self.heap.pop() else {
            return Ok(None);
        };
        self.fetch(i)?;
        Ok(Some(key))
    }
}

struct Runs<'a, const N: usize> {
    path: &'a Path,
    budget: &'a TempBudget,
    ctx: &'a Context,
    capacity: usize,
    chunk: Vec<[u8; N]>,
    levels: Vec<Vec<Run>>,
}
impl<'a, const N: usize> Runs<'a, N> {
    fn new(path: &'a Path, budget: &'a TempBudget, ctx: &'a Context, bytes: usize) -> Self {
        Self {
            path,
            budget,
            ctx,
            capacity: (bytes / N).max(1),
            chunk: vec![],
            levels: vec![],
        }
    }
    fn add(&mut self, k: [u8; N]) -> Result<()> {
        if self.chunk.len() == self.capacity {
            self.flush()?
        }
        if self.chunk.len() == self.chunk.capacity() {
            self.chunk
                .try_reserve_exact((self.capacity - self.chunk.len()).min((1 << 20) / N))
                .context("memory limit allocating external run")?;
        }
        self.chunk.push(k);
        Ok(())
    }
    fn merge(&self, runs: Vec<Run>) -> Result<Run> {
        let records = runs.iter().map(|run| run.records).sum::<usize>();
        let space = self.budget.reserve(records as u64 * N as u64)?;
        let mut merge = Merge::<N>::new(runs)?;
        let mut w = BufWriter::with_capacity(BUFFER, tempfile_in(self.path)?);
        for i in 0..records {
            if i % 16384 == 0 {
                self.ctx.check()?;
            }
            w.write_all(&merge.pop()?.context("short external run")?)?;
        }
        Ok(Run {
            file: w.into_inner()?,
            records,
            _space: space,
        })
    }
    fn flush(&mut self) -> Result<()> {
        if self.chunk.is_empty() {
            return Ok(());
        }
        self.ctx.check()?;
        let records = self.chunk.len();
        let space = self.budget.reserve(records as u64 * N as u64)?;
        self.chunk.sort_unstable();
        let mut file = tempfile_in(self.path)?;
        file.write_all(self.chunk.as_flattened())?;
        self.chunk.clear();
        let mut run = Run {
            file,
            records,
            _space: space,
        };
        for depth in 0.. {
            if depth == self.levels.len() {
                self.levels.push(vec![])
            }
            self.levels[depth].push(run);
            if self.levels[depth].len() < FAN {
                break;
            }
            let level = std::mem::take(&mut self.levels[depth]);
            run = self.merge(level)?;
        }
        Ok(())
    }
    fn finish(mut self) -> Result<Merge<N>> {
        self.flush()?;
        self.chunk = vec![];
        let mut runs = std::mem::take(&mut self.levels)
            .into_iter()
            .flatten()
            .collect::<Vec<_>>();
        while runs.len() > FAN {
            runs.sort_unstable_by_key(|r| Reverse(r.records));
            let smallest = runs.split_off(runs.len() - FAN);
            runs.push(self.merge(smallest)?);
        }
        Merge::new(runs)
    }
}

#[derive(Copy, Clone)]
struct Span {
    hash: u64,
    min: u32,
    max: u32,
    size: u32,
}
fn hash(id: u32) -> u64 {
    let mut x = u64::from(id).wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

struct Encoder {
    names: HashMap<String, u32>,
    seen: Vec<u32>,
    tips: Vec<u32>,
    stack: Vec<Span>,
    detect_ancestors: bool,
    force_collision: bool,
}
impl Encoder {
    fn new(sa: bool, collide: bool) -> Self {
        Self {
            names: HashMap::new(),
            seen: vec![],
            tips: vec![],
            stack: vec![],
            detect_ancestors: sa,
            force_collision: collide,
        }
    }
    fn tree(&mut self, t: &PackedTree<'_>, index: u32, runs: &mut Runs<28>) -> Result<usize> {
        self.tips.clear();
        self.stack.clear();
        let mut internal = 0_u32;
        for i in 0..t.nodes.len() {
            let children = t.children(i);
            if children.is_empty() {
                let id = if index == 0 {
                    let id = u32::try_from(self.names.len())?;
                    ensure!(
                        id < DIRECT - 1,
                        "leaf count exceeds the external index format"
                    );
                    ensure!(
                        self.names.insert(t.label(i).to_owned(), id).is_none(),
                        "duplicate tip"
                    );
                    self.seen.push(NONE);
                    id
                } else {
                    *self
                        .names
                        .get(t.label(i))
                        .context("posterior tip set changed")?
                };
                ensure!(self.seen[id as usize] != index, "duplicate tip");
                self.seen[id as usize] = index;
                self.stack.push(Span {
                    hash: hash(id),
                    min: id,
                    max: id,
                    size: 1,
                });
                self.tips.push(id);
                continue;
            }
            ensure!(children.len() >= 2, "unary nodes repeat a descendant set");
            let mut s = Span {
                hash: 0,
                min: NONE,
                max: 0,
                size: 0,
            };
            let mut ancestor = NONE;
            for &child in children {
                let item = self.stack[child];
                s.hash ^= item.hash;
                s.min = s.min.min(item.min);
                s.max = s.max.max(item.max);
                s.size += item.size;
                if self.detect_ancestors && item.size == 1 && t.nodes[child].length.abs() < 1e-16 {
                    ensure!(
                        ancestor == NONE,
                        "multiple candidate sampled ancestors; use --no-sa for ordinary tips"
                    );
                    ancestor = item.min;
                }
            }
            self.stack.push(s);
            let first = self.tips.len() as u32 - s.size;
            // A cherry is fully identified by its two extrema. For larger clades,
            // the extrema alone suffice only when every intervening rank is present.
            let direct = !self.force_collision && (s.size == 2 || s.max - s.min + 1 == s.size);
            let key = if direct {
                (s.min as u64) << 32 | s.max as u64
            } else if self.force_collision {
                0
            } else {
                s.hash
            };
            let size = if direct { s.size | DIRECT } else { s.size };
            let mut record = [0; 28];
            record[..8].copy_from_slice(&key.to_be_bytes());
            for (dest, n) in record[8..]
                .as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip([size, ancestor, index, internal, first])
            {
                dest.copy_from_slice(&n.to_be_bytes())
            }
            runs.add(record)?;
            internal += 1;
        }
        ensure!(
            self.tips.len() == self.names.len() && internal > 0,
            "missing tips or no internal nodes"
        );
        Ok(internal as usize)
    }
}
fn word(s: &[u8]) -> u32 {
    u32::from_be_bytes(s[..4].try_into().unwrap())
}

struct Verifier {
    tape: File,
    width: usize,
    marks: Vec<u32>,
    generation: u32,
    bytes: Vec<u8>,
}
impl Verifier {
    fn read(&mut self, r: &[u8; 28]) -> Result<()> {
        let n = word(&r[8..]) as usize;
        let offset = word(&r[16..]) as u64 * self.width as u64 + word(&r[24..]) as u64;
        self.bytes.resize(n * 4, 0);
        self.tape.seek(SeekFrom::Start(offset * 4))?;
        self.tape.read_exact(&mut self.bytes)?;
        Ok(())
    }
    fn mark(&mut self, r: &[u8; 28]) -> Result<()> {
        self.read(r)?;
        if self.generation == NONE {
            self.marks.fill(0);
            self.generation = 0
        }
        self.generation += 1;
        for b in self.bytes.as_chunks::<4>().0 {
            self.marks[word(b) as usize] = self.generation;
        }
        Ok(())
    }
    fn matches(&mut self, r: &[u8; 28]) -> Result<bool> {
        self.read(r)?;
        Ok(self
            .bytes
            .as_chunks::<4>()
            .0
            .iter()
            .all(|b| self.marks[word(b) as usize] == self.generation))
    }
    fn count(&mut self, mut group: &mut [[u8; 28]], counts: &mut Runs<12>) -> Result<u64> {
        let mut unique = 0;
        while !group.is_empty() {
            unique += 1;
            let mut end = group.len();
            if end > 1 && word(&group[0][8..]) & DIRECT == 0 {
                self.mark(&group[0])?;
                let mut i = 1;
                while i < end {
                    if self.matches(&group[i])? {
                        i += 1
                    } else {
                        end -= 1;
                        group.swap(i, end)
                    }
                }
            }
            let freq = u32::try_from(end)?.to_be_bytes();
            for x in &group[..end] {
                let mut record = [0; 12];
                record[..8].copy_from_slice(&x[16..24]);
                record[8..].copy_from_slice(&freq);
                counts.add(record)?;
            }
            group = &mut group[end..];
        }
        Ok(unique)
    }
}

pub(crate) fn winner(plan: &mut Plan<'_>, opt: &Settings) -> Result<Winner> {
    select(plan, opt, false, None)
}
fn select(
    plan: &mut Plan<'_>,
    opt: &Settings,
    collide: bool,
    chunk: Option<usize>,
) -> Result<Winner> {
    ensure!(
        matches!(opt.topology, Topology::Mcc | Topology::Mscc),
        "external selection requires mcc or mscc"
    );
    let r = plan.req;
    let n = plan.count;
    let ctx = plan.ctx;
    ensure!(
        n > 0 && n < u32::MAX as usize,
        "external selection requires 1..2^32-2 retained trees"
    );
    let budget = TempBudget::new(r)?;
    let mut reserved = budget.reserve(0)?;
    let mut encoder = Encoder::new(opt.sampled_ancestors, collide);
    let block = chunk.unwrap_or_else(|| (r.memory_limit / 5).min(256 << 20) as usize);
    let mut runs = Runs::<28>::new(&r.temp_dir, &budget, ctx, block);
    let mut tape = BufWriter::with_capacity(BUFFER, tempfile_in(&r.temp_dir)?);
    let mut sources = Vec::new();
    let readers = n as u64 * 128 + 2_097_152;
    ensure!(
        readers <= r.memory_limit,
        "external merge readers require at least {readers} bytes (memory limit {})",
        r.memory_limit
    );
    let mut records = 0;
    plan.packed("External clade index", false, |source, t| {
        let working=t.nodes.len() as u64 * 256 + n as u64 * 128;
        ensure!(
            working <= r.memory_limit / 2,
            "external tree and source table need {working} bytes, requiring --memory-limit {} or more with merge buffers",working*2
        );
        let count = encoder.tree(&t, u32::try_from(sources.len())?, &mut runs)?;
        if sources.is_empty() {
            // All samples share L tips, even when the number of internal
            // nodes varies. At least one root record per tree is necessary.
            let width = encoder.tips.len() as u128;
            let minimum = (4 * width + 28) * n as u128;
            let binary = (4 * width + 80 * (width - 1)) * n as u128;
            ensure!(
                minimum <= budget.limit() as u128,
                "external leaf order and roots need at least {minimum} bytes (temporary space limit {}); allow up to {binary} bytes for binary trees and overlapping sorts; check --temp-limit and --temp-dir", budget.limit()
            );
        }
        records += count;
        sources.push((source, count));
        reserved.grow(4 * encoder.tips.len() as u64)?;
        for id in &encoder.tips {
            tape.write_all(&id.to_be_bytes())?
        }
        Ok(())
    })?;
    ensure!(
        n == sources.len(),
        "input changed during external selection"
    );
    let width = encoder.tips.len();
    drop(encoder);
    let mut sorted = runs.finish()?;
    let mut v = Verifier {
        tape: tape.into_inner()?,
        width,
        marks: vec![0; width],
        generation: 0,
        bytes: vec![],
    };
    let mut counts = Runs::<12>::new(&r.temp_dir, &budget, ctx, block);
    let mut group: Vec<[u8; 28]> = Vec::new();
    let mut unique = 0;
    let mut total = 0u64;
    while let Some(key) = sorted.pop()? {
        if total.is_multiple_of(16384) {
            ctx.update("External clade frequencies", total, Some(records as u64))?
        }
        if group.first().is_some_and(|first| first[..16] != key[..16]) {
            unique += v.count(&mut group, &mut counts)?;
            group.clear();
        }
        ensure!(
            (group.len() as u64 + 1) * 64 <= r.memory_limit / 4,
            "memory limit exceeded by a single clade collision group"
        );
        group.push(key);
        total += 1;
    }
    unique += v.count(&mut group, &mut counts)?;
    ctx.update("External clade frequencies", total, Some(records as u64))?;
    drop(sorted);
    drop(v);
    drop(reserved);
    let mut by_tree = counts.finish()?;
    let mut chosen = None;
    let mut best = f64::NEG_INFINITY;
    for (i, (source, nodes)) in sources.into_iter().enumerate() {
        if i % 32 == 0 {
            ctx.update("External tree scores", i as u64, Some(n as u64))?
        }
        let mut score = 0.;
        for k in 0..nodes {
            let key = by_tree.pop()?.context("missing clade frequency")?;
            ensure!(
                word(&key) as usize == i && word(&key[4..]) as usize == k,
                "invalid clade position"
            );
            let p = word(&key[8..]) as f64 / n as f64;
            score += if opt.topology == Topology::Mscc {
                p
            } else {
                p.ln()
            };
        }
        if score > best {
            chosen = Some((i, source));
            best = score;
        }
    }
    ensure!(by_tree.pop()?.is_none(), "extra clade frequency");
    ctx.update("External tree scores", n as u64, Some(n as u64))?;
    let (index, source) = chosen.context("no candidate")?;
    Ok(Winner {
        index,
        source,
        score: best,
        peak: budget.peak(),
        unique,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sophy_model::{Action, Request};
    #[test]
    fn hierarchical_merge_and_collision_verification() -> Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("set.trees");
        let mut s = String::new();
        for i in 0..40 {
            let tree = if i % 3 == 0 {
                "((A,C),(B,D));"
            } else if i % 2 == 0 {
                "((A,B),(C,D));"
            } else {
                "((D,C),(B,A));"
            };
            s.push_str(tree);
        }
        std::fs::write(&p, s)?;
        for mode in ["mcc", "mscc"] {
            let mut r = Request {
                temp_dir: d.path().into(),
                inputs: vec![p.clone()],
                threads: 1,
                memory_limit: 1 << 25,
                burnin: Some(sophy_model::Burnin::Samples(0)),
                action: Action::Annotate,
                ..Default::default()
            };
            r.options.insert("topology".into(), mode.into());
            let opt = Settings::read(&r)?;
            let c = Context::default();
            for collision in [false, true] {
                let mut plan = Plan::new(&r, &c)?;
                let w = select(&mut plan, &opt, collision, Some(28))?;
                assert_eq!(w.index, 1);
                assert_eq!(w.source.index, 1);
                assert_eq!(w.unique, 5);
                assert!(w.peak > 0);
                let p = 26. / 40.0_f64;
                assert_eq!(
                    w.score,
                    if mode == "mcc" {
                        2. * p.ln()
                    } else {
                        2. * p + 1.
                    }
                );
            }
            r.temp_limit = 12;
            let mut plan = Plan::new(&r, &c)?;
            assert!(winner(&mut plan, &opt).is_err());
            assert_eq!(d.path().read_dir()?.count(), 1);
        }
        Ok(())
    }
}
