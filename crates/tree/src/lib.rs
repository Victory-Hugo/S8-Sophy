pub mod frechet;
use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Read, Write},
};
pub const SPECS: &[Spec] = &[Spec::new("topology", "NAME", "Target topology (mcc)")];
type Clade = BTreeSet<String>;
type Heights = BTreeMap<Clade, f64>;
pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    ensure!(
        r.opt("topology").unwrap_or("mcc") == "mcc",
        "unknown topology"
    );
    let mut all = vec![];
    let mut counts = BTreeMap::<Clade, usize>::new();
    for (i, p) in r.inputs.iter().enumerate() {
        let mut s = String::new();
        reader(p)?.read_to_string(&mut s)?;
        let trees = sophy_io::newick::parse(&s)?;
        for (j, t) in trees.iter().enumerate() {
            c.check()?;
            if !r.keep(i + 1, j, trees.len(), t.state) {
                continue;
            }
            let mut sets: Vec<Clade> = vec![];
            let mut heights: Vec<f64> = vec![];
            let mut map = Heights::new();
            for node in &t.nodes {
                let mut clade = Clade::new();
                let mut h = 0f64;
                if node.children.is_empty() {
                    clade.insert(node.label.clone());
                } else {
                    for &k in &node.children {
                        clade.extend(sets[k].iter().cloned());
                        h = h.max(heights[k] + t.nodes[k].length);
                    }
                    map.insert(clade.clone(), h);
                    *counts.entry(clade.clone()).or_default() += 1;
                }
                sets.push(clade);
                heights.push(h);
            }
            all.push(map);
        }
    }
    let n = all.len() as f64;
    let score = |t: &Heights| t.keys().map(|s| (counts[s] as f64 / n).ln()).sum::<f64>();
    let best = all
        .iter()
        .rev()
        .max_by(|a, b| score(a).total_cmp(&score(b)))
        .context("no trees retained")?;
    let mut out = vec![];
    for (s, k) in counts {
        let mean = all.iter().filter_map(|m| m.get(&s)).sum::<f64>() / k as f64;
        let mut ca = 0.;
        for m in &all {
            ca += m
                .iter()
                .filter(|(t, _)| s.is_subset(t))
                .min_by_key(|(t, _)| t.len())
                .context("different taxa")?
                .1;
        }
        out.push(serde_json::json!({"clade":s,"count":k,"support":k as f64/n,"mean":mean,"ca":ca/n,"on_mcc":best.contains_key(&s)}));
    }
    serde_json::to_writer_pretty(w, &out)?;
    Ok(())
}
