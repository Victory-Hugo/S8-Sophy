//! Exact rooted clade identity, using canonical IDs for observed descendant sets.
//!
//! The representative split of each distinct clade is sufficient to enumerate
//! its leaves even when the posterior contains a deep comb. Fingerprints only
//! select candidates. Matching children prove equality inductively. For a new
//! split the proof checks *every* candidate leaf against the current DFS range.
use anyhow::{Context as _, Result, ensure};
use sophy_io::newick::Tree;
use std::collections::HashMap;
use std::ops::Index;

pub(crate) type Id = u32;
pub(crate) const NONE: Id = Id::MAX;
fn tip_hash(id: Id) -> u64 {
    let mut x = u64::from(id).wrapping_add(0x9e3779b97f4a7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d049bb133111eb);
    x ^ (x >> 31)
}

#[derive(Debug)]
pub(crate) struct Clade {
    pub size: usize,
    pub count: usize,
    pub total_height: f64,
    pub children: Box<[Id]>,
    pub ancestor: Id,
    pub splits: Vec<Box<[Id]>>,
    hash: u64,
    collision: Id,
}
impl Clade {
    pub fn leaf(&self) -> bool {
        self.children.is_empty()
    }
    pub fn supports(&self, n: usize) -> f64 {
        self.count as f64 / n as f64
    }
    pub fn mean(&self) -> Option<f64> {
        (self.count > 0).then(|| self.total_height / self.count as f64)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Catalog {
    pub names: Vec<String>,
    name_to_id: HashMap<String, Id>,
    by_hash: HashMap<u64, Id>,
    pub entries: Vec<Clade>,
    keep_splits: bool,
    detect_sa: bool,
    force_collision: bool,
    pub has_sa: bool,
    pub max_nodes: usize,
    split_bytes: u64,
    memory: u64,
}

impl Index<Id> for Catalog {
    type Output = Clade;
    fn index(&self, index: Id) -> &Self::Output {
        &self.entries[index as usize]
    }
}

impl Catalog {
    pub fn new(keep_splits: bool, detect_sa: bool, memory: u64) -> Self {
        Self {
            keep_splits,
            detect_sa,
            memory,
            ..Self::default()
        }
    }

    pub(crate) fn tip(&self, name: &str) -> Result<Id> {
        self.name_to_id
            .get(name)
            .copied()
            .context("unexpected leaf; posterior and target taxon sets differ")
    }
    fn init(&mut self, t: &Tree) -> Result<()> {
        self.names = t
            .nodes
            .iter()
            .filter(|n| n.children.is_empty())
            .map(|n| n.label.clone())
            .collect();
        self.names.sort_unstable();
        ensure!(
            self.names.len() >= 2,
            "a rooted posterior tree needs at least two taxa"
        );
        ensure!(
            self.names.len() < NONE as usize,
            "too many leaves for clade index"
        );
        self.entries.reserve(2 * self.names.len());
        self.by_hash.reserve(self.names.len());
        for (i, name) in self.names.iter().enumerate() {
            ensure!(!name.is_empty(), "empty tip label");
            ensure!(
                self.name_to_id.insert(name.clone(), i as Id).is_none(),
                "duplicate leaf in first tree"
            );
            self.entries.push(Clade {
                size: 1,
                count: 0,
                total_height: 0.,
                children: Box::default(),
                ancestor: NONE,
                splits: Vec::new(),
                hash: tip_hash(i as Id),
                collision: NONE,
            });
        }
        Ok(())
    }

    /// Index one tree in postorder. User target and reference trees are
    /// indexed with `sample=false` and cannot affect posterior counts.
    pub fn map(&mut self, t: &Tree, sample: bool) -> Result<Layout> {
        self.index(t, sample, true)
    }
    pub fn index(&mut self, t: &Tree, sample: bool, measure: bool) -> Result<Layout> {
        ensure!(!t.nodes.is_empty(), "empty tree");
        self.max_nodes = self.max_nodes.max(t.nodes.len());
        ensure!(
            self.max_nodes as u64 * 256 <= self.memory,
            "tree exceeds memory limit before clade indexing ({} nodes)",
            self.max_nodes
        );
        if self.names.is_empty() {
            self.init(t)?;
        }
        let mut layout = if measure {
            Layout::shape(t, self.names.len())?
        } else {
            // Selection without a minority-clade report only needs exact
            // memberships. Heights are computed on the annotation pass.
            Layout {
                tips: vec![usize::MAX; self.names.len()],
                ids: vec![NONE; t.nodes.len()],
                heights: vec![],
                parent: vec![],
                depths: vec![],
            }
        };
        let mut hashes = vec![0u64; t.nodes.len()];
        let mut first = vec![0usize; t.nodes.len()];
        let mut kids = Vec::<Id>::with_capacity(2);
        for (i, node) in t.nodes.iter().enumerate() {
            let id = if node.children.is_empty() {
                let id = self.tip(&node.label)?;
                ensure!(layout.tips[id as usize] == usize::MAX, "duplicate leaf");
                layout.tips[id as usize] = i;
                first[i] = i;
                hashes[i] = self[id].hash;
                id
            } else {
                ensure!(
                    node.children.len() >= 2,
                    "unary nodes repeat a descendant set; collapse them explicitly"
                );
                let mut start = i;
                let mut size = 0;
                let mut hash = 0u64;
                let mut ancestor = NONE;
                kids.clear();
                for &child in node.children.iter().rev() {
                    ensure!(
                        child + 1 == start,
                        "tree nodes must be in contiguous DFS postorder"
                    );
                    start = first[child];
                    let cid = layout.ids[child];
                    size += self[cid].size;
                    hash ^= hashes[child];
                    if self.detect_sa && self[cid].leaf() && t.nodes[child].length.abs() < 1e-16 {
                        ensure!(
                            ancestor == NONE,
                            "multiple zero-length tips on one node; specify --no-sa for an ordinary polytomy"
                        );
                        ancestor = cid;
                        self.has_sa = true;
                    }
                    kids.push(cid);
                }
                first[i] = start;
                hashes[i] = hash;
                kids.sort_unstable();
                let key = if self.force_collision { 0 } else { hash };
                let head = self.by_hash.get(&key).copied().unwrap_or(NONE);
                let mut candidate = head;
                while candidate != NONE {
                    let item = &self[candidate];
                    if size == item.size
                        && item.ancestor == ancestor
                        && (item.children.as_ref() == kids
                            || item.splits.iter().any(|s| s.as_ref() == kids)
                            || self
                                .leaves(candidate)
                                .all(|tip| (start..i).contains(&layout.tips[tip as usize])))
                    {
                        break;
                    }
                    candidate = item.collision;
                }
                if candidate == NONE {
                    ensure!(
                        self.entries.len() < NONE as usize,
                        "clade ID space exhausted"
                    );
                    candidate = self.entries.len() as Id;
                    self.entries.push(Clade {
                        size,
                        count: 0,
                        total_height: 0.,
                        children: kids.clone().into_boxed_slice(),
                        ancestor,
                        splits: Vec::new(),
                        hash: key,
                        collision: head,
                    });
                    self.by_hash.insert(key, candidate);
                    self.split_bytes += kids.len() as u64 * 4;
                    if self.entries.len().is_multiple_of(1024) {
                        self.check_budget()?;
                    }
                } else if sample && self.keep_splits {
                    let item = &mut self.entries[candidate as usize];
                    if item.children.as_ref() != kids
                        && !item.splits.iter().any(|s| s.as_ref() == kids)
                    {
                        item.splits.push(kids.clone().into_boxed_slice());
                        self.split_bytes += kids.len() as u64 * 4 + 32;
                    }
                }
                candidate
            };
            layout.ids[i] = id;
            if sample {
                let clade = &mut self.entries[id as usize];
                clade.count += 1;
                if measure {
                    clade.total_height += layout.heights[i];
                }
            }
        }
        ensure!(
            layout.tips.iter().all(|&p| p != usize::MAX),
            "missing leaf; posterior and target taxon sets differ"
        );
        self.check_budget()?;
        Ok(layout)
    }
    pub fn bytes(&self) -> u64 {
        let names = (self.names.len() * 96 + self.name_to_id.capacity() * 48) as u64;
        names
            + (self.entries.capacity() * std::mem::size_of::<Clade>()) as u64
            + self.split_bytes
            + self.by_hash.capacity() as u64 * 24
            + self.max_nodes as u64 * 256
    }
    fn check_budget(&self) -> Result<()> {
        ensure!(
            self.bytes() <= self.memory,
            "clade index needs at least {} bytes (memory limit {}); use --low-memory or increase --memory-limit",
            self.bytes(),
            self.memory
        );
        Ok(())
    }
    pub fn leaves(&self, root: Id) -> impl Iterator<Item = Id> + '_ {
        let mut todo = vec![root];
        std::iter::from_fn(move || {
            while let Some(id) = todo.pop() {
                let entry = &self[id];
                if entry.leaf() {
                    return Some(id);
                }
                todo.extend(entry.children.iter().rev().copied());
            }
            None
        })
    }
    pub fn labels(&self, root: Id) -> Vec<&str> {
        let mut names: Vec<_> = self
            .leaves(root)
            .map(|i| self.names[i as usize].as_str())
            .collect();
        names.sort_unstable();
        names
    }
    pub fn ids(&self) -> impl Iterator<Item = Id> {
        0..self.entries.len() as Id
    }
    pub fn internal(&self) -> impl Iterator<Item = Id> {
        self.names.len() as Id..self.entries.len() as Id
    }
}

/// Distances from the most recent tip. This normalization also handles
/// heterochronous tips. Taking a separate maximum within each subtree would
/// reset time at every internal node and lose dated tips.
#[derive(Debug, Clone)]
pub(crate) struct Layout {
    pub tips: Vec<usize>,
    pub ids: Vec<Id>,
    pub heights: Vec<f64>,
    pub parent: Vec<usize>,
    pub depths: Vec<usize>,
}
impl Layout {
    pub(crate) fn shape(t: &Tree, n: usize) -> Result<Self> {
        let len = t.nodes.len();
        let mut parent = vec![usize::MAX; len];
        let mut heights = vec![0.; len];
        let mut depths = vec![0; len];
        let mut max_distance = f64::NEG_INFINITY;
        parent[len - 1] = len - 1;
        for (i, node) in t.nodes.iter().enumerate().rev() {
            ensure!(parent[i] != usize::MAX, "disconnected tree");
            ensure!(node.length.is_finite(), "non-finite edge length");
            if node.children.is_empty() {
                max_distance = max_distance.max(heights[i]);
            }
            for &child in &node.children {
                ensure!(
                    child < i && parent[child] == usize::MAX,
                    "invalid postorder tree"
                );
                parent[child] = i;
                heights[child] = heights[i] + t.nodes[child].length;
                depths[child] = depths[i] + 1;
            }
        }
        for y in &mut heights {
            *y = max_distance - *y;
            ensure!(y.is_finite(), "height overflow");
        }
        Ok(Self {
            tips: vec![usize::MAX; n],
            ids: vec![NONE; len],
            heights,
            parent,
            depths,
        })
    }
    pub fn root(&self) -> Id {
        *self.ids.last().unwrap()
    }
    pub fn splits(&self, ntips: usize) -> Vec<Id> {
        let mut v: Vec<_> = self.ids[..self.ids.len() - 1]
            .iter()
            .copied()
            .filter(|&i| i >= ntips as Id)
            .collect();
        v.sort_unstable();
        v
    }
    pub fn branch(&self, i: usize) -> f64 {
        self.heights[self.parent[i]] - self.heights[i]
    }
}

/// Binary lifting over the flat arena. All operations are iterative,
/// including building and querying a 100,000-tip comb.
pub(crate) struct Lca<'a> {
    pub layout: &'a Layout,
    up: Vec<Vec<usize>>,
}
impl<'a> Lca<'a> {
    pub fn new(layout: &'a Layout) -> Self {
        let max = *layout.depths.iter().max().unwrap_or(&0);
        let mut up = vec![layout.parent.clone()];
        while 1usize << up.len() <= max {
            let prev = up.last().unwrap();
            up.push(prev.iter().map(|&k| prev[k]).collect());
        }
        Self { layout, up }
    }
    pub fn get(&self, mut a: usize, mut b: usize) -> usize {
        let d = &self.layout.depths;
        if d[a] < d[b] {
            std::mem::swap(&mut a, &mut b)
        }
        let delta = d[a] - d[b];
        for (k, ancestors) in self.up.iter().enumerate() {
            if delta & (1usize << k) != 0 {
                a = ancestors[a];
            }
        }
        if a == b {
            return a;
        }
        for ancestors in self.up.iter().rev() {
            if ancestors[a] != ancestors[b] {
                a = ancestors[a];
                b = ancestors[b];
            }
        }
        self.layout.parent[a]
    }
    /// Map every node in a different tree to its MRCA in this one.
    pub fn embed(&self, t: &Tree, other: &Layout) -> Vec<usize> {
        let mut mapped = Vec::with_capacity(t.nodes.len());
        for (i, node) in t.nodes.iter().enumerate() {
            let p = if let Some((&first, rest)) = node.children.split_first() {
                rest.iter()
                    .fold(mapped[first], |v, &k| self.get(v, mapped[k]))
            } else {
                self.layout.tips[other.ids[i] as usize]
            };
            mapped.push(p);
        }
        mapped
    }
    /// First representatives are always allocated in topological order.
    pub fn all_clades(&self, cat: &Catalog) -> Vec<usize> {
        let mut mapped = self.layout.tips.clone();
        mapped.reserve(cat.entries.len() - mapped.len());
        for id in cat.internal() {
            let (first, rest) = cat[id].children.split_first().unwrap();
            let p = rest.iter().fold(mapped[*first as usize], |v, &k| {
                self.get(v, mapped[k as usize])
            });
            mapped.push(p);
        }
        mapped
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(s: &str) -> Tree {
        sophy_io::newick::parse(s).unwrap().remove(0)
    }
    #[test]
    fn colliding_hashes_and_changed_split() {
        let mut cat = Catalog::new(true, false, 1 << 20);
        cat.force_collision = true;
        let a = sample("(((A:1,B:1):1,C:2):1,D:2);");
        let b = sample("(((C:1,B:1):1,A:2):1,D:2);");
        let first = cat.map(&a, true).unwrap();
        let second = cat.map(&b, true).unwrap();
        assert_eq!(first.root(), second.root());
        assert_eq!(first.ids[4], second.ids[4]);
        assert_ne!(first.ids[2], second.ids[2]);
        assert_eq!(cat[first.ids[4]].splits.len(), 1);
        assert_eq!(first.heights[first.tips[3]], 1.);
        let lca = Lca::new(&second);
        assert_eq!(lca.embed(&a, &first)[2], 4);
        assert_eq!(lca.all_clades(&cat)[first.ids[2] as usize], 4);
    }
    #[test]
    fn direct_ancestor_identity_is_local() {
        let mut cat = Catalog::new(false, true, 1 << 20);
        let a = sample("((A:0,B:1):1,C:2);");
        let b = sample("((A:1,B:0):1,C:2);");
        let first = cat.map(&a, true).unwrap();
        let second = cat.map(&b, true).unwrap();
        assert_eq!(first.root(), second.root());
        assert_ne!(first.ids[2], second.ids[2]);
        assert_eq!(cat[first.ids[2]].ancestor, 0);
    }
}
