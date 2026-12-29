//! A plan fixes the retained record order before counting any clades.
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use sophy_io::newick::{self, PackedTree, Tree};
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::path::Path;

#[derive(Debug, Clone, Copy, Serialize)]
pub(crate) struct Source {
    pub chain: usize,
    pub index: usize,
    pub state: i128,
}

#[derive(Debug, Clone, Serialize)]
pub(crate) struct Chain {
    pub chain: usize,
    pub total: usize,
    pub retained: usize,
    pub first_index: usize,
    pub first: Option<Source>,
    pub last: Option<Source>,
    pub burnin: Burnin,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub burnin_trees: Option<usize>,
    pub initial_step: Option<u128>,
    pub step_changes: usize,
}
enum Visitor<'a> {
    Owned(&'a mut dyn FnMut(Source, Tree) -> Result<()>),
    Packed(&'a mut dyn FnMut(Source, PackedTree<'_>) -> Result<()>),
}
pub(crate) struct Plan<'a> {
    pub chains: Vec<Chain>,
    pub count: usize,
    pub passes: usize,
    pub external_peak: u64,
    pub external_clades: Option<u64>,
    pub req: &'a Request,
    pub ctx: &'a Context,
}
impl<'a> Plan<'a> {
    pub fn new(req: &'a Request, ctx: &'a Context) -> Result<Self> {
        ensure!(
            !req.inputs.is_empty(),
            "provide one or more posterior tree inputs"
        );
        ensure!(req.thin > 0, "--thin must be positive");
        let burnin_trees = req
            .opt("burnin-trees")
            .map(str::parse::<usize>)
            .transpose()
            .context("invalid --burnin-trees")?;
        if burnin_trees.is_some() {
            ensure!(
                req.compat == Compat::Beastx && req.action == Action::Annotate,
                "--burnin-trees is specific to --compat beastx annotate; use --burnin-samples"
            );
            ensure!(
                req.burnin
                    .iter()
                    .chain(req.chain_burnin.values())
                    .all(|b| matches!(b, Burnin::States(_))),
                "--burnin-trees only combines with a state threshold, not sample or percent burn-in"
            );
        }
        let floor = burnin_trees.unwrap_or(0);
        let mut chains = Vec::new();
        let mut count = 0;
        // TreeAnnotator X uses no burn-in by default. The FX default is ten percent.
        for (i, p) in req.inputs.iter().enumerate() {
            let chain = i + 1;
            let burnin = req
                .chain_burnin
                .get(&chain)
                .copied()
                .or(req.burnin)
                .unwrap_or(
                    if req.compat == Compat::Beastx && req.action == Action::Annotate {
                        Burnin::Samples(0)
                    } else {
                        Burnin::Percent(10)
                    },
                );
            ctx.update(
                "Index tree records",
                i as u64,
                Some(req.inputs.len() as u64),
            )?;
            let mut eligible = 0;
            let mut previous = None;
            let mut last_step = None;
            let mut initial_step = None;
            let mut step_changes = 0;
            let total = newick::scan(p, ctx, |index, state| {
                if let Some(old)=previous{
                    ensure!(state>old,"non-increasing state at record {} in chain {chain}; supply restart segments separately",index+1);
                    let step=state.abs_diff(old);
                    initial_step.get_or_insert(step);
                    if last_step.is_some_and(|prior|prior!=step){step_changes+=1;}
                    last_step=Some(step);
                }
                previous=Some(state);

                if index>=floor && matches!(burnin,Burnin::States(s) if state>=s) {
                    eligible += 1
                }
                Ok(())
            })
            .with_context(|| format!("index tree chain {chain}"))?;
            if !matches!(burnin, Burnin::States(_)) {
                eligible = total.saturating_sub(burnin.removed(total, false).max(floor));
            }
            let retained = eligible.div_ceil(req.thin);
            ensure!(
                retained > 0,
                "chain {chain}: no retained trees (input {total}, burn-in {burnin:?})"
            );
            chains.push(Chain {
                chain,
                total,
                retained,
                first_index: total - eligible,
                first: None,
                last: None,
                burnin,
                burnin_trees,
                initial_step,
                step_changes,
            });
            count += retained;
        }
        Ok(Self {
            chains,
            count,
            passes: 1,
            external_peak: 0,
            external_clades: None,
            req,
            ctx,
        })
    }

    /// Locate a retained ordinal without reinterpreting states, percent burn-in or thinning.
    pub fn at(&mut self, mut index: usize) -> Result<(Source, Tree)> {
        for (chain, path) in self.chains.iter().zip(&self.req.inputs) {
            if index >= chain.retained {
                index -= chain.retained;
                continue;
            }
            let index = chain.first_index + index * self.req.thin;
            self.passes += 1;
            self.ctx.update("Read selected tree", 0, Some(1))?;
            let tree = newick::read_at(path, self.ctx, index, self.req.memory_limit / 4)
                .with_context(|| format!("chain {}, tree {}", chain.chain, index + 1))?;
            self.ctx.update("Read selected tree", 1, Some(1))?;
            return Ok((
                Source {
                    chain: chain.chain,
                    index,
                    state: tree.state,
                },
                tree,
            ));
        }
        anyhow::bail!("selected tree is outside the retained sample")
    }
    pub fn visit(
        &mut self,
        stage: &str,
        mut f: impl FnMut(Source, Tree) -> Result<()>,
    ) -> Result<()> {
        self.walk(stage, false, Visitor::Owned(&mut f))
    }
    pub fn packed(
        &mut self,
        stage: &str,
        attributes: bool,
        mut f: impl FnMut(Source, PackedTree<'_>) -> Result<()>,
    ) -> Result<()> {
        self.walk(stage, attributes, Visitor::Packed(&mut f))
    }
    fn walk(&mut self, stage: &str, attributes: bool, mut visitor: Visitor<'_>) -> Result<()> {
        let mut done = 0;
        self.passes += 1;
        self.ctx.update(stage, 0, Some(self.count as u64))?;
        for (chain, p) in self.chains.iter_mut().zip(&self.req.inputs) {
            let k = chain.chain;
            let start = chain
                .burnin
                .removed(chain.total, false)
                .max(chain.burnin_trees.unwrap_or(0));
            let mut eligible = 0usize;
            let mut first = None;
            let mut last = None;
            let mut select = |index: usize, state: i128| -> Result<Option<Source>> {
                if index < start || matches!(chain.burnin,Burnin::States(s) if state<s) {
                    return Ok(None);
                }
                eligible += 1;
                if !(eligible - 1).is_multiple_of(self.req.thin) {
                    return Ok(None);
                }
                let source = Source {
                    chain: k,
                    index,
                    state,
                };
                first.get_or_insert(source);
                last = Some(source);
                done += 1;
                if done % 64 == 0 {
                    self.ctx
                        .update(stage, done as u64, Some(self.count as u64))?;
                }
                Ok(Some(source))
            };
            let threads = if self.req.flag("fixed-topology") {
                1
            } else {
                self.req.threads.min(chain.total.div_ceil(2).max(1))
            };
            let budget = self.req.memory_limit / 4;
            let n = match &mut visitor {
                Visitor::Owned(f) => {
                    newick::visit_topologies(p, self.ctx, threads, budget, |index, t| {
                        if let Some(src) = select(index, t.state)? {
                            f(src, t).with_context(|| {
                                format!("chain {k}, tree {}, state {}", index + 1, src.state)
                            })?;
                        }
                        Ok(())
                    })
                }
                Visitor::Packed(f) => {
                    newick::visit_packed(p, self.ctx, threads, budget, attributes, |index, t| {
                        if let Some(src) = select(index, t.state)? {
                            f(src, t).with_context(|| {
                                format!("chain {k}, tree {}, state {}", index + 1, src.state)
                            })?;
                        }
                        Ok(())
                    })
                }
            }
            .with_context(|| format!("read tree chain {k}"))?;
            ensure!(
                n == chain.total && eligible.div_ceil(self.req.thin) == chain.retained,
                "tree input changed between scans of chain {k}"
            );
            chain.first = first;
            chain.last = last;
        }
        self.ctx.update(stage, done as u64, Some(self.count as u64))
    }
}
pub(crate) fn single(path: &str, ctx: &Context) -> Result<Tree> {
    let mut result = None;
    newick::visit(Path::new(path), ctx, |_, tree| {
        ensure!(
            result.is_none(),
            "expected a single target or reference tree"
        );
        result = Some(tree);
        Ok(())
    })?;
    result.context("empty target or reference tree")
}
