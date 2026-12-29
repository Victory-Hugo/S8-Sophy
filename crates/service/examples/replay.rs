//! Minimal non-interactive host of the service. It deliberately has no app dependencies.
use anyhow::{Context as _, Result};
use sophy_model::{Context, Request};
use std::io;

fn main() -> Result<()> {
    let path = std::env::args_os()
        .nth(1)
        .context("supply a request JSON file")?;
    let request = Request::read_config(std::fs::File::open(path)?)?;
    sophy_service::run_with_input(
        &request,
        &Context::default(),
        &mut io::stdin().lock(),
        &mut io::stdout().lock(),
    )
}
