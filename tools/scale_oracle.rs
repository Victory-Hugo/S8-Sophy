//! Independent exhaustive oracle for tools/workload.rs, restricted to that dialect.
//! Exact packed permutations and bounded anonymous sort shards. No production
//! tree parsers, identity indices, scoring, or statistical helpers are used.
use serde_json::{Value, json};
use std::{
    env,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Seek, SeekFrom, Write},
    path::Path,
};
use tempfile::tempfile_in;

#[derive(Default, Clone, Copy)]
struct Node {
    children: Option<(usize, usize)>,
    parent: usize,
    size: u32,
    tag: u32,
    label: usize,
    length: f64,
    rate: f64,
    height: f64,
}

fn integer(s: &mut &[u8]) -> usize {
    let mut n = 0;
    let start = s.len();
    while let Some(&b) = s.first() {
        if !b.is_ascii_digit() {
            break;
        }
        n = n * 10 + (b - b'0') as usize;
        *s = &s[1..];
    }
    assert_ne!(start, s.len());
    n
}

fn decimal(s: &mut &[u8]) -> f64 {
    let mut n = integer(s);
    assert_eq!(s[0], b'.');
    for &c in &s[1..7] {
        assert!(c.is_ascii_digit());
        n = n * 10 + usize::from(c - b'0');
    }
    *s = &s[7..];
    n as f64 / 1e6
}

fn leaf_tag(i: usize) -> u32 {
    let mut z = i as u32;
    z = (z ^ (z >> 16)).wrapping_mul(0x7feb_352d);
    z = (z ^ (z >> 15)).wrapping_mul(0x846c_a68b);
    z ^ (z >> 16)
}

fn add(tree: &mut Vec<Node>, stack: &mut Vec<usize>, label: usize) {
    let node = if label == 0 {
        let r = stack.pop().unwrap();
        let l = stack.pop().unwrap();
        tree[l].parent = tree.len();
        tree[r].parent = tree.len();
        Node {
            children: Some((l, r)),
            size: tree[l].size + tree[r].size,
            tag: tree[l].tag.wrapping_add(tree[r].tag),
            ..Default::default()
        }
    } else {
        Node {
            label,
            size: 1,
            tag: leaf_tag(label),
            ..Default::default()
        }
    };
    stack.push(tree.len());
    tree.push(node);
}

struct Samples {
    source: BufReader<File>,
    line: Vec<u8>,
    tips: usize,
    nodes: Vec<Node>,
    tips_at: Vec<usize>,
    stack: Vec<usize>,
}

impl Samples {
    fn open(path: &str, tips: usize, burn: usize) -> Self {
        let mut source = BufReader::with_capacity(2 << 20, File::open(path).unwrap());
        let mut line = Vec::new();
        // The independent stream witness separately validates this whole header.
        for _ in 0..8 + tips * 2 + burn {
            line.clear();
            assert!(source.read_until(b'\n', &mut line).unwrap() > 0);
        }
        Self {
            source,
            line,
            tips,
            nodes: Vec::with_capacity(tips * 2),
            tips_at: vec![usize::MAX; tips + 1],
            stack: vec![],
        }
    }
    fn next(&mut self, index: usize) {
        self.line.clear();
        self.source.read_until(b'\n', &mut self.line).unwrap();
        let mut s = self.line.strip_prefix(b"tree STATE_").unwrap();
        assert_eq!(integer(&mut s), index * 1000);
        s = s.strip_prefix(b" = [&R] ").unwrap();
        self.stack.clear();
        self.nodes.clear();
        self.tips_at.fill(usize::MAX);
        let mut opens = 0;
        let mut commas = 0;
        while s[0] != b';' {
            let id = match s[0] {
                b'(' => {
                    opens += 1;
                    s = &s[1..];
                    continue;
                }
                b',' => {
                    commas += 1;
                    s = &s[1..];
                    continue;
                }
                b')' => {
                    s = &s[1..];
                    0
                }
                _ => {
                    let id = integer(&mut s);
                    assert!(id > 0 && self.tips_at[id] == usize::MAX);
                    self.tips_at[id] = self.nodes.len();
                    id
                }
            };
            add(&mut self.nodes, &mut self.stack, id);
            let node = self.nodes.last_mut().unwrap();
            s = s.strip_prefix(b"[&rate=").unwrap();
            node.rate = decimal(&mut s);
            s = s.strip_prefix(b"]").unwrap();
            if s[0] == b':' {
                s = &s[1..];
                node.length = decimal(&mut s);
            } else {
                assert_eq!(s, b";\n");
            }
        }
        let t = &mut self.nodes;
        assert_eq!(self.stack.len(), 1);
        assert_eq!((opens, commas), (self.tips - 1, self.tips - 1));
        let root = t.len() - 1;
        assert_eq!(root, 2 * self.tips - 2);
        assert_eq!(t[root].size as usize, self.tips);
        t[root].parent = root;
        let mut top = 0f64;
        for i in (0..root).rev() {
            t[i].height = t[t[i].parent].height + t[i].length;
            if t[i].children.is_none() {
                top = top.max(t[i].height)
            }
        }
        for node in t.iter_mut() {
            node.height = top - node.height;
        }
    }
}

// These constants are mirrored by the runner's oracle_plan(). No disk record
// is a proof of equality. Tags only narrow the direct membership comparisons.
const SHARD_BITS: u32 = 7;
const SHARDS: usize = 1 << SHARD_BITS;
const WRITE_BUFFER: usize = 64 << 10;
const READ_BUFFER: usize = 1 << 20;
const ENTRY_BYTES: usize = 16;
const SORT_RECORDS: usize = (128 << 20) / ENTRY_BYTES;

// Store zero-based labels, including bits spanning two words. The extra zero
// word permits a uniform two-word read even at the end of the last tree.
struct Tape {
    words: Vec<u64>,
    bits: usize,
    mask: u64,
    len: usize,
}
impl Tape {
    fn new(tips: usize, n: usize) -> Self {
        let bits = (tips - 1).ilog2() as usize + 1;
        let count = tips.checked_mul(n).unwrap().checked_mul(bits).unwrap();
        Self {
            words: vec![0; count.div_ceil(64) + 1],
            bits,
            mask: (1 << bits) - 1,
            len: 0,
        }
    }
    fn push(&mut self, label: usize) {
        let id = (label - 1) as u64;
        assert!(id <= self.mask);
        let bit = self.len * self.bits;
        let (i, shift) = (bit >> 6, bit & 63);
        self.words[i] |= id << shift;
        if shift + self.bits > 64 {
            self.words[i + 1] |= id >> (64 - shift);
        }
        self.len += 1;
    }
    fn leaves(&self, e: Entry) -> impl Iterator<Item = usize> + '_ {
        let start = e.start as usize;
        let end = start + e.size as usize;
        assert!(end <= self.len);
        (start..end).map(|i| {
            let bit = i * self.bits;
            let word = bit >> 6;
            let pair = (self.words[word] as u128) | ((self.words[word + 1] as u128) << 64);
            ((pair >> (bit & 63)) as u64 & self.mask) as usize
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(C)]
struct Entry {
    tag: u32,
    size: u32,
    start: u32,
    ordinal: u32,
}
const _: () = assert!(size_of::<Entry>() == ENTRY_BYTES);
impl Entry {
    fn key(self) -> u64 {
        (self.tag as u64) << 32 | self.size as u64
    }
    fn shard(self) -> usize {
        (self.tag >> (32 - SHARD_BITS)) as usize
    }
    fn bytes(self) -> [u8; ENTRY_BYTES] {
        ((self.key() as u128) | ((self.start as u128) << 64) | ((self.ordinal as u128) << 96))
            .to_le_bytes()
    }
    fn decode(bytes: [u8; ENTRY_BYTES]) -> Self {
        let value = u128::from_le_bytes(bytes);
        Self {
            size: value as u32,
            tag: (value >> 32) as u32,
            start: (value >> 64) as u32,
            ordinal: (value >> 96) as u32,
        }
    }
}

struct Counts<'a> {
    tape: &'a Tape,
    freq: Vec<u16>,
    marks: Vec<u32>,
    matches: Vec<u32>,
    unique: usize,
    n: usize,
    passes: usize,
}
impl<'a> Counts<'a> {
    fn new(tape: &'a Tape, tips: usize, n: usize) -> Self {
        Self {
            tape,
            freq: vec![0; (tips - 1) * n],
            marks: vec![u32::MAX; tips],
            matches: Vec::with_capacity(n),
            unique: 0,
            n,
            passes: 0,
        }
    }
    fn mark(&mut self, first: Entry) {
        self.matches.clear();
        self.matches.push(first.ordinal);
        // A shard-local index would alias old marks on every shard boundary.
        for id in self.tape.leaves(first) {
            self.marks[id] = first.ordinal;
        }
    }
    fn consider(&mut self, first: Entry, candidate: Entry) {
        if self.freq[candidate.ordinal as usize] == 0
            && self
                .tape
                .leaves(candidate)
                .all(|id| self.marks[id] == first.ordinal)
        {
            self.matches.push(candidate.ordinal);
        }
    }
    fn assign(&mut self) {
        assert!(self.matches.len() <= self.n);
        self.unique += 1;
        for &i in &self.matches {
            self.freq[i as usize] = self.matches.len() as u16;
        }
    }
    fn sorted(&mut self, entries: &mut [Entry]) {
        entries.sort_unstable_by_key(|e| e.key());
        let mut start = 0;
        while start < entries.len() {
            let mut end = start + 1;
            while end < entries.len() && entries[end].key() == entries[start].key() {
                end += 1;
            }
            if end == start + 1 {
                self.unique += 1;
                self.freq[entries[start].ordinal as usize] = 1;
            } else {
                for index in start..end {
                    let first = entries[index];
                    if self.freq[first.ordinal as usize] > 0 {
                        continue;
                    }
                    self.mark(first);
                    for &e in &entries[index + 1..end] {
                        self.consider(first, e);
                    }
                    self.assign();
                }
            }
            start = end;
        }
    }
    // Oversized single-key collisions cannot be split by any remaining key bit.
    // Revisit the same anonymous file once for each unassigned exact clade.
    fn collision(&mut self, file: &mut File, key: u64, mut remaining: usize) {
        while remaining != 0 {
            self.passes += 1;
            let mut anchor = None;
            read_entries(file, |e| {
                if e.key() != key || self.freq[e.ordinal as usize] != 0 {
                    return;
                }
                if let Some(first) = anchor {
                    self.consider(first, e);
                } else {
                    anchor = Some(e);
                    self.mark(e);
                }
            });
            assert!(anchor.is_some());
            remaining -= self.matches.len();
            self.assign();
        }
    }
    // In a skewed shard split on a bit that is known to differ. The two passes
    // reuse one sort buffer and never duplicate any records on disk.
    fn bucket(
        &mut self,
        file: &mut File,
        entries: &mut Vec<Entry>,
        limit: usize,
        mask: u64,
        value: u64,
    ) {
        self.passes += 1;
        entries.clear();
        let mut lo = u64::MAX;
        let mut hi = u64::MIN;
        let mut count = 0usize;
        read_entries(file, |e| {
            let key = e.key();
            if key & mask == value {
                lo = lo.min(key);
                hi = hi.max(key);
                count += 1;
                if entries.len() < limit {
                    entries.push(e);
                }
            }
        });
        if count <= limit {
            self.sorted(entries);
        } else if lo == hi {
            self.collision(file, lo, count);
        } else {
            let bit = 1u64 << (lo ^ hi).ilog2();
            self.bucket(file, entries, limit, mask | bit, value);
            self.bucket(file, entries, limit, mask | bit, value | bit);
        }
    }
}

fn record_count(file: &File) -> usize {
    let bytes = usize::try_from(file.metadata().unwrap().len()).unwrap();
    assert_eq!(bytes % ENTRY_BYTES, 0);
    bytes / ENTRY_BYTES
}

fn read_entries(file: &mut File, mut visit: impl FnMut(Entry)) {
    let n = record_count(file);
    file.rewind().unwrap();
    let mut input = BufReader::with_capacity(READ_BUFFER, file);
    for _ in 0..n {
        let mut bytes = [0; ENTRY_BYTES];
        input.read_exact(&mut bytes).unwrap();
        visit(Entry::decode(bytes));
    }
    assert!(input.fill_buf().unwrap().is_empty());
}

#[derive(Debug)]
struct Selection {
    index: usize,
    score: f64,
    unique: usize,
    tape_bytes: usize,
    frequency_bytes: usize,
    spooled: usize,
    largest_shard: usize,
    sort_bytes: usize,
    read_passes: usize,
}

fn winner(input: &str, tips: usize, burn: usize, n: usize, scratch: &Path) -> Selection {
    assert!(
        tips >= 2
            && n > 0
            && n <= u16::MAX as usize
            && n.checked_mul(tips).unwrap() < u32::MAX as usize
    );
    let mut source = Samples::open(input, tips, burn);
    let mut all = Tape::new(tips, n);
    let mut shards: Vec<_> = (0..SHARDS)
        .map(|_| BufWriter::with_capacity(WRITE_BUFFER, tempfile_in(scratch).unwrap()))
        .collect();
    let mut ordinal = 0u32;
    for i in burn..burn + n {
        source.next(i);
        for node in &source.nodes {
            if node.size == 1 {
                all.push(node.label);
            } else {
                let entry = Entry {
                    tag: node.tag,
                    size: node.size,
                    start: all.len as u32 - node.size,
                    ordinal,
                };
                shards[entry.shard()].write_all(&entry.bytes()).unwrap();
                ordinal += 1;
            }
        }
    }
    drop(source);
    assert_eq!(all.len, tips * n);
    assert_eq!(ordinal as usize, (tips - 1) * n);
    let files: Vec<_> = shards
        .into_iter()
        .map(|w| w.into_inner().unwrap())
        .collect();
    let stored = files.iter().map(record_count).sum::<usize>();
    assert_eq!(stored, ordinal as usize);
    let largest = files.iter().map(record_count).max().unwrap();
    let limit = largest.min(SORT_RECORDS);
    let mut entries = Vec::with_capacity(limit);
    let mut counts = Counts::new(&all, tips, n);
    for mut file in files {
        if record_count(&file) != 0 {
            counts.bucket(&mut file, &mut entries, limit, 0, 0);
        }
    }
    let Counts {
        freq,
        unique,
        passes,
        ..
    } = counts;
    let tape_bytes = all.words.len() * 8;
    drop(entries);
    drop(all);
    // Restore the original tree and postorder node order before summing.
    let lookup: Vec<f64> = (0..=n).map(|i| (i as f64 / n as f64).ln()).collect();
    let mut best = f64::NEG_INFINITY;
    let mut chosen = 0;
    for (i, row) in freq.chunks_exact(tips - 1).enumerate() {
        let score = row.iter().map(|&v| lookup[v as usize]).sum::<f64>();
        assert!(score.is_finite());
        if best < score {
            chosen = i + burn;
            best = score;
        }
    }
    Selection {
        index: chosen,
        score: best,
        unique,
        tape_bytes,
        frequency_bytes: freq.len() * 2,
        spooled: stored * ENTRY_BYTES,
        largest_shard: largest * ENTRY_BYTES,
        sort_bytes: limit * ENTRY_BYTES,
        read_passes: passes,
    }
}

struct Target<'a> {
    nodes: Vec<Node>,
    attrs: Vec<&'a str>,
}
fn parse_target(text: &str, tips: usize) -> Target<'_> {
    let (header, tree) = text.split_once("[&R] ").unwrap();
    let mut ids = vec![0usize; tips + 1];
    let mut marked = vec![false; tips + 1];
    for line in header.split_once("Translate").unwrap().1.lines() {
        let l = line.trim().trim_end_matches([',', ';']);
        if l.starts_with("tree ") || l.is_empty() {
            continue;
        }
        let (id, label) = l.split_once(' ').unwrap();
        let num = id.parse::<usize>().unwrap();
        let real = label
            .trim()
            .strip_prefix('T')
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert!(!marked[real] && ids[num] == 0);
        ids[num] = real;
        marked[real] = true;
    }
    assert!(marked[1..].iter().all(|&m| m));
    marked.fill(false);
    let mut stack = vec![];
    let mut nodes = Vec::with_capacity(2 * tips - 1);
    let mut attrs = Vec::with_capacity(2 * tips - 1);
    let mut s = tree;
    while !s.starts_with(';') {
        s = s.trim_start_matches(['(', ',']);
        let (id, more) = s.split_once("[&").unwrap();
        let id = if id == ")" {
            0
        } else {
            let id = ids[id.parse::<usize>().unwrap()];
            assert!(id > 0 && !marked[id]);
            marked[id] = true;
            id
        };
        add(&mut nodes, &mut stack, id);
        let (fields, tail) = more.split_once(']').unwrap();
        attrs.push(fields);
        s = tail;
        if let Some(rest) = s.strip_prefix(':') {
            let stop = rest.find([',', ')']).unwrap();
            nodes.last_mut().unwrap().length = rest[..stop].parse().unwrap();
            s = &rest[stop..]
        }
    }
    assert_eq!(s.trim(), ";\nEnd;");
    assert_eq!(stack.len(), 1);
    assert_eq!(nodes.len(), 2 * tips - 1);
    assert!(marked[1..].iter().all(|&m| m));
    nodes.last_mut().unwrap().parent = nodes.len() - 1;
    Target { nodes, attrs }
}

#[derive(Default)]
struct Diff {
    checked: u64,
    max: f64,
    node: usize,
    field: String,
    expected: f64,
    observed: f64,
}
impl Diff {
    fn check(&mut self, index: usize, key: &str, expected: f64, observed: f64) {
        assert!(observed.is_finite() && expected.is_finite());
        let scaled = (expected - observed).abs() / expected.abs().max(1.);
        assert!(
            scaled <= 1e-10,
            "node {index} field {key}, expected {expected:?}, observed {observed:?}"
        );
        self.checked += 1;
        if scaled > self.max {
            self.node = index;
            self.field = key.to_owned();
            self.max = scaled;
            self.expected = expected;
            self.observed = observed;
        }
    }
}

#[derive(Default)]
struct Series {
    ca: Vec<f64>,
    heights: Vec<f64>,
    lengths: Vec<f64>,
    rates: Vec<f64>,
}

fn fields(text: &str) -> std::collections::BTreeMap<&str, Vec<f64>> {
    let mut out = std::collections::BTreeMap::new();
    let mut rest = text;
    while !rest.is_empty() {
        let (key, value) = rest.split_once('=').unwrap();
        let values = if let Some(tail) = value.strip_prefix('{') {
            let (set, after) = tail.split_once('}').unwrap();
            rest = after.strip_prefix(',').unwrap_or(after);
            set.split(',')
                .map(|x| x.parse().unwrap())
                .collect::<Vec<f64>>()
        } else {
            let (v, after) = value.split_once(',').unwrap_or((value, ""));
            rest = after;
            vec![v.parse().unwrap()]
        };
        assert!(out.insert(key, values).is_none());
    }
    out
}

fn moments(x: &mut [f64]) -> [f64; 6] {
    let n = x.len();
    assert!(n > 0);
    // Pairwise summation provides a different accumulation order.
    fn total(y: &[f64]) -> f64 {
        if y.len() < 16 {
            return y.iter().sum();
        }
        let (l, r) = y.split_at(y.len() / 2);
        total(l) + total(r)
    }
    let mean = total(x) / n as f64;
    x.sort_unstable_by(f64::total_cmp);
    let mid = 0.5 * (x[n / 2] + x[(n - 1) / 2]);
    let size = (n * 95 + 50) / 100;
    let best = x
        .windows(size)
        .min_by(|l, r| (l[size - 1] - l[0]).total_cmp(&(r[size - 1] - r[0])))
        .unwrap();
    [mean, mid, x[0], x[n - 1], best[0], best[size - 1]]
}

fn compare(
    index: usize,
    node: &Node,
    s: &mut Series,
    attributes: &str,
    ca: bool,
    diffs: &mut Diff,
) -> f64 {
    let mut got = fields(attributes);
    let mut verify = |key: &str, values: &[f64]| {
        let seen = got
            .remove(key)
            .unwrap_or_else(|| panic!("missing {key} at node {index}"));
        assert_eq!(seen.len(), values.len());
        for (&v, &a) in values.iter().zip(&seen) {
            diffs.check(index, key, v, a);
        }
    };
    if node.size > 1 {
        verify("posterior", &[s.heights.len() as f64 / s.ca.len() as f64]);
    }
    let mut assigned = None;
    for (prefix, values) in [
        ("height", &mut s.heights),
        ("length", &mut s.lengths),
        ("rate", &mut s.rates),
        ("CAheight", &mut s.ca),
    ] {
        if prefix == "CAheight" && !ca {
            continue;
        }
        let r = moments(values);
        if (prefix == "CAheight" && ca) || (prefix == "height" && !ca) {
            assigned = Some(r[0]);
        }
        if prefix == "CAheight" {
            if r[3] - r[2] <= 1e-10 {
                continue;
            }
            verify("CAheight_mean", &r[0..1]);
        } else {
            verify(prefix, &r[0..1]);
            if r[2] == r[3] {
                continue;
            }
        }
        verify(&format!("{prefix}_median"), &r[1..2]);
        verify(&format!("{prefix}_range"), &r[2..4]);
        verify(&format!("{prefix}_95%_HPD"), &r[4..6]);
    }
    assert!(got.is_empty(), "unexpected attributes {got:?}");
    assigned.unwrap()
}

// MRCA by climbing parents in postorder (independent of production binary lifting).
fn join(t: &[Node], mut a: usize, mut b: usize) -> usize {
    while a != b {
        if a < b {
            a = t[a].parent;
        } else {
            b = t[b].parent;
        }
    }
    a
}

struct Task<'a> {
    path: &'a str,
    tips: usize,
    skip: usize,
    n: usize,
    ca: bool,
    scratch: &'a Path,
}

fn attributes(opt: &Task<'_>, target: &Target<'_>, diff: &mut Diff, chosen: usize) -> u64 {
    let nodes = &target.nodes;
    let per = (5000000 / opt.n).max(1024);
    let mut shards: Vec<_> = nodes
        .chunks(per)
        .map(|_| BufWriter::with_capacity(1 << 19, tempfile_in(opt.scratch).unwrap()))
        .collect();
    let mut sample = Samples::open(opt.path, opt.tips, opt.skip);
    let mut mapped = vec![0usize; nodes.len()];
    for i in opt.skip..opt.skip + opt.n {
        sample.next(i);
        let tree = &sample.nodes;
        for (j, ref_node) in nodes.iter().enumerate() {
            let pos = if let Some((l, r)) = ref_node.children {
                join(tree, mapped[l], mapped[r])
            } else {
                sample.tips_at[ref_node.label]
            };
            mapped[j] = pos;
            let node = &tree[pos];
            let w = &mut shards[j / per];
            w.write_all(&node.height.to_le_bytes()).unwrap();
            // The LCA covers every target leaf. Equal cardinality proves exact
            // set equality even when sibling order and branch heights differ.
            if node.size == ref_node.size {
                let len = tree[node.parent].height - node.height;
                w.write_all(&[1]).unwrap();
                w.write_all(&len.to_le_bytes()).unwrap();
                w.write_all(&node.rate.to_le_bytes()).unwrap();
            } else {
                assert_ne!(i, chosen, "target absent from chosen tree at node {j}");
                w.write_all(&[0]).unwrap();
            }
        }
    }
    drop(sample);
    let mut assigned = Vec::with_capacity(nodes.len());
    let mut bytes = 0;
    for (b, shard) in shards.into_iter().enumerate() {
        let start = per * b;
        let length = per.min(nodes.len() - start);
        let mut f = shard.into_inner().unwrap();
        bytes += f.metadata().unwrap().len();
        f.seek(SeekFrom::Start(0)).unwrap();
        let mut r = BufReader::with_capacity(2 << 20, f);
        let mut values = (0..length).map(|_| Series::default()).collect::<Vec<_>>();
        for _ in 0..opt.n {
            for v in &mut values {
                let mut raw = [0u8; 9];
                r.read_exact(&mut raw).unwrap();
                let h = f64::from_le_bytes(raw[..8].try_into().unwrap());
                v.ca.push(h);
                if raw[8] == 1 {
                    let mut pair = [0u8; 16];
                    r.read_exact(&mut pair).unwrap();
                    v.heights.push(h);
                    v.lengths
                        .push(f64::from_le_bytes(pair[..8].try_into().unwrap()));
                    v.rates
                        .push(f64::from_le_bytes(pair[8..].try_into().unwrap()));
                } else {
                    assert_eq!(raw[8], 0);
                }
            }
        }
        assert!(r.fill_buf().unwrap().is_empty());
        for (i, mut series) in values.into_iter().enumerate() {
            let j = start + i;
            assigned.push(compare(
                j,
                &nodes[j],
                &mut series,
                target.attrs[j],
                opt.ca,
                diff,
            ));
        }
    }
    for (i, node) in nodes.iter().enumerate() {
        diff.check(
            i,
            "serialized_edge",
            assigned[node.parent] - assigned[i],
            node.length,
        );
    }
    bytes
}

fn main() {
    let a = env::args().collect::<Vec<_>>();
    assert_eq!(
        a.len(),
        5,
        "usage: scale_oracle INPUT OUTPUT SUMMARY SCRATCH"
    );
    let summary: Value = serde_json::from_reader(File::open(&a[3]).unwrap()).unwrap();
    let tips = summary["leaves"].as_u64().unwrap() as usize;
    let n = summary["samples"].as_u64().unwrap() as usize;
    let skip = summary["chains"][0]["first_index"].as_u64().unwrap() as usize;
    let mode = summary["settings"]["heights"].as_str().unwrap();
    assert!(matches!(mode, "ca" | "mean"));
    assert_eq!(summary["settings"]["topology"], "mcc");
    assert_eq!(summary["settings"]["compat"], "sophy");
    assert_eq!(summary["chains"][0]["total"], n + skip);
    assert_eq!(summary["chains"][0]["last"]["state"], (n + skip - 1) * 1000);
    let selection = winner(&a[1], tips, skip, n, Path::new(&a[4]));
    let Selection {
        index,
        score,
        unique,
        ..
    } = selection;
    assert_eq!(summary["source"]["index"], index);
    assert_eq!(summary["source"]["state"], 1000 * index);
    assert_eq!(summary["branches"], unique);
    let text = std::fs::read_to_string(&a[2]).unwrap();
    let target = parse_target(&text, tips);
    let mut diff = Diff::default();
    diff.check(0, "mcc_score", score, summary["score"].as_f64().unwrap());
    let opt = Task {
        path: &a[1],
        tips,
        skip,
        n,
        ca: mode == "ca",
        scratch: Path::new(&a[4]),
    };
    let bytes = attributes(&opt, &target, &mut diff, index);
    println!(
        "{}",
        json!({"status":"PASS","samples":n,"tips":tips,"nodes_verified":2*tips-1,
        "conditional_and_ancestor_fields":mode=="ca","clades_verified":unique,
        "candidate_scores_checked":n,"mcc_index":index,"mcc_score":score,"bytes_spooled":bytes+selection.spooled as u64,
        "attribute_bytes_spooled": bytes, "selection_bytes_spooled": selection.spooled,
        "permutation_bytes":selection.tape_bytes,"frequency_bytes":selection.frequency_bytes,
        "sort_shards":SHARDS,"largest_shard_bytes":selection.largest_shard,
        "sort_buffer_bytes":selection.sort_bytes,"shard_read_passes":selection.read_passes,
        "numeric_checks":diff.checked,"max_scaled_error":diff.max,"largest_node":diff.node,
        "largest_field":diff.field,"reference":diff.expected,"actual":diff.observed})
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tag: u32, size: u32, start: u32, ordinal: u32) -> Entry {
        Entry {
            tag,
            size,
            start,
            ordinal,
        }
    }

    #[test]
    fn exact_packed_permutations_across_word_and_16_bit_boundaries() {
        for tips in [
            2, 3, 4, 7, 32, 63, 64, 65, 255, 256, 257, 65535, 65536, 65537, 100000, 131073,
        ] {
            let mut tape = Tape::new(tips, 2);
            for label in (1..=tips).chain((1..=tips).rev()) {
                tape.push(label);
            }
            let first = entry(0, tips as u32, 0, 0);
            let second = entry(0, tips as u32, tips as u32, 1);
            assert!(tape.leaves(first).eq(0..tips));
            assert!(tape.leaves(second).eq((0..tips).rev()));
            if tips == 100000 {
                assert_eq!(tape.bits, 17);
            }
        }
        let edge = entry(u32::MAX, 100000, 900000000, 899990999);
        assert_eq!(Entry::decode(edge.bytes()), edge);
        assert_eq!(edge.shard(), SHARDS - 1);
    }

    #[test]
    fn exact_membership_distinguishes_labels_with_the_same_low_16_bits() {
        let mut tape = Tape::new(100000, 2);
        for id in [1, 2, 65537, 2] {
            tape.push(id);
        }
        let mut counts = Counts::new(&tape, 100000, 2);
        counts.sorted(&mut [entry(7, 2, 0, 0), entry(7, 2, 2, 99999)]);
        assert_eq!(counts.unique, 2);
        assert_eq!((counts.freq[0], counts.freq[99999]), (1, 1));
    }

    #[test]
    fn distinct_sets_survive_tag_collisions_stale_marks_and_recursive_passes() {
        // In shard A, label 2 is marked by the first group. In shard B
        // [3,2] must not match [3,4] despite that leftover mark and equal tag.
        let mut tape = Tape::new(8, 4);
        for id in [1, 2, 2, 1, 3, 4, 3, 2, 4, 3, 2, 3, 4, 5, 6, 3, 4] {
            tape.push(id);
        }
        let tag = 1 << 31;
        let records = [
            entry(1, 2, 0, 0),
            entry(1, 2, 2, 1),
            entry(tag, 2, 4, 2),
            entry(tag, 2, 6, 3),
            entry(tag, 2, 8, 4),
            entry(tag, 2, 10, 5),
            entry(tag, 3, 12, 6),
            entry(tag, 2, 15, 7),
        ];
        let dir = tempfile::tempdir().unwrap();
        let mut a = tempfile_in(dir.path()).unwrap();
        let mut b = tempfile_in(dir.path()).unwrap();
        for e in records {
            let file = if e.shard() == 0 { &mut a } else { &mut b };
            file.write_all(&e.bytes()).unwrap();
        }
        for limit in [1, 2, 3, 5, 6, 8] {
            for reverse in [false, true] {
                let mut counts = Counts::new(&tape, 8, 4);
                let mut buffer = Vec::with_capacity(limit);
                let mut files = [&mut a, &mut b];
                if reverse {
                    files.reverse();
                }
                for file in files {
                    counts.bucket(file, &mut buffer, limit, 0, 0);
                }
                assert_eq!(counts.unique, 4);
                assert_eq!(counts.freq[..8], [2, 2, 3, 2, 3, 2, 1, 3]);
                assert!(counts.freq[8..].iter().all(|&v| v == 0));
                assert_eq!(buffer.capacity(), limit);
                if limit < 5 {
                    assert!(counts.passes > 4);
                }
            }
        }
    }
}
