//! Geometry shared between a retained target and a borrowed parser arena.
use sophy_io::newick::{PackedTree, Tree};

pub(crate) trait View {
    fn len(&self) -> usize;
    fn children(&self, i: usize) -> &[usize];
    fn label(&self, i: usize) -> &str;
    fn length(&self, i: usize) -> f64;
}
impl View for Tree {
    fn len(&self) -> usize {
        self.nodes.len()
    }
    fn children(&self, i: usize) -> &[usize] {
        &self.nodes[i].children
    }
    fn label(&self, i: usize) -> &str {
        &self.nodes[i].label
    }
    fn length(&self, i: usize) -> f64 {
        self.nodes[i].length
    }
}
impl View for PackedTree<'_> {
    fn len(&self) -> usize {
        self.nodes.len()
    }
    fn children(&self, i: usize) -> &[usize] {
        self.children(i)
    }
    fn label(&self, i: usize) -> &str {
        self.label(i)
    }
    fn length(&self, i: usize) -> f64 {
        self.nodes[i].length
    }
}
