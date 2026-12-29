use crate::clades::{Catalog, Id, Layout, NONE};
use crate::options::{Heights, Settings, Topology};
use crate::selection::{Plan, Source, single};
use anyhow::{Context as _, Result, ensure};
use sophy_io::newick::{Node, Tree};

pub(crate) struct Target {
    pub tree: Tree,
    pub layout: Layout,
    pub source: Option<Source>,
    pub score: Option<f64>,
}

fn weights(cat: &Catalog, n: usize, topology: Topology) -> Vec<f64> {
    cat.ids()
        .map(|id| {
            let c = &cat[id];
            if c.leaf() {
                return 0.0;
            }
            let p = c.supports(n);
            match topology {
                Topology::Mscc => p,
                Topology::Mrhipstr if p > 0.5 => 1e10 + p.ln(),
                _ => p.ln(),
            }
        })
        .collect()
}
fn score(ids: &[Id], weight: &[f64]) -> f64 {
    ids.iter().map(|&id| weight[id as usize]).sum()
}

/// In-place postorder leaf counts recover arities without retaining the
/// complete sequence of posterior trees or their branch metadata.
fn replay_ids(cat: &Catalog, ids: &[Id], state: i128) -> Result<Tree> {
    let mut nodes = Vec::with_capacity(ids.len());
    let mut stack = Vec::<usize>::new();
    for (i, &id) in ids.iter().enumerate() {
        let mut node = Node::default();
        if cat[id].leaf() {
            node.label = cat.names[id as usize].clone();
        } else {
            let mut missing = cat[id].size;
            while missing > 0 {
                let k = stack.pop().context("invalid clade stream")?;
                missing = missing
                    .checked_sub(cat[ids[k]].size)
                    .context("invalid clade arity")?;
                node.children.push(k);
            }
            node.children.reverse();
        }
        // An artificial positive pendant edge avoids introducing direct
        // ancestors in a zero-initialized topology. All heights are replaced.
        if node.children.is_empty() {
            node.length = 1.;
        }
        nodes.push(node);
        stack.push(i);
    }
    ensure!(stack.len() == 1, "incomplete clade stream");
    Ok(Tree { state, nodes })
}

/// Bottom-up dynamic programming on observed direct-child splits. The
/// majority reward is the one used by BEAST X. Ties retain the earliest
/// observed split. Traversal does not recurse through the input tree.
fn hipstr(cat: &Catalog, root: Id, n: usize, mode: Topology) -> Result<(Tree, f64)> {
    let mut order = cat.internal().collect::<Vec<_>>();
    order.sort_unstable_by_key(|&id| (cat[id].size, id));
    let mut opt = weights(cat, n, mode);
    let mut choices = vec![&[][..]; cat.entries.len()];
    for id in order {
        let entry = &cat[id];
        let mut best = f64::NEG_INFINITY;
        for split in std::iter::once(&entry.children).chain(&entry.splits) {
            ensure!(
                split.len() == 2,
                "HIPSTR requires bifurcating trees; use MCC or majority for multifurcations"
            );
            let current = score(split, &opt);
            if current > best {
                best = current;
                choices[id as usize] = split.as_ref();
            }
        }
        opt[id as usize] += best;
    }
    Ok((from_choices(cat, root, &choices)?, opt[root as usize]))
}
fn from_choices(cat: &Catalog, root: Id, choices: &[&[Id]]) -> Result<Tree> {
    let mut todo = vec![(root, false)];
    let mut ids = Vec::new();
    while let Some((id, visited)) = todo.pop() {
        if visited || cat[id].leaf() {
            ids.push(id)
        } else {
            todo.push((id, true));
            todo.extend(choices[id as usize].iter().rev().map(|&k| (k, false)));
        }
    }
    replay_ids(cat, &ids, 0)
}

/// Build a strict majority consensus. Selected groups are compatible; a
/// descendant may span both children of the representative split of its
/// parent. Contract earlier groups with a disjoint set to handle that case.
fn majority(cat: &Catalog, root: Id, n: usize) -> Result<Tree> {
    let mut selected: Vec<_> = cat.internal().filter(|&id| cat[id].count > n / 2).collect();
    selected.sort_unstable_by_key(|&id| (cat[id].size, id));
    let mut parent = vec![NONE; cat.entries.len()];
    let mut children = vec![Vec::new(); cat.entries.len()];
    let mut touched = vec![NONE; cat.entries.len()];
    for tip in 0..cat.names.len() as Id {
        parent[tip as usize] = tip;
    }
    for id in selected {
        let mut todo = cat[id].children.to_vec();
        let mut kids = vec![];
        while let Some(key) = todo.pop() {
            if touched[key as usize] == id {
                continue;
            }
            touched[key as usize] = id;
            if parent[key as usize] == NONE {
                todo.extend_from_slice(&cat[key].children);
            } else {
                let mut k = key;
                while parent[k as usize] != k {
                    k = parent[k as usize];
                }
                parent[key as usize] = k;
                kids.push(k);
            }
        }
        kids.sort_unstable();
        kids.dedup();
        ensure!(
            kids.iter().map(|&j| cat[j].size).sum::<usize>() == cat[id].size,
            "incompatible majority clades"
        );
        for &j in &kids {
            parent[j as usize] = id;
        }
        parent[id as usize] = id;
        children[id as usize] = kids;
    }
    from_choices(
        cat,
        root,
        &children.iter().map(Vec::as_slice).collect::<Vec<_>>(),
    )
}

fn fixed(
    cat: &mut Catalog,
    opt: &Settings,
    n: usize,
    source: Option<Source>,
    tree: Tree,
) -> Result<Target> {
    let method = opt.topology;
    let layout = cat.map(&tree, false).context("fixed topology")?;
    ensure!(
        !cat.has_sa || opt.heights != Heights::Ca,
        "sampled ancestors are incompatible with FX common ancestor heights; choose mean, median, keep or --no-sa"
    );
    if matches!(method, Topology::Hipstr | Topology::Mrhipstr) {
        ensure!(
            tree.nodes.iter().all(|t| t.children.len() <= 2),
            "HIPSTR requires bifurcating trees; use MCC or majority for multifurcations"
        );
    }
    let branches = (tree.nodes.len() - cat.names.len()) as f64;
    let score = match method {
        Topology::Mscc => Some(branches),
        Topology::Mcc | Topology::Hipstr | Topology::Mrhipstr => Some(0.),
        _ => None,
    };
    // Counts are checked again against the observed draws on reduction.
    for &id in &layout.ids {
        let item = &mut cat.entries[id as usize];
        item.count = n;
        item.total_height = 0.;
    }
    Ok(Target {
        tree,
        layout,
        source,
        score,
    })
}

pub(crate) fn choose(plan: &mut Plan<'_>, cat: &mut Catalog, opt: &mut Settings) -> Result<Target> {
    let method = opt.topology;
    let n = plan.count;
    let req = plan.req;
    if opt.external {
        let (tree, source, score) = if method == Topology::Target {
            (single(req.opt("target").unwrap(), plan.ctx)?, None, None)
        } else {
            let winner = crate::external::winner(plan, opt)
                .context("external candidate selection (check --temp-limit and --temp-dir)")?;
            plan.external_peak = winner.peak;
            plan.external_clades = Some(winner.unique);
            let (actual, tree) = plan.at(winner.index)?;
            ensure!(
                (actual.chain, actual.index, actual.state)
                    == (
                        winner.source.chain,
                        winner.source.index,
                        winner.source.state
                    ),
                "selected input tree changed during external selection"
            );
            (tree, Some(actual), Some(winner.score))
        };
        let layout = cat.map(&tree, false).context("external target")?;
        return Ok(Target {
            tree,
            layout,
            source,
            score,
        });
    }
    if opt.fixed {
        let (source, tree) = match method {
            Topology::Target => (None, single(req.opt("target").unwrap(), plan.ctx)?),
            _ => {
                let (source, tree) = plan.at(0)?;
                (Some(source), tree)
            }
        };
        return fixed(cat, opt, n, source, tree);
    }
    let mut root = NONE;
    let mut stream = Vec::new();
    let mut cache = !opt.low_memory
        && opt.heights != Heights::Keep
        && matches!(method, Topology::Mcc | Topology::Mscc);
    // Explicit JSON/TSV diagnostics normally include minority clades. An
    // automatic switch to target-only indexing is safe only for native output
    // with no auxiliary request needing the full posterior clade catalogue.
    let can_spill = matches!(method, Topology::Mcc | Topology::Mscc | Topology::Target)
        && req.format == sophy_model::Format::Native
        && req.opt("clade-report").is_none()
        && req.opt("metrics").is_none();
    let mut spill = false;
    let mut first_size = None;
    let mut first = None;
    let mut identical = true;
    let measure = req.format != sophy_model::Format::Native || req.opt("clade-report").is_some();
    let counted = plan.packed("Count exact clades", false, |src, t| {
        let layout = cat.index(&t, true, measure)?;
        root = layout.root();
        // A valid tree cannot repeat a descendant set. Hence equal node
        // counts and no new exact IDs prove equality of every rooted clade.
        let size = *first_size.get_or_insert(layout.ids.len());
        identical &= size == layout.ids.len() && cat.entries.len() == size;
        if identical && first.is_none() && matches!(method, Topology::Mcc | Topology::Mscc) {
            // Keep only IDs and original lengths, including direct ancestor
            // zeroes. Release them at the first topological disagreement.
            first = Some((
                src,
                layout.ids.clone(),
                t.nodes.iter().map(|node| node.length).collect::<Vec<_>>(),
            ));
        } else if !identical {
            first = None;
        }
        if can_spill && !identical && cat.bytes() > req.memory_limit / 3 {
            spill = true;
            anyhow::bail!("switching to external clade selection");
        }
        if cache {
            // Avoid an extra parse if the postorder stream fits comfortably.
            let needed = (n as u128) * (64 + 4 * layout.ids.len() as u128);
            if needed > (req.memory_limit / 4) as u128
                || cat.has_sa
                || needed + cat.bytes() as u128 > (req.memory_limit / 2) as u128
            {
                cache = false;
                stream = Vec::new();
            } else if stream.last().is_none_or(|(_, ids)| ids != &layout.ids) {
                // Exact repetitions in identical postorder have identical
                // floating-point score evaluation and cannot win a later tie.
                stream.push((src, layout.ids));
            }
        }
        Ok(())
    });
    if spill {
        drop(stream);
        *cat = Catalog::new(false, opt.sampled_ancestors, req.memory_limit);
        opt.external = true;
        return choose(plan, cat, opt);
    }
    counted?;
    if let Some((source, ids, lengths)) = first {
        drop(stream);
        let mut tree = replay_ids(cat, &ids, source.state)?;
        for (node, length) in tree.nodes.iter_mut().zip(lengths) {
            node.length = length;
        }
        opt.fixed = true;
        return fixed(cat, opt, n, Some(source), tree);
    }
    ensure!(
        !cat.has_sa || opt.heights != Heights::Ca,
        "sampled ancestors are incompatible with FX common ancestor heights; choose mean, median, keep or --no-sa"
    );
    let mut source = None;
    let mut winning_score = None;
    let tree = match method {
        Topology::Target => single(req.opt("target").unwrap(), plan.ctx)?,
        Topology::Majority => majority(cat, root, n)?,
        Topology::Hipstr | Topology::Mrhipstr => {
            let (tree, s) = hipstr(cat, root, n, method)?;
            winning_score = Some(s);
            tree
        }
        Topology::Mcc | Topology::Mscc => {
            let weight = weights(cat, n, method);
            let mut best = f64::NEG_INFINITY;
            let winner = if cache {
                let mut chosen = None;
                for (index, (src, ids)) in stream.iter().enumerate() {
                    if index % 1024 == 0 {
                        plan.ctx.check()?;
                    }
                    let s = score(ids, &weight);
                    if s > best {
                        best = s;
                        source = Some(*src);
                        chosen = Some(ids);
                    }
                }
                replay_ids(
                    cat,
                    chosen.context("empty tree candidate stream")?,
                    source.unwrap().state,
                )?
            } else {
                let mut chosen = None;
                plan.visit("Score candidate trees", |src, t| {
                    let layout = cat.index(&t, false, false)?;
                    ensure!(
                        cat.entries.len() == weight.len(),
                        "tree input changed during scoring"
                    );
                    let s = score(&layout.ids, &weight);
                    if s > best {
                        best = s;
                        source = Some(src);
                        chosen = Some(t);
                    }
                    Ok(())
                })?;
                chosen.context("no target tree selected")?
            };
            winning_score = Some(best);
            winner
        }
    };
    let layout = cat.map(&tree, false).context("target tree")?;
    if method == Topology::Mrhipstr {
        // The majority bonus selects a split. Report the log credibility
        // of the resulting topology, as the executable does after selection.
        winning_score = Some(
            layout
                .ids
                .iter()
                .filter(|&&k| !cat[k].leaf())
                .map(|&k| cat[k].supports(n).ln())
                .sum(),
        );
    }
    Ok(Target {
        tree,
        layout,
        source,
        score: winning_score,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sophy_io::newick::parse;

    fn collect(s: &str) -> (Catalog, Id, usize) {
        let trees = parse(s).unwrap();
        let mut cat = Catalog::new(true, false, 1 << 24);
        let mut root = NONE;
        for t in &trees {
            root = cat.map(t, true).unwrap().root();
        }
        (cat, root, trees.len())
    }
    #[test]
    fn strict_half_unresolved() {
        let (mut cat, root, n) = collect("((A,B),(C,D));((A,C),(B,D));");
        let t = majority(&cat, root, n).unwrap();
        assert_eq!(t.nodes.last().unwrap().children.len(), 4);
        assert_eq!(cat.map(&t, false).unwrap().root(), root);
    }
    #[test]
    fn represented_split_does_not_force_majority_children() {
        let (cat, root, n) = collect("((A,C),(B,D));((A,B),(C,D));((A,B),(C,D));");
        let t = majority(&cat, root, n).unwrap();
        let mut splits = vec![];
        for node in &t.nodes {
            if node.children.len() == 2 && t.nodes[node.children[0]].children.is_empty() {
                splits.push(
                    node.children
                        .iter()
                        .map(|&i| t.nodes[i].label.clone())
                        .collect::<String>(),
                );
            }
        }
        assert_eq!(splits, ["AB", "CD"]);
    }
    #[test]
    fn hipstr_can_recombine_unobserved_tree() {
        let (mut cat, root, n) = collect(
            "
            (((A,B),C),((D,F),E));
            (((A,B),C),((E,F),D));
            (((A,C),B),((D,E),F));
            (((B,C),A),((D,E),F));",
        );
        for mode in [Topology::Hipstr, Topology::Mrhipstr] {
            let (t, _) = hipstr(&cat, root, n, mode).unwrap();
            let layout = cat.map(&t, false).unwrap();
            let labels: Vec<_> = layout.ids.iter().map(|&k| cat.labels(k)).collect();
            assert!(labels.contains(&vec!["A", "B"]) && labels.contains(&vec!["D", "E"]));
        }
    }
}
