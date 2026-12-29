//! The only orchestration layer. All interactivity, terminal I/O and argument parsing
//! live outside this crate. Callers may supply a streaming source and output sink.
pub mod jobs;
pub mod monitor;
use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub const AUX_OUTPUTS: &[&str] = &[
    "audit",
    "mapping",
    "raw-trace",
    "selected-trace",
    "pdf",
    "svg",
    "panel-data",
    "tree-output",
    "clade-report",
    "tree-summary",
    "metrics",
    "matrix",
    "clade-sources",
    "snapshot-config",
];

pub fn specs(a: Action) -> &'static [Spec] {
    match a {
        Action::Combine => sophy_io::SPECS,
        Action::Annotate | Action::Treetrace => sophy_tree::SPECS,
        Action::Monitor => monitor::SPECS,
        _ => sophy_trace::SPECS,
    }
}
pub fn validate(r: &Request) -> Result<()> {
    r.validate()?;
    validate_destinations(
        r.output
            .as_deref()
            .into_iter()
            .chain(AUX_OUTPUTS.iter().filter_map(|&k| r.opt(k).map(Path::new))),
    )?;
    for (k, v) in &r.options {
        let s = specs(r.action)
            .iter()
            .find(|s| s.name == k)
            .with_context(|| format!("unsupported option --{k} for {}", r.action))?;
        if s.value.is_empty() {
            ensure!(
                matches!(v.as_str(), "true" | "false"),
                "--{k} must be true or false"
            );
        }
    }
    ensure!(
        r.inputs.iter().filter(|p| p.as_os_str() == "-").count() <= 1,
        "stdin can only be consumed once"
    );
    ensure!(
        r.action != Action::Monitor || !r.inputs.iter().any(|p| p.as_os_str() == "-"),
        "live monitoring requires a regular file"
    );
    ensure!(
        r.memory_limit >= 65536,
        "memory limit below minimum I/O buffer of 65536 bytes"
    );
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Stamp(monitor::feed::Identity, u64, Option<SystemTime>);
fn stamp(p: &Path) -> Result<Stamp> {
    let meta = p.metadata()?;
    Ok(Stamp(
        monitor::feed::identity(&meta),
        meta.len(),
        meta.modified().ok(),
    ))
}
fn track(r: &Request) -> Result<Vec<(PathBuf, Stamp)>> {
    if r.action == Action::Monitor || r.opt("particle-dir").is_some() {
        return Ok(vec![]);
    }
    r.inputs
        .iter()
        .enumerate()
        .map(|(i, p)| {
            Ok((
                p.clone(),
                stamp(p).with_context(|| format!("cannot open input {}", i + 1))?,
            ))
        })
        .collect()
}

pub fn run(r: &Request, c: &Context, out: &mut dyn Write) -> Result<()> {
    ensure!(
        !r.inputs.iter().any(|p| p.as_os_str() == "-"),
        "pass a stream via run_with_input for stdin"
    );
    run_with_input(r, c, &mut std::io::empty(), out)
}
pub fn run_with_input(
    request: &Request,
    c: &Context,
    stream: &mut dyn Read,
    out: &mut dyn Write,
) -> Result<()> {
    validate(request)?;
    c.check()?;
    c.mark("load_start");
    let mut staged;
    let mut scratch = None;
    let r = if let Some(i) = request.inputs.iter().position(|p| p.as_os_str() == "-") {
        staged = request.clone();
        let mut f = tempfile::NamedTempFile::new_in(&request.temp_dir)
            .context("cannot stage stream in temp-dir")?;
        let mut buf = [0; 65536];
        loop {
            c.check()?;
            let n = stream.read(&mut buf)?;
            if n == 0 {
                break;
            }
            ensure!(
                n as u64 <= staged.temp_limit,
                "temporary space limit exceeded staging stdin"
            );
            staged.temp_limit -= n as u64;
            f.write_all(&buf[..n])?;
            c.update("staging", request.temp_limit - staged.temp_limit, None)?;
        }
        f.flush()?;
        staged.inputs[i] = f.path().into();
        scratch = Some(f);
        &staged
    } else {
        request
    };
    let files = track(r)?;
    let outputs = OutputBatch::default();
    let session = Context {
        outputs: Some(outputs.clone()),
        ..c.clone()
    };
    let c = &session;
    let task = |out: &mut dyn Write| -> Result<()> {
        c.update("reading", 0, Some(r.inputs.len() as u64))?;
        match r.action {
            Action::Analyse | Action::Trace | Action::Demography => sophy_trace::run(r, c, out)?,
            Action::Combine => sophy_io::run(r, c, out)?,
            Action::Annotate | Action::Treetrace => sophy_tree::run(r, c, out)?,
            Action::Monitor => monitor::run(r, c, out)?,
        }
        c.check()?;
        for (i, (p, old)) in files.iter().enumerate() {
            ensure!(
                stamp(p)? == *old,
                "input {} changed during processing",
                i + 1
            )
        }
        out.flush()?;
        c.update(
            "complete",
            r.inputs.len() as u64,
            Some(r.inputs.len() as u64),
        )
    };
    let result = if let Some(p) = &r.output {
        c.atomic(p, task)
    } else {
        task(out)
    };
    drop(scratch);
    result?;
    c.check()?;
    outputs.publish()?;
    c.mark("output_closed");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Closed;
    impl Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    #[test]
    fn auxiliary_files_wait_for_main_stream_and_unique_targets() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("input.log");
        let raw = dir.path().join("raw.tsv");
        std::fs::write(&input, "state\tx\n0\t1.0\n1\t2.0\n2\t3.0\n")?;
        let mut r = Request {
            inputs: vec![input.clone()],
            options: [("raw-trace".into(), raw.to_string_lossy().to_string())].into(),
            ..Default::default()
        };
        let ctx = Context::default();
        assert!(run(&r, &ctx, &mut Closed).is_err());
        assert!(!raw.exists());
        r.output = Some(raw.clone());
        assert!(validate(&r).is_err());
        let alias = dir.path().join("linked.log");
        std::fs::hard_link(&input, &alias)?;
        r.output = Some(alias);
        assert!(validate(&r).is_err());
        r.output = Some(dir.path().join("result.json"));
        run(&r, &ctx, &mut Vec::new())?;
        assert!(raw.exists());
        assert!(r.output.as_ref().unwrap().exists());
        assert_eq!(dir.path().read_dir()?.count(), 4);
        Ok(())
    }

    #[test]
    fn cancellation_temp_limit_and_noclobber() -> Result<()> {
        let d = tempfile::tempdir()?;
        let mut r = Request {
            temp_dir: d.path().into(),
            temp_limit: 1,
            inputs: vec!["-".into()],
            output: Some(d.path().join("out")),
            ..Default::default()
        };
        let c = Context::default();
        let run =
            |r: &Request| run_with_input(r, &c, &mut &b"state\tx\n0\t1\n1\t2\n"[..], &mut vec![]);
        assert!(run(&r).is_err());
        assert_eq!(d.path().read_dir()?.count(), 0);
        r.temp_limit = 1024;
        run(&r)?;
        assert!(run(&r).is_err());
        assert_eq!(d.path().read_dir()?.count(), 1);
        r.output = None;
        c.cancel();
        assert!(run(&r).is_err());
        Ok(())
    }
}
