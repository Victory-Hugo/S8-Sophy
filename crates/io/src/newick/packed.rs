//! Borrowed postorder tree view. Per-node payloads are cumulative endpoints
//! in flat child and metadata arrays. Leaf labels stay in the input dictionary.
use super::{Record, Taxa, decode_into, records};
use anyhow::{Context as _, Result, ensure};
use sophy_model::Context;
use std::{collections::VecDeque, path::Path, sync::mpsc};

#[derive(Clone, Copy, Debug, Default)]
pub struct PackedNode {
    pub length: f64,
    label: usize,
    children_end: usize,
    node_end: usize,
    edge_end: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct PackedTree<'a> {
    pub state: i128,
    pub nodes: &'a [PackedNode],
    names: &'a [String],
    raw: &'a str,
    arena: &'a Arena,
}
impl<'a> PackedTree<'a> {
    #[inline]
    pub fn children(&self, i: usize) -> &'a [usize] {
        let start = if i == 0 {
            0
        } else {
            self.nodes[i - 1].children_end
        };
        &self.arena.children[start..self.nodes[i].children_end]
    }
    #[inline]
    pub fn label(&self, i: usize) -> &'a str {
        let label = self.nodes[i].label;
        if self.children(i).is_empty() {
            &self.names[label]
        } else if label == usize::MAX {
            ""
        } else {
            &self.arena.internal_labels[label]
        }
    }
    #[inline]
    pub fn node_attrs(&self, i: usize) -> impl ExactSizeIterator<Item = &'a str> + Clone + 'a {
        let start = if i == 0 {
            0
        } else {
            self.nodes[i - 1].edge_end
        };
        let raw = self.raw;
        self.arena.attrs[start..self.nodes[i].node_end]
            .iter()
            .map(move |&(start, end)| &raw[start..end])
    }
    #[inline]
    pub fn edge_attrs(&self, i: usize) -> impl ExactSizeIterator<Item = &'a str> + Clone + 'a {
        let raw = self.raw;
        let node = &self.nodes[i];
        self.arena.attrs[node.node_end..node.edge_end]
            .iter()
            .map(move |&(start, end)| &raw[start..end])
    }
}

#[derive(Debug, Default)]
pub(super) struct Arena {
    nodes: Vec<PackedNode>,
    children: Vec<usize>,
    internal_labels: Vec<String>,
    pub(super) attrs: Vec<(usize, usize)>,
    pub(super) prefix: Vec<(usize, usize)>,
    roots: Vec<usize>,
    stack: Vec<(usize, usize)>,
    current: PackedNode,
}
impl Arena {
    fn reset<const ATTRS: bool>(&mut self, leaves: usize) {
        self.nodes.clear();
        self.children.clear();
        self.internal_labels.clear();
        self.attrs.clear();
        self.prefix.clear();
        self.roots.clear();
        self.stack.clear();
        self.current = PackedNode::default();
        let n = leaves.saturating_mul(2);
        self.nodes.reserve(n);
        self.children.reserve(n);
        if ATTRS {
            self.attrs.reserve(n)
        }
    }
    #[inline]
    pub(super) fn open(&mut self, prefix: usize) {
        self.stack.push((self.roots.len(), prefix))
    }
    #[inline]
    fn comments(&mut self, prefix: usize) {
        if prefix != self.prefix.len() {
            self.attrs.extend_from_slice(&self.prefix[prefix..]);
            self.prefix.truncate(prefix);
        }
    }
    #[inline]
    pub(super) fn leaf(&mut self, label: usize, prefix: usize) {
        self.current.label = label;
        self.comments(prefix);
    }
    #[inline]
    pub(super) fn close(&mut self) {
        let (start, prefix) = self.stack.pop().expect("opening depth was checked");
        self.children.extend_from_slice(&self.roots[start..]);
        self.roots.truncate(start);
        self.current.label = usize::MAX;
        self.comments(prefix);
    }
    pub(super) fn label(&mut self, name: String) {
        self.current.label = self.internal_labels.len();
        self.internal_labels.push(name);
    }
    #[inline]
    pub(super) fn begin_edge(&mut self) {
        self.current.node_end = self.attrs.len()
    }
    #[inline]
    pub(super) fn finish(&mut self, length: f64) {
        self.current.length = length;
        self.current.children_end = self.children.len();
        self.current.edge_end = self.attrs.len();
        self.roots.push(self.nodes.len());
        self.nodes.push(self.current);
    }
    fn view<'a>(&'a self, raw: &'a str, state: i128, taxa: &'a Taxa) -> PackedTree<'a> {
        PackedTree {
            state,
            nodes: &self.nodes,
            names: &taxa.names,
            raw,
            arena: self,
        }
    }
    fn bytes(&self) -> u64 {
        fn heap<T>(v: &Vec<T>) -> u64 {
            (v.capacity() as u64).saturating_mul(std::mem::size_of::<T>() as u64)
        }
        heap(&self.nodes)
            + heap(&self.children)
            + heap(&self.internal_labels)
            + heap(&self.attrs)
            + heap(&self.prefix)
            + heap(&self.roots)
            + heap(&self.stack)
            + self
                .internal_labels
                .iter()
                .map(|s| s.capacity() as u64)
                .sum::<u64>()
    }
    fn parse<const ATTRS: bool>(
        &mut self,
        rec: Record<'_>,
        taxa: &mut Taxa,
        limit: u64,
    ) -> Result<()> {
        let per_node = std::mem::size_of::<PackedNode>()
            + std::mem::size_of::<usize>()
            + usize::from(ATTRS) * std::mem::size_of::<(usize, usize)>();
        ensure!(
            (taxa.names.len() as u64).saturating_mul(2 * per_node as u64) <= limit,
            "tree exceeds parser memory budget"
        );
        self.reset::<ATTRS>(taxa.names.len());
        decode_into::<false, ATTRS, true>(rec, taxa, |_, _, _| Ok(()), self)?;
        ensure!(self.bytes() <= limit, "tree exceeds parser memory budget");
        Ok(())
    }
}

/// One owned unit of work. A dictionary is shared until a Translate or a
/// Taxlabels statement replaces it. The buffers are recycled after the
/// consumer returns, including the generation stamps used to detect repeats.
#[derive(Default)]
struct Work {
    text: String,
    arena: Arena,
    taxa: Taxa,
}
impl Work {
    fn bytes(&self) -> u64 {
        self.arena.bytes()
            + self.text.capacity() as u64
            + (self.taxa.seen.capacity() * std::mem::size_of::<usize>()) as u64
    }
    fn assign(&mut self, rec: Record<'_>, source: &Taxa) {
        self.text.clear();
        self.text.reserve_exact(rec.raw.len());
        self.text.push_str(rec.raw);
        self.taxa.namespace = source.namespace.clone();
        self.taxa.seen.resize(source.names.len(), 0);
    }
}

struct Pending {
    index: usize,
    state: i128,
    bytes: u64,
    rx: mpsc::Receiver<Result<Work>>,
}
impl Pending {
    fn release(
        self,
        ctx: &Context,
        f: &mut impl FnMut(usize, PackedTree<'_>) -> Result<()>,
    ) -> Result<Work> {
        ctx.check()?;
        let work = self.rx.recv().context("tree parser stopped")??;
        ctx.check()?;
        f(
            self.index,
            work.arena.view(&work.text, self.state, &work.taxa),
        )?;
        Ok(work)
    }
}

/// Conservatively bound the number of internal labels, child indices,
/// attribute offsets, and temporary stack entries. A literal '(' or '[' in
/// a quoted string can only increase the reservation. Neither marker scan
/// allocates. This also covers unary trees and several comments per node.
fn reservation<const ATTRS: bool>(rec: Record<'_>, taxa: &Taxa) -> u64 {
    let bytes = rec.raw.as_bytes();
    let groups = memchr::memchr_iter(b'(', bytes).count() as u64;
    let comments = if ATTRS {
        memchr::memchr_iter(b'[', bytes).count() as u64
    } else {
        0
    };
    (bytes.len() as u64)
        .saturating_mul(3)
        .saturating_add((taxa.names.len() as u64).saturating_mul(256))
        .saturating_add(groups.saturating_mul(256))
        .saturating_add(comments.saturating_mul(64))
        .saturating_add(taxa.label_bytes as u64)
        .saturating_add(1024)
}

fn run<const ATTRS: bool>(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    mut f: impl FnMut(usize, PackedTree<'_>) -> Result<()>,
) -> Result<usize> {
    let mut serial = Arena::default();
    if threads == 1 {
        return records(path, ctx, max_bytes, |rec, taxa| {
            ctx.check()?;
            serial.parse::<ATTRS>(rec, taxa, max_bytes)?;
            f(rec.index, serial.view(rec.raw, rec.state, taxa))
        });
    }
    // One thread scans and consumes results. Workers never call the consumer
    // or publish progress, and the scope waits for all jobs on cancellation.
    let workers = threads - 1;
    let pool = rayon::ThreadPoolBuilder::new()
        .start_handler(sophy_model::precision::start_worker)
        .num_threads(workers)
        .build()?;
    pool.in_place_scope_fifo(|scope| {
        let mut queue = VecDeque::<Pending>::new();
        let mut used = 0u64;
        let mut consumer_failed = false;
        let count = records(path, ctx, max_bytes, |rec, taxa| {
            ctx.check()?;
            let bytes = reservation::<ATTRS>(rec, taxa);
            // A bare Newick file discovers its labels in the first tree. A
            // large single tree may also fit if processed without a raw copy.
            let direct = !taxa.frozen || bytes > max_bytes;
            let mut recycle = None;
            while !queue.is_empty()
                && (direct || queue.len() >= workers * 3 || used > max_bytes.saturating_sub(bytes))
            {
                let front = queue.pop_front().expect("queue length checked");
                used -= front.bytes;
                consumer_failed = true;
                let work = front.release(ctx, &mut f)?;
                consumer_failed = false;
                if !direct && work.bytes() <= bytes {
                    recycle = Some(work)
                }
            }
            if direct {
                serial.parse::<ATTRS>(rec, taxa, max_bytes)?;
                consumer_failed = true;
                f(rec.index, serial.view(rec.raw, rec.state, taxa))?;
                consumer_failed = false;
                return Ok(());
            }
            if !serial.nodes.is_empty() {
                serial = Arena::default()
            }
            let mut work = recycle.unwrap_or_default();
            work.assign(rec, taxa);
            let (tx, rx) = mpsc::sync_channel(1);
            let Record {
                state,
                index,
                body,
                offset,
                explicit_state,
                ..
            } = rec;
            scope.spawn_fifo(move |_| {
                let result = (|| {
                    ctx.check()?;
                    let r = Record {
                        raw: &work.text,
                        index,
                        state,
                        body,
                        offset,
                        explicit_state,
                        head: 0,
                        after_id: 0,
                    };
                    work.arena
                        .parse::<ATTRS>(r, &mut work.taxa, max_bytes)
                        .with_context(|| {
                            format!("tree record {}, statement at byte {offset}", index + 1)
                        })?;
                    Ok(work)
                })();
                let _ = tx.send(result);
            });
            used += bytes;
            queue.push_back(Pending {
                index,
                state,
                bytes,
                rx,
            });
            Ok(())
        });
        // A later malformed declaration must not hide an earlier worker error.
        // A consumer that has already returned an error cannot be called again.
        if !consumer_failed {
            for item in queue {
                item.release(ctx, &mut f)?;
            }
        }
        count
    })
}

/// Deliver one borrowed tree at a time, in source order. The callback can
/// retain neither the input buffers nor the parser's work queue. Disabling
/// attributes omits internal labels but leaves all syntax checks intact.
pub fn visit_packed(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    attrs: bool,
    f: impl FnMut(usize, PackedTree<'_>) -> Result<()>,
) -> Result<usize> {
    ensure!((1..=1024).contains(&threads), "invalid parser thread count");
    ensure!(max_bytes > 0, "empty tree memory budget");
    if attrs {
        run::<true>(path, ctx, threads, max_bytes, f)
    } else {
        run::<false>(path, ctx, threads, max_bytes, f)
    }
}
