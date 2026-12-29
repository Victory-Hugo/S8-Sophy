//! Borrowed, postorder tree view for consumers that finish one tree at a time.
use super::{Node, Tree, visit_parallel, visit_topologies};
use anyhow::Result;
use sophy_model::Context;
use std::path::Path;

pub type PackedNode = Node;

#[derive(Clone, Copy, Debug)]
pub struct PackedTree<'a> {
    pub state: i128,
    pub nodes: &'a [PackedNode],
}
impl<'a> PackedTree<'a> {
    pub fn children(&self, i: usize) -> &'a [usize] {
        &self.nodes[i].children
    }
    pub fn label(&self, i: usize) -> &'a str {
        &self.nodes[i].label
    }
    pub fn node_attrs(&self, i: usize) -> impl ExactSizeIterator<Item = &'a str> + Clone + 'a {
        self.nodes[i].node_attrs.iter().map(String::as_str)
    }
    pub fn edge_attrs(&self, i: usize) -> impl ExactSizeIterator<Item = &'a str> + Clone + 'a {
        self.nodes[i].edge_attrs.iter().map(String::as_str)
    }
}
pub fn visit_packed(
    path: &Path,
    ctx: &Context,
    threads: usize,
    max_bytes: u64,
    attrs: bool,
    mut f: impl FnMut(usize, PackedTree<'_>) -> Result<()>,
) -> Result<usize> {
    let forward = |i, tree: Tree| {
        f(
            i,
            PackedTree {
                state: tree.state,
                nodes: &tree.nodes,
            },
        )
    };
    if attrs {
        visit_parallel(path, ctx, threads, max_bytes, forward)
    } else {
        visit_topologies(path, ctx, threads, max_bytes, forward)
    }
}
