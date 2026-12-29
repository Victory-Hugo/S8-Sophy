//! Flat postorder arena. Children always precede parents.
use anyhow::{Context as _, Result, bail, ensure};
use std::collections::BTreeMap;
#[derive(Clone, Debug, Default)]
pub struct Node {
    pub children: Vec<usize>,
    pub label: String,
    pub length: f64,
    pub node_attrs: Vec<String>,
    pub edge_attrs: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct Tree {
    pub state: i128,
    pub nodes: Vec<Node>,
}
pub fn parse(s: &str) -> Result<Vec<Tree>> {
    let mut names = BTreeMap::new();
    let mut out = vec![];
    for stmt in s.split(';').map(str::trim) {
        let lower = stmt.to_ascii_lowercase();
        if lower.starts_with("translate ") {
            for p in stmt[9..].split(',') {
                let (k, v) = p
                    .trim()
                    .split_once(char::is_whitespace)
                    .context("missing name")?;
                names.insert(k, v.trim());
            }
        } else if lower.starts_with("tree ") || stmt.starts_with('(') {
            let (state, text) = if let Some((head, body)) = stmt.split_once('=') {
                (
                    head.trim().rsplit('_').next().unwrap().parse()?,
                    body.trim().trim_start_matches("[&R]").trim(),
                )
            } else {
                (out.len() as i128, stmt)
            };
            let mut stack = vec![Vec::new()];
            let mut nodes: Vec<Node> = vec![];
            let mut tail = text;
            while !tail.is_empty() {
                let mut node = Node::default();
                match tail.as_bytes()[0] {
                    b'(' => {
                        stack.push(vec![]);
                        tail = &tail[1..];
                        continue;
                    }
                    b',' => {
                        tail = &tail[1..];
                        continue;
                    }
                    b')' => {
                        ensure!(stack.len() > 1, "unbalanced tree");
                        node.children = stack.pop().unwrap();
                        tail = &tail[1..];
                    }
                    _ => {
                        let n = tail.find([':', ',', ')']).unwrap_or(tail.len());
                        ensure!(n > 0, "empty label");
                        let key = &tail[..n];
                        node.label = names.get(key).copied().unwrap_or(key).into();
                        tail = &tail[n..];
                    }
                }
                if let Some(t) = tail.strip_prefix(':') {
                    let n = t.find([',', ')']).unwrap_or(t.len());
                    node.length = t[..n].parse()?;
                    tail = &t[n..];
                }
                stack.last_mut().unwrap().push(nodes.len());
                nodes.push(node);
            }
            ensure!(stack.len() == 1 && stack[0].len() == 1, "incomplete tree");
            out.push(Tree { state, nodes });
        } else if !stmt.is_empty()
            && !lower.starts_with("#nexus")
            && !lower.starts_with("end")
            && !lower.starts_with("begin")
        {
            bail!("unrecognized statement")
        }
    }
    ensure!(!out.is_empty(), "no trees");
    Ok(out)
}

pub fn visit(
    path: &std::path::Path,
    ctx: &sophy_model::Context,
    mut f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    use std::io::Read;
    let mut text = String::new();
    sophy_model::reader(path)?.read_to_string(&mut text)?;
    let trees = parse(&text)?;
    let count = trees.len();
    for (index, tree) in trees.into_iter().enumerate() {
        ctx.check()?;
        f(index, tree)?;
    }
    Ok(count)
}

pub fn scan(
    path: &std::path::Path,
    ctx: &sophy_model::Context,
    mut f: impl FnMut(usize, i128) -> Result<()>,
) -> Result<usize> {
    visit(path, ctx, |i, t| f(i, t.state))
}
