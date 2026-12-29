//! Match only the requested rooted clades in linear space.
//!
//! A clade of the target occupies a consecutive interval of its DFS leaf
//! order. Since every tip in a sample is unique, min, max and cardinality
//! prove *exactly* that a sample subtree covers that interval. This also
//! handles child permutations and arbitrary changes inside a matched clade.
use crate::clades::{Catalog, Id, Layout, NONE};
use crate::topology::Target;
use anyhow::{Result, ensure};
use sophy_io::newick::Tree;
use std::collections::HashMap;

#[derive(Clone, Copy)]
struct Span {
    lo: Id,
    hi: Id,
    size: Id,
}
impl Span {
    fn singleton(tip: Id) -> Self {
        Self {
            lo: tip,
            hi: tip,
            size: 1,
        }
    }
    fn merge(&mut self, rhs: Self) {
        self.lo = self.lo.min(rhs.lo);
        self.hi = self.hi.max(rhs.hi);
        self.size += rhs.size;
    }
}
pub(crate) struct Matcher {
    ranks: Vec<Id>,
    spans: HashMap<(Id, Id, Id), Id>,
    detect_sa: bool,
}
impl Matcher {
    pub fn new(cat: &Catalog, target: &Target, detect_sa: bool) -> Self {
        let mut ranks = vec![NONE; cat.names.len()];
        let mut spans = HashMap::with_capacity(target.layout.ids.len() - ranks.len());
        let mut next = 0;
        for &id in &target.layout.ids {
            let item = &cat[id];
            if item.leaf() {
                ranks[id as usize] = next;
                next += 1;
            } else {
                spans.insert((next - item.size as Id, next - 1, item.ancestor), id);
            }
        }
        Self {
            ranks,
            spans,
            detect_sa,
        }
    }
    pub fn map(&self, cat: &Catalog, target: &Target, tree: &Tree, fixed: bool) -> Result<Layout> {
        let len = tree.nodes.len();
        ensure!(len > 0, "empty posterior tree");
        let same_len = len == target.tree.nodes.len();
        ensure!(
            !fixed || same_len,
            "--fixed-topology mismatch: node count {len} instead of {}",
            target.tree.nodes.len()
        );
        let mut layout = Layout::shape(tree, self.ranks.len())?;
        // A fixed tree sampler usually preserves node order as well. Check
        // every arity, child, tip and direct-ancestor status before reusing it.
        if same_len
            && tree
                .nodes
                .iter()
                .zip(&target.tree.nodes)
                .all(|(node, other)| {
                    node.children == other.children
                        && (!node.children.is_empty()
                            || node.label == other.label
                                && (!self.detect_sa
                                    || (node.length.abs() < 1e-16) == (other.length.abs() < 1e-16)))
                })
        {
            layout.ids.copy_from_slice(&target.layout.ids);
            layout.tips.copy_from_slice(&target.layout.tips);
            return Ok(layout);
        }
        let mut spans: Vec<Span> = Vec::with_capacity(len);
        for (i, node) in tree.nodes.iter().enumerate() {
            if node.children.is_empty() {
                let id = cat.tip(&node.label)?;
                let previous = &mut layout.tips[id as usize];
                ensure!(*previous == usize::MAX, "duplicate leaf");
                *previous = i;
                layout.ids[i] = id;
                spans.push(Span::singleton(self.ranks[id as usize]));
            } else {
                ensure!(
                    node.children.len() >= 2,
                    "unary nodes repeat a descendant set"
                );
                let mut span = spans[node.children[0]];
                let mut ancestor = NONE;
                for (index, &child) in node.children.iter().enumerate() {
                    if index > 0 {
                        span.merge(spans[child]);
                    }
                    if self.detect_sa
                        && tree.nodes[child].children.is_empty()
                        && tree.nodes[child].length.abs() < 1e-16
                    {
                        ensure!(
                            ancestor == NONE,
                            "multiple zero-length tips on one node; specify --no-sa for an ordinary polytomy"
                        );
                        ancestor = layout.ids[child];
                    }
                }
                if span.hi - span.lo + 1 == span.size
                    && let Some(&id) = self.spans.get(&(span.lo, span.hi, ancestor))
                {
                    layout.ids[i] = id;
                }
                ensure!(
                    !fixed || layout.ids[i] != NONE,
                    "--fixed-topology mismatch at postorder node {}: different clade or sampled ancestor",
                    i + 1
                );
                spans.push(span);
            }
        }
        ensure!(
            layout.tips.iter().all(|&i| i != usize::MAX),
            "missing leaf; posterior and target taxon sets differ"
        );
        Ok(layout)
    }
}
