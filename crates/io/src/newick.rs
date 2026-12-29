//! Streaming rooted Newick and NEXUS. Each decoded tree is an independent,
//! flat postorder arena. Child indices are smaller than parent indices.
mod lexer;
mod packed;
mod parallel;
use anyhow::{Context as _, Result, bail, ensure};
pub(crate) use lexer::StatementLimit;
use lexer::{Cursor, Statements};
pub use packed::{PackedNode, PackedTree, visit_packed};
pub use parallel::{visit_parallel, visit_topologies};
use sophy_model::{Context, reader};
use std::{collections::HashMap, io::BufRead, path::Path, sync::Arc};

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

#[derive(Clone, Debug, Default)]
pub(crate) struct Namespace {
    pub names: Vec<String>,
    ids: HashMap<String, usize>,
    translate: HashMap<String, usize>,
    dense: Vec<usize>,
    declared: Option<usize>,
    label_bytes: usize,
    frozen: bool,
}
#[derive(Debug, Default)]
pub(crate) struct Taxa {
    namespace: Arc<Namespace>,
    seen: Vec<usize>,
}
impl std::ops::Deref for Taxa {
    type Target = Namespace;
    fn deref(&self) -> &Self::Target {
        &self.namespace
    }
}
impl std::ops::DerefMut for Taxa {
    fn deref_mut(&mut self) -> &mut Self::Target {
        Arc::make_mut(&mut self.namespace)
    }
}
impl Taxa {
    pub(crate) fn direct_codes(&self) -> bool {
        self.dense.len() == self.names.len() + 1
            && self.dense[1..].iter().copied().eq(0..self.names.len())
    }
    fn add(&mut self, name: &str) -> Result<usize> {
        ensure!(!name.is_empty(), "empty leaf label");
        let next = self.names.len();
        ensure!(
            self.ids.insert(name.to_owned(), next).is_none(),
            "duplicate taxon label"
        );
        self.label_bytes += name.len();
        self.names.push(name.to_owned());
        self.seen.push(0);
        Ok(next)
    }
    fn check(&self) -> Result<()> {
        if let Some(n) = self.declared {
            ensure!(n == self.names.len(), "taxon count differs from ntax")
        }
        Ok(())
    }
    fn clear_translation(&mut self) {
        self.translate.clear();
        self.dense.clear();
    }
    fn translate(&mut self, c: &mut Cursor<'_>) -> Result<()> {
        ensure!(self.translate.is_empty(), "duplicate Translate declaration");
        let mut used = vec![false; self.names.len()];
        loop {
            let key = c.next()?.into_owned();
            let name = c.next()?;
            let id = if self.frozen {
                *self
                    .ids
                    .get(name.as_ref())
                    .context("unknown translated taxon")?
            } else {
                used.push(false);
                self.add(&name)?
            };
            ensure!(!used[id], "duplicate Translate label");
            used[id] = true;
            ensure!(
                !key.is_empty() && self.translate.insert(key, id).is_none(),
                "duplicate Translate code"
            );
            c.skip()?;
            if c.eof() {
                break;
            }
            ensure!(c.take(b','), "expected Translate separator");
        }
        self.check()?;
        self.frozen = true;
        let scope = Arc::make_mut(&mut self.namespace);
        scope.dense = vec![usize::MAX; scope.translate.len() + 1];
        for (k, &id) in &scope.translate {
            if let Ok(index) = k.parse::<usize>()
                && index < scope.dense.len()
                && k == &index.to_string()
            {
                scope.dense[index] = id
            }
        }
        Ok(())
    }
    #[inline]
    fn resolve(&mut self, token: &str, quoted: bool, gen_id: usize) -> Result<usize> {
        let id = if !quoted && !self.translate.is_empty() {
            let fast = if token.starts_with('+') || token.starts_with('0') && token.len() > 1 {
                None
            } else {
                token
                    .parse::<usize>()
                    .ok()
                    .and_then(|i| self.dense.get(i))
                    .filter(|&&id| id != usize::MAX)
                    .copied()
            };
            fast.or_else(|| self.translate.get(token).copied())
                .or_else(|| self.ids.get(token).copied())
                .context("unknown translated leaf")?
        } else if let Some(&id) = self.ids.get(token) {
            id
        } else if !self.frozen {
            self.add(token)?
        } else if !quoted && self.translate.is_empty() && self.declared.is_some() {
            ensure!(!token.starts_with(['+', '0']), "unknown leaf");
            token
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .filter(|&i| i < self.names.len())
                .context("unknown leaf")?
        } else {
            bail!("unknown leaf")
        };
        ensure!(self.seen[id] != gen_id, "duplicate leaf in tree");
        self.seen[id] = gen_id;
        Ok(id)
    }
}
#[derive(Clone, Copy, Debug)]
pub(crate) struct Record<'a> {
    pub index: usize,
    pub offset: u64,
    pub state: i128,
    pub explicit_state: bool,
    pub raw: &'a str,
    pub head: usize,
    pub after_id: usize,
    pub body: usize,
}

#[derive(Default, Debug)]
struct Document {
    block: String,
    count: usize,
    taxa: Taxa,
}
fn require_rooted(comment: &str) -> Result<()> {
    ensure!(
        !comment[1..comment.len() - 1]
            .trim()
            .eq_ignore_ascii_case("&U"),
        "unrooted tree is unsupported"
    );
    Ok(())
}
/// The flag may be attached to the TREE command or its right-hand side.
/// Only tree-level flags carry meaning here. Ordinary properties on nodes
/// and edges are opaque to the combiner.
fn skip_tree_prefix(c: &mut Cursor<'_>) -> Result<()> {
    loop {
        c.spaces();
        match c.peek() {
            Some(b'#') => c.directive(),
            Some(b'[') => require_rooted(c.comment()?)?,
            _ => return Ok(()),
        }
    }
}
impl Document {
    fn classify<'a>(&mut self, offset: u64, s: &'a str) -> Result<Option<Record<'a>>> {
        let mut c = Cursor::new(s.strip_suffix(';').context("tree missing semicolon")?);
        c.spaces();
        while c.peek() == Some(b'#') {
            c.directive();
            c.spaces()
        }
        let before = c.pos;
        skip_tree_prefix(&mut c)?;
        if c.eof() {
            return Ok(None);
        }
        let head = c.pos;
        let index = self.count;
        let mut body = before;
        let mut after_id = head;
        let mut state = index as i128;
        let mut explicit_state = false;
        if c.peek() != Some(b'(') {
            let key = c.word()?;
            if key.eq_ignore_ascii_case("begin") {
                ensure!(self.block.is_empty(), "nested NEXUS blocks");
                self.block = c.next()?.to_ascii_lowercase();
                if self.block == "trees" {
                    self.taxa.clear_translation();
                }
                if self.block == "taxa" && index == 0 {
                    self.taxa = Taxa::default()
                }
                return Ok(None);
            }
            if key.eq_ignore_ascii_case("end") || key.eq_ignore_ascii_case("endblock") {
                ensure!(!self.block.is_empty(), "unexpected NEXUS End");
                self.block.clear();
                return Ok(None);
            }
            if !matches!(self.block.as_str(), "" | "taxa" | "trees") {
                return Ok(None);
            }
            if key.eq_ignore_ascii_case("dimensions") {
                c.skip()?;
                while !c.eof() {
                    let token = c.next()?;
                    c.skip()?;
                    if c.take(b'=') {
                        let value = c.next()?;
                        if token.eq_ignore_ascii_case("ntax") {
                            self.taxa.declared = Some(value.parse()?);
                        }
                    }
                    c.skip()?;
                }
                return Ok(None);
            }
            if key.eq_ignore_ascii_case("taxlabels") {
                c.skip()?;
                while !c.eof() {
                    let name = c.next()?;
                    self.taxa.add(&name)?;
                    c.skip()?;
                    c.take(b',');
                    c.skip()?;
                }
                self.taxa.check()?;
                self.taxa.frozen = true;
                return Ok(None);
            }
            if key.eq_ignore_ascii_case("translate") {
                self.taxa.translate(&mut c)?;
                return Ok(None);
            }
            ensure!(
                !key.eq_ignore_ascii_case("utree"),
                "unrooted tree is unsupported"
            );
            if !key.eq_ignore_ascii_case("tree") {
                if key.eq_ignore_ascii_case("title") || key.eq_ignore_ascii_case("link") {
                    return Ok(None);
                }
                bail!("expected a tree or NEXUS declaration")
            }
            skip_tree_prefix(&mut c)?;
            if c.take(b'*') {
                skip_tree_prefix(&mut c)?;
            }
            let id = c.word()?;
            if id
                .get(..6)
                .is_some_and(|p| p.eq_ignore_ascii_case("state_"))
            {
                state = crate::parse_state(&id[6..])?;
                explicit_state = true;
            } else if let Ok(v) = crate::parse_state(&id) {
                state = v;
                explicit_state = true;
            }
            after_id = c.pos;
            skip_tree_prefix(&mut c)?;
            ensure!(c.take(b'='), "expected '=' after tree name");
            body = c.pos;
        }
        ensure!(
            self.block.is_empty() || self.block == "trees",
            "tree outside trees block"
        );
        self.count += 1;
        Ok(Some(Record {
            index,
            offset,
            state,
            explicit_state,
            raw: s,
            head,
            after_id,
            body,
        }))
    }
}

/// A token span in the original UTF-8 statement used for non-destructive
/// changes to numbering, leaf codes or individual edge lengths.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Token {
    Leaf(usize),
    Comment,
    Length(f64),
}

pub(crate) fn decode<const BUILD: bool, const ATTRS: bool>(
    rec: Record<'_>,
    taxa: &mut Taxa,
    token: impl FnMut(usize, usize, Token) -> Result<()>,
) -> Result<Tree> {
    decode_into::<BUILD, ATTRS, false>(rec, taxa, token, &mut packed::Arena::default())
}

fn decode_into<const BUILD: bool, const ATTRS: bool, const PACK: bool>(
    rec: Record<'_>,
    taxa: &mut Taxa,
    mut token: impl FnMut(usize, usize, Token) -> Result<()>,
    arena: &mut packed::Arena,
) -> Result<Tree> {
    let mut c = Cursor {
        s: rec.raw,
        pos: rec.body,
    };
    let mut nodes = if BUILD {
        Vec::with_capacity(taxa.names.len().saturating_mul(2))
    } else {
        Vec::new()
    };
    let mut stack = Vec::new();
    let mut roots = Vec::new();
    // Only a depth counter is needed when checking syntax and emitting spans.
    let mut depth = 0;
    let mut leaves = 0;
    let mut pending = Vec::<String>::new();
    let mut close = false;
    loop {
        let mut node = Node::default();
        if !close {
            let prefix = arena.prefix.len();
            c.spaces();
            while c.peek() == Some(b'[') {
                let pos = c.pos;
                let comment = c.comment()?;
                require_rooted(comment)?;
                token(pos, c.pos, Token::Comment)?;
                if ATTRS && !comment.eq_ignore_ascii_case("[&R]") {
                    if BUILD {
                        pending.push(comment.to_owned())
                    }
                    if PACK {
                        arena.prefix.push((pos, c.pos))
                    }
                }
                c.spaces();
            }
            if c.take(b'(') {
                depth += 1;
                if BUILD {
                    stack.push((roots.len(), std::mem::take(&mut pending)));
                }
                if PACK {
                    arena.open(prefix)
                }
                continue;
            }
            if BUILD {
                node.node_attrs = std::mem::take(&mut pending);
            }
            let start = c.pos;
            let quoted = matches!(c.peek(), Some(b'\'' | b'"'));
            let t = c.word()?;
            let id = taxa.resolve(&t, quoted, rec.index + 1)?;
            if BUILD {
                node.label = taxa.names[id].clone();
            }
            if PACK {
                arena.leaf(id, prefix)
            }
            token(start, c.pos, Token::Leaf(id))?;
            leaves += 1;
        } else {
            ensure!(depth > 0, "unexpected ')'");
            depth -= 1;
            if PACK {
                arena.close()
            }
            if BUILD {
                let (start, comments) = stack.pop().context("unexpected ')'")?;
                node.node_attrs = comments;
                node.children = roots[start..].to_vec();
                roots.truncate(start);
            }
            c.spaces();
            if !matches!(c.peek(), Some(b':' | b'[' | b',' | b')' | b';')) {
                let text = c.word()?;
                if BUILD && ATTRS {
                    node.label = text.into_owned();
                } else if PACK && ATTRS {
                    arena.label(text.into_owned());
                }
            }
        }
        c.spaces();
        while c.peek() == Some(b'[') {
            let start = c.pos;
            let comment = c.comment()?;
            token(start, c.pos, Token::Comment)?;
            if BUILD && ATTRS {
                node.node_attrs.push(comment.to_owned())
            } else if PACK && ATTRS {
                arena.attrs.push((start, c.pos))
            }
            c.spaces();
        }
        if PACK {
            arena.begin_edge()
        }
        if c.take(b':') {
            c.spaces();
            while c.peek() == Some(b'[') {
                let start = c.pos;
                let comment = c.comment()?;
                token(start, c.pos, Token::Comment)?;
                if BUILD && ATTRS {
                    node.edge_attrs.push(comment.to_owned())
                } else if PACK && ATTRS {
                    arena.attrs.push((start, c.pos))
                }
                c.spaces();
            }
            let start = c.pos;
            let value = c
                .word()?
                .parse::<f64>()
                .with_context(|| format!("invalid length at byte {start}"))?;
            ensure!(
                value.is_finite(),
                "non-finite branch length at byte {start}"
            );
            token(start, c.pos, Token::Length(value))?;
            node.length = value;
            c.spaces();
            while c.peek() == Some(b'[') {
                let start = c.pos;
                let comment = c.comment()?;
                token(start, c.pos, Token::Comment)?;
                if BUILD && ATTRS {
                    node.edge_attrs.push(comment.to_owned())
                } else if PACK && ATTRS {
                    arena.attrs.push((start, c.pos))
                }
                c.spaces();
            }
        }
        if PACK {
            arena.finish(node.length)
        }
        if BUILD {
            roots.push(nodes.len());
            nodes.push(node);
        }
        if c.take(b';') {
            break;
        }
        close = c.take(b')');
        if !close {
            ensure!(
                depth > 0 && c.take(b','),
                "expected ',' or ')' at byte {}",
                c.pos
            )
        }
    }
    ensure!(
        depth == 0 && (!BUILD || roots.len() == 1) && c.eof(),
        "unbalanced tree"
    );
    taxa.check()?;
    ensure!(leaves == taxa.names.len(), "missing leaf in tree");
    if !taxa.frozen {
        taxa.frozen = true;
    }
    Ok(Tree {
        state: rec.state,
        nodes,
    })
}

#[derive(Debug)]
pub struct Decoder {
    stmts: Statements,
    doc: Document,
    limit: u64,
}
impl Default for Decoder {
    fn default() -> Self {
        Self {
            stmts: Statements::default(),
            doc: Document::default(),
            limit: u64::MAX,
        }
    }
}
impl Decoder {
    pub fn with_limit(bytes: u64) -> Self {
        Self {
            limit: bytes,
            ..Self::default()
        }
    }
    pub fn offset(&self) -> u64 {
        self.stmts.offset
    }
    pub fn pending_bytes(&self) -> usize {
        self.stmts.pending().len()
    }
    pub fn count(&self) -> usize {
        self.doc.count
    }
    pub fn names(&self) -> &[String] {
        &self.doc.taxa.names
    }
    pub(crate) fn records(
        &mut self,
        bytes: &[u8],
        mut f: impl FnMut(Record<'_>, &mut Taxa) -> Result<()>,
    ) -> Result<()> {
        let doc = &mut self.doc;
        self.stmts.push(bytes, self.limit, |offset, s| {
            let num = doc.count + 1;
            let result = (|| {
                if let Some(rec) = doc.classify(offset, s)? {
                    f(rec, &mut doc.taxa)?
                }
                Ok::<_, anyhow::Error>(())
            })();
            result.with_context(|| format!("tree record {num}, statement at byte {offset}"))
        })
    }
    /// A callback fires only when an unquoted semicolon closes a complete tree.
    /// A live writer need not have written End yet.
    pub fn push(&mut self, bytes: &[u8], mut f: impl FnMut(Tree) -> Result<()>) -> Result<()> {
        self.records(bytes, |rec, taxa| {
            f(decode::<true, true>(rec, taxa, |_, _, _| Ok(()))?)
        })
    }
    /// Validate complete trees without building nodes, and distinguish an
    /// explicit MCMC state from the ordinal of an anonymous Newick tree.
    pub fn push_states(
        &mut self,
        bytes: &[u8],
        mut f: impl FnMut(Option<i128>) -> Result<()>,
    ) -> Result<()> {
        self.records(bytes, |rec, taxa| {
            let state = rec.explicit_state.then_some(rec.state);
            decode::<false, false>(rec, taxa, |_, _, _| Ok(()))?;
            f(state)
        })
    }
    /// The monitor must not turn an anonymous tree index into an MCMC
    /// state when joining logs and trees.
    pub fn push_identified(
        &mut self,
        bytes: &[u8],
        mut f: impl FnMut(Tree) -> Result<()>,
    ) -> Result<()> {
        self.records(bytes, |rec, taxa| {
            ensure!(
                rec.explicit_state,
                "paired input requires an explicit tree state"
            );
            f(decode::<true, true>(rec, taxa, |_, _, _| Ok(()))?)
        })
    }
    /// Validate a read-only snapshot ending at a complete statement. Returns
    /// true only when the one missing terminator is the closing trees block.
    /// Incomplete quotes, comments and tree bodies always produce an error.
    pub fn finish_snapshot(&self) -> Result<bool> {
        self.stmts.finish()?;
        ensure!(self.doc.count != 0, "no trees");
        ensure!(
            self.doc.block.is_empty() || self.doc.block == "trees",
            "unclosed NEXUS block at byte {}",
            self.offset()
        );
        Ok(!self.doc.block.is_empty())
    }
    pub fn finish(&self) -> Result<()> {
        ensure!(
            !self.finish_snapshot()?,
            "unclosed NEXUS block at byte {}",
            self.offset()
        );
        Ok(())
    }
}

pub(crate) fn records(
    path: &Path,
    ctx: &Context,
    limit: u64,
    mut f: impl FnMut(Record<'_>, &mut Taxa) -> Result<()>,
) -> Result<usize> {
    let mut stream = reader(path)?;
    let mut decoder = Decoder::with_limit(limit);
    loop {
        ctx.check()?;
        let bytes = stream.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        decoder.records(bytes, &mut f)?;
        let n = bytes.len();
        stream.consume(n);
    }
    decoder.finish()?;
    Ok(decoder.count())
}
pub fn visit(
    path: &Path,
    ctx: &Context,
    mut f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    records(path, ctx, u64::MAX, |rec, taxa| {
        f(
            rec.index,
            decode::<true, true>(rec, taxa, |_, _, _| Ok(()))?,
        )
    })
}
/// Visit only trees with source identities. Reject generated ordinals so
/// they cannot be used as join keys for independent logs.
pub fn visit_identified(
    path: &Path,
    ctx: &Context,
    mut f: impl FnMut(usize, Tree) -> Result<()>,
) -> Result<usize> {
    records(path, ctx, u64::MAX, |rec, taxa| {
        ensure!(
            rec.explicit_state,
            "paired input requires an explicit tree state"
        );
        f(
            rec.index,
            decode::<true, true>(rec, taxa, |_, _, _| Ok(()))?,
        )
    })
}
/// Index-only pass. The body is checked in the subsequent visit.
pub fn scan(
    path: &Path,
    ctx: &Context,
    mut f: impl FnMut(usize, i128) -> Result<()>,
) -> Result<usize> {
    records(path, ctx, u64::MAX, |rec, _| f(rec.index, rec.state))
}
pub fn parse(s: &str) -> Result<Vec<Tree>> {
    let mut trees = vec![];
    let mut decoder = Decoder::default();
    decoder.push(s.as_bytes(), |tree| {
        trees.push(tree);
        Ok(())
    })?;
    decoder.finish()?;
    Ok(trees)
}

/// Seek logically by zero-based record number, including burned trees. This
/// consumes the header and statement boundaries up to the requested tree,
/// including prior Translate declarations, but decodes only the desired body.
/// Run a full visit separately when whole-file validation is required.
pub fn read_at(path: &Path, ctx: &Context, index: usize, max_bytes: u64) -> Result<Tree> {
    let mut input = reader(path)?;
    let mut statements = Statements::default();
    let mut doc = Document::default();
    loop {
        ctx.check()?;
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            statements.finish()?;
            bail!("requested tree index {index} outside {} records", doc.count)
        }
        let mut selected = None;
        let stop = statements.push_until(bytes, max_bytes, |offset, raw| {
            if let Some(rec) = doc
                .classify(offset, raw)
                .with_context(|| format!("statement at byte {offset}"))?
                && rec.index == index
            {
                selected = Some(
                    decode::<true, true>(rec, &mut doc.taxa, |_, _, _| Ok(()))
                        .with_context(|| format!("tree at byte {offset}"))?,
                );
                return Ok(true);
            }
            Ok(false)
        })?;
        if stop {
            return selected.context("tree not decoded");
        }
        let n = bytes.len();
        input.consume(n);
    }
}
