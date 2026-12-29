//! Borrowed postorder tree view. Per-node payloads are cumulative endpoints
//! in flat child and metadata arrays. Leaf labels stay in the input dictionary.
use super::{Record, Taxa, decode_into, records};
use anyhow::{Result, ensure};
use sophy_model::Context;
use std::path::Path;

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
    fn parse<const ATTRS: bool>(&mut self, rec: Record<'_>, taxa: &mut Taxa) -> Result<()> {
        self.reset::<ATTRS>(taxa.names.len());
        decode_into::<false, ATTRS, true>(rec, taxa, |_, _, _| Ok(()), self)?;
        Ok(())
    }
}

/// Deliver a tree valid until the callback returns. Disabling attributes also
/// omits internal labels. All delimiters and branch lengths are still checked.
pub fn visit_packed(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    attrs: bool,
    mut f: impl FnMut(usize, PackedTree<'_>) -> Result<()>,
) -> Result<usize> {
    ensure!((1..=1024).contains(&threads), "invalid parser thread count");
    ensure!(max_bytes > 0, "empty tree memory budget");
    let mut arena = Arena::default();
    records(path, ctx, max_bytes, |rec, taxa| {
        if attrs {
            arena.parse::<true>(rec, taxa)?
        } else {
            arena.parse::<false>(rec, taxa)?
        }
        f(rec.index, arena.view(rec.raw, rec.state, taxa))
    })
}
