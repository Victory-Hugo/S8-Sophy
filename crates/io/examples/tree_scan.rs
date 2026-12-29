//! Profile validated readers against the same stream. Prints only aggregate
//! counts and a deterministic comparison checksum. No input names are logged.
use anyhow::{Context as _, Result, ensure};
use sophy_io::newick::{PackedTree, Tree, visit_packed, visit_parallel, visit_topologies};
use sophy_model::Context;
use std::{
    env,
    hash::{DefaultHasher, Hash, Hasher},
    path::Path,
};

#[derive(Default)]
struct Check {
    digest: DefaultHasher,
    nodes: u64,
    attrs: u64,
}
impl Check {
    fn begin(&mut self, index: usize, state: i128) {
        (index, state).hash(&mut self.digest);
    }
    fn node<'a>(
        &mut self,
        name: &str,
        length: f64,
        children: &[usize],
        attrs: impl ExactSizeIterator<Item = &'a str>,
        edge: impl ExactSizeIterator<Item = &'a str>,
    ) {
        (name, length.to_bits(), children, attrs.len(), edge.len()).hash(&mut self.digest);
        self.nodes += 1;
        self.attrs += (attrs.len() + edge.len()) as u64;
        for label in attrs.chain(edge) {
            label.hash(&mut self.digest)
        }
    }
    fn borrowed(&mut self, i: usize, t: PackedTree<'_>) -> Result<()> {
        self.begin(i, t.state);
        for (j, n) in t.nodes.iter().enumerate() {
            self.node(
                t.label(j),
                n.length,
                t.children(j),
                t.node_attrs(j),
                t.edge_attrs(j),
            )
        }
        Ok(())
    }
    fn owned(&mut self, i: usize, t: Tree) -> Result<()> {
        self.begin(i, t.state);
        for n in t.nodes {
            self.node(
                &n.label,
                n.length,
                &n.children,
                n.node_attrs.iter().map(String::as_str),
                n.edge_attrs.iter().map(String::as_str),
            )
        }
        Ok(())
    }
}
fn main() -> Result<()> {
    let argv: Vec<_> = env::args().skip(1).collect();
    ensure!(
        argv.len() == 4,
        "use tree_scan owned|packed|owned-shape|packed-shape THREADS BYTES PATH"
    );
    let threads = argv[1].parse().context("thread count")?;
    let budget = argv[2].parse().context("memory limit")?;
    let path = Path::new(&argv[3]);
    let ctx = Context::default();
    let mut verify = Check::default();
    let n = match argv[0].as_str() {
        "owned" => visit_parallel(path, &ctx, threads, budget, |i, t| verify.owned(i, t)),
        "owned-shape" => visit_topologies(path, &ctx, threads, budget, |i, t| verify.owned(i, t)),
        "packed" | "packed-shape" => {
            visit_packed(path, &ctx, threads, budget, argv[0] == "packed", |i, t| {
                verify.borrowed(i, t)
            })
        }
        _ => anyhow::bail!("unknown parser"),
    }?;
    println!(
        "trees={n} nodes={} attributes={} checksum={:016x}",
        verify.nodes,
        verify.attrs,
        verify.digest.finish()
    );
    Ok(())
}
