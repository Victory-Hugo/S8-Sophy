use anyhow::{Result, bail, ensure};
use sophy_model::*;
use std::io::Write;
pub fn specs(a: Action) -> &'static [Spec] {
    match a {
        Action::Combine => sophy_io::SPECS,
        Action::Annotate | Action::Treetrace => sophy_tree::SPECS,
        Action::Monitor => &[],
        _ => sophy_trace::SPECS,
    }
}
pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    r.validate()?;
    c.check()?;
    for k in r.options.keys() {
        ensure!(
            specs(r.action).iter().any(|s| s.name == k),
            "unsupported option {k}"
        )
    }
    let task = |out: &mut dyn Write| -> Result<()> {
        match r.action {
            Action::Analyse | Action::Trace | Action::Demography => sophy_trace::run(r, c, out)?,
            Action::Combine => sophy_io::run(r, c, out)?,
            Action::Annotate | Action::Treetrace => sophy_tree::run(r, c, out)?,
            Action::Monitor => bail!("monitor unavailable"),
        }
        c.check()
    };
    if let Some(path) = &r.output {
        atomic(path, task)
    } else {
        task(w)
    }
}
