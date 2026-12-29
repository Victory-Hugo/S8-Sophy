//! The only orchestration layer. All interactivity, terminal I/O and argument parsing
//! live outside this crate. Callers may supply a streaming source and output sink.
pub mod channels;
pub mod jobs;
pub mod monitor;
pub mod session;
use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    time::SystemTime,
};

pub use sophy_trace::FIGURE_STYLE;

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
    match r.action {
        Action::Combine => sophy_io::validate_options(r),
        Action::Analyse | Action::Trace | Action::Demography => sophy_trace::validate_options(r),
        Action::Annotate | Action::Treetrace => sophy_tree::validate_options(r),
        Action::Monitor => Ok(()),
    }
}

#[derive(Clone, PartialEq, Eq)]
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
    // The combiner checks the *expanded* file list between passes and on close.
    // Monitor handles truncations and file identity changes as live events.
    if matches!(r.action, Action::Monitor | Action::Combine) {
        return Ok(vec![]);
    }
    let extra = ["plot-font", "target", "reference", "version-file"]
        .into_iter()
        .filter_map(|key| r.opt(key));
    let paired = r.opt("trees").into_iter().flat_map(|list| list.split(','));
    r.inputs
        .iter()
        .map(PathBuf::as_path)
        .chain(extra.chain(paired).map(Path::new))
        .enumerate()
        .map(|(i, p)| {
            Ok((
                p.to_owned(),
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
    run_checked(request, c, stream, out, None, None, None)
}

// A structured result can be exported exactly as displayed, or rendered to
// a different format after verifying that its input set has not changed.
type Inputs = Vec<(PathBuf, Stamp)>;
fn run_checked(
    request: &Request,
    c: &Context,
    stream: &mut dyn Read,
    out: &mut dyn Write,
    expected: Option<&Inputs>,
    capture: Option<&mut Inputs>,
    cache: Option<&sophy_trace::PreviewCache>,
) -> Result<()> {
    let _precision = sophy_model::precision::enter();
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
    // Freeze directory expansion before opening any output in the same directory.
    let mut expanded;
    let r = if matches!(
        r.action,
        Action::Analyse | Action::Trace | Action::Demography
    ) && r.inputs.iter().any(|p| p.is_dir())
    {
        expanded = r.clone();
        expanded.inputs = sophy_trace::input_paths(r)?;
        &expanded
    } else {
        r
    };
    let files = track(r)?;
    ensure!(
        expected.is_none_or(|prev| prev == &files),
        "inputs changed since preview, refresh before exporting"
    );
    if let Some(captured) = capture {
        captured.clone_from(&files);
    }
    let outputs = OutputBatch::default();
    let session = Context {
        outputs: Some(outputs.clone()),
        ..c.clone()
    };
    let c = &session;
    let task = |out: &mut dyn Write| -> Result<()> {
        c.update("reading", 0, Some(r.inputs.len() as u64))?;
        match r.action {
            Action::Analyse | Action::Trace | Action::Demography => {
                sophy_trace::run_with_cache(r, c, out, cache)?
            }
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
    fn recursive_inputs_are_pinned_until_auxiliary_outputs_can_publish() -> Result<()> {
        struct Replace(PathBuf);
        impl Write for Replace {
            fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
                if self.0.exists() {
                    std::fs::rename(&self.0, self.0.with_extension("old"))?;
                    std::fs::write(&self.0, "state\tx\n0\t2.0\n")?;
                }
                Ok(bytes.len())
            }
            fn flush(&mut self) -> std::io::Result<()> {
                Ok(())
            }
        }
        let dir = tempfile::tempdir()?;
        let input = dir.path().join("trace.log");
        let aux = dir.path().join("raw.tsv");
        std::fs::write(&input, "state\tx\n0\t1.0\n1\t2.0\n2\t3.0\n")?;
        let req = Request {
            inputs: vec![dir.path().into()],
            options: [
                ("raw-trace".into(), aux.to_string_lossy().to_string()),
                ("recursive".into(), "true".into()),
            ]
            .into(),
            ..Default::default()
        };
        let err = run(&req, &Context::default(), &mut Replace(input)).unwrap_err();
        assert!(
            err.to_string().contains("changed during processing"),
            "{err}"
        );
        assert!(!aux.exists());
        assert_eq!(dir.path().read_dir()?.count(), 2);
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
