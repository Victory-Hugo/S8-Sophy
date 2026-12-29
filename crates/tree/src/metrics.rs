//! Distances from each retained tree to the annotated target. The X
//! compatibility profile has two nonstandard ordering rules, preserved
//! locally and tested against its release. Scientific mode uses exact
//! MRCA heights and a complete branch union.
use crate::clades::{Catalog, Id, Layout, Lca};
use crate::selection::Plan;
use crate::topology::Target;
use anyhow::{Result, ensure};
use sophy_io::newick::{Decoder, Tree};
use sophy_model::{Compat, Context, atomic, reader};
use std::{collections::HashMap, io::Read, path::Path};

const HEADER: &str = "tree\tbranch score\tclade height\tKendall-Colijn path difference\tKendall-Colijn path difference\tKendall-Colijn path difference\tRobinson-Foulds\trooted branch score\tSteel-Penny path difference";
const SCIENTIFIC: &str = "chain\tindex\tstate\tbranch_score\tclade_height\tkc_0\tkc_0.5\tkc_1\tx_one_sided_rf\trooted_branch_score\tsteel_penny";

fn original_order(path: &Path, cat: &Catalog, c: &Context) -> Result<Vec<usize>> {
    let mut stream = reader(path)?;
    let mut d = Decoder::default();
    let mut data = [0; 8192];
    while d.count() == 0 {
        c.check()?;
        let n = stream.read(&mut data)?;
        ensure!(n > 0, "missing taxon order");
        d.push(&data[..n], |_| Ok(()))?;
    }
    let map: HashMap<_, _> = d
        .names()
        .iter()
        .enumerate()
        .map(|(i, name)| (name, i))
        .collect();
    cat.names
        .iter()
        .map(|name| {
            map.get(name)
                .copied()
                .ok_or_else(|| anyhow::anyhow!("missing taxon for tree metric"))
        })
        .collect()
}
fn key(cat: &Catalog, id: Id, order: &[usize]) -> Vec<usize> {
    let mut v = cat
        .leaves(id)
        .map(|i| order[i as usize])
        .collect::<Vec<_>>();
    v.sort_unstable();
    v
}

/// Compute Java's BitSet hash on sparse words, followed by HashMap's
/// spread. This is needed solely for X's first-containing-clade behavior.
fn bucket(tips: &[usize], mask: usize) -> usize {
    let mut h = 1234u64;
    let mut i = 0;
    while i < tips.len() {
        let word = tips[i] / 64;
        let mut bits = 0u64;
        while i < tips.len() && tips[i] / 64 == word {
            bits |= 1u64 << (tips[i] % 64);
            i += 1;
        }
        h ^= bits.wrapping_mul(word as u64 + 1);
    }
    let folded = (h ^ (h >> 32)) as u32;
    ((folded ^ (folded >> 16)) as usize) & mask
}

struct MetricTree<'a> {
    tree: &'a Tree,
    layout: &'a Layout,
    lca: Lca<'a>,
    lookup: HashMap<Id, usize>,
    containers: Vec<usize>,
    last: Vec<usize>,
}
impl<'a> MetricTree<'a> {
    fn new(
        t: &'a Tree,
        layout: &'a Layout,
        cat: &Catalog,
        order: &[usize],
        legacy: bool,
    ) -> Result<Self> {
        if legacy {
            ensure!(
                t.nodes.iter().all(|n| matches!(n.children.len(), 0 | 2)),
                "BEAST X tree metrics require binary trees; select --compat sophy for multifurcations"
            );
        }
        let n = layout.ids.len();
        let count = n - layout.tips.len();
        let mut lookup = HashMap::with_capacity(count);
        let mut containers = (0..n).collect::<Vec<_>>();
        let mut last = vec![];
        let mut ranks = vec![usize::MAX; n];
        let mask = (count * 4).div_ceil(3).max(16).next_power_of_two() - 1;
        for (i, &id) in layout.ids.iter().enumerate().rev() {
            if cat[id].leaf() {
                continue;
            }
            lookup.insert(id, i);
            if legacy {
                let tips = key(cat, id, order);
                let rank = bucket(&tips, mask);
                let parent = containers[layout.parent[i]];
                ranks[i] = rank;
                if ranks[parent] < rank {
                    containers[i] = parent;
                }
                if tips > last {
                    last = tips;
                }
            }
        }
        Ok(Self {
            tree: t,
            layout,
            lca: Lca::new(layout),
            lookup,
            containers,
            last,
        })
    }
    fn height_error(&self, other: &Self) -> f64 {
        let embed = other.lca.embed(self.tree, self.layout);
        let mut sum = 0.;
        for (i, &k) in embed.iter().enumerate() {
            if !self.tree.nodes[i].children.is_empty() {
                let j = other.containers[k];
                sum += (self.layout.heights[i] - other.layout.heights[j]).powi(2);
            }
        }
        sum
    }
    fn path(&self, a: usize, b: usize) -> (f64, f64, f64) {
        let t = self.layout;
        let (u, v) = (t.tips[a], t.tips[b]);
        let k = self.lca.get(u, v);
        (
            t.depths[k] as f64,
            t.heights[t.heights.len() - 1] - t.heights[k],
            2. * t.heights[k] - t.heights[u] - t.heights[v],
        )
    }
    fn distances(
        &self,
        other: &Self,
        cat: &Catalog,
        order: &[usize],
        ctx: &Context,
    ) -> Result<[f64; 8]> {
        let mut branch = 0.;
        let mut unmatched = 0;
        let mut tips = 0.;
        let mut kc = [0.; 3];
        let mut sp = 0.;
        let l = self.layout;
        let r = other.layout;
        for (i, &id) in l.ids.iter().enumerate() {
            if cat[id].leaf() {
                continue;
            }
            let b = l.branch(i);
            if let Some(&j) = other.lookup.get(&id) {
                branch += (b - r.branch(j)).powi(2);
            } else {
                branch += b * b;
                unmatched += 1;
            }
        }
        for (i, &id) in r.ids.iter().enumerate() {
            if cat[id].leaf() || self.lookup.contains_key(&id) {
                continue;
            }
            // BranchScoreMetric's merge walk ends with the first list.
            // Only the legacy profile omits the unconsumed second-list tail.
            if self.last.is_empty() || key(cat, id, order) <= self.last {
                branch += r.branch(i).powi(2);
            }
        }
        let h = self.height_error(other) + other.height_error(self);
        for a in 0..l.tips.len() {
            if a % 32 == 0 {
                ctx.check()?;
            }
            let tip_delta = l.branch(l.tips[a]) - r.branch(r.tips[a]);
            tips += tip_delta * tip_delta;
            kc[1] += (tip_delta * 0.5).powi(2);
            kc[2] += tip_delta * tip_delta;
            for b in a + 1..l.tips.len() {
                let (m1, v1, p1) = self.path(a, b);
                let (m2, v2, p2) = other.path(a, b);
                kc[0] += (m1 - m2).powi(2);
                kc[1] += ((m1 + v1 - m2 - v2) * 0.5).powi(2);
                kc[2] += (v1 - v2).powi(2);
                sp += (p1 - p2).powi(2);
            }
        }
        Ok([
            branch.sqrt(),
            h.sqrt(),
            kc[0].sqrt(),
            kc[1].sqrt(),
            kc[2].sqrt(),
            unmatched as f64,
            (branch + tips).sqrt(),
            sp.sqrt(),
        ])
    }
}

pub(crate) fn export(
    plan: &mut Plan<'_>,
    cat: &mut Catalog,
    target: &Target,
    path: &str,
) -> Result<()> {
    let legacy = plan.req.compat == Compat::Beastx;
    let order = if legacy {
        original_order(&plan.req.inputs[0], cat, plan.ctx)?
    } else {
        vec![]
    };
    let reference = MetricTree::new(&target.tree, &target.layout, cat, &order, legacy)?;
    let ctx = plan.ctx;
    atomic(path.as_ref(), |w| {
        writeln!(w, "{}", if legacy { HEADER } else { SCIENTIFIC })?;
        plan.visit("Tree distances to target", |src, t| {
            let layout = cat.map(&t, false)?;
            let input = MetricTree::new(&t, &layout, cat, &order, legacy)?;
            let d = input.distances(&reference, cat, &order, ctx)?;
            if legacy {
                write!(w, "{}", src.index)?;
            } else {
                write!(w, "{}\t{}\t{}", src.chain, src.index, src.state)?;
            }
            for v in d {
                ensure!(v.is_finite(), "tree metric overflow");
                if v.fract() == 0. {
                    write!(w, "\t{v:.1}")?;
                } else {
                    write!(w, "\t{v}")?;
                }
            }
            writeln!(w)?;
            Ok(())
        })
    })
}
