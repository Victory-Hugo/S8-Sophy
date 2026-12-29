use anyhow::{Context as _, Result, bail, ensure};
use sophy_model::{Burnin, Compat, Request, Spec, reader};
use std::{
    collections::HashSet,
    fs,
    io::BufRead,
    path::{Path, PathBuf},
};

pub const SPECS: &[Spec] = &[
    Spec::new(
        "fx-gui-renumber",
        "",
        "BEAST.app GUI checkbox behavior: keep the inferred interval (unlike --renumber)",
    ),
    Spec::new(
        "trees",
        "",
        "Require rooted Newick or NEXUS (otherwise detect from contents)",
    ),
    Spec::new(
        "renumber",
        "",
        "Number retained records from zero in unit steps",
    ),
    Spec::new(
        "renumber-step",
        "STATES",
        "Positive output state interval from zero, instead of --renumber",
    ),
    Spec::new(
        "keep-states",
        "",
        "Preserve source states exactly, rejecting overlaps",
    ),
    Spec::new(
        "resample",
        "STATES",
        "Positive state interval, anchored to first retained state (FX uses zero)",
    ),
    Spec::new(
        "resample-start",
        "STATE",
        "Absolute anchor for --resample in Sophy mode",
    ),
    Spec::new(
        "thin-offset",
        "SAMPLES",
        "Skip this many post-burn-in records before --thin (default 0)",
    ),
    Spec::new(
        "include-every",
        "N",
        "Keep every Nth sample (FX applies its original state rule)",
    ),
    Spec::new(
        "x-burnin-percent",
        "PERCENT",
        "X only, round percent to nearest integer before per-file rounding",
    ),
    Spec::new(
        "scale",
        "FACTOR",
        "Positive time factor, only designated columns or Sophy tree lengths",
    ),
    Spec::new(
        "strip",
        "",
        "Remove tree annotations (X preserves tree-level attributes)",
    ),
    Spec::new(
        "decimal",
        "",
        "Convert numeric cells or branches to decimal per compatibility profile",
    ),
    Spec::new(
        "mapping",
        "PATH",
        "TSV linking every retained output record to its source",
    ),
    Spec::new(
        "audit",
        "PATH",
        "TSV for retained and discarded samples with reasons, instead of --mapping",
    ),
    Spec::new(
        "preview",
        "",
        "Show the plan, actual ranges, counts and warnings without writing data",
    ),
    Spec::new(
        "lossless",
        "",
        "Validate one input and copy bytes after decompression, or inspect with --preview",
    ),
    Spec::new(
        "split-restarts",
        "",
        "Allow detected restarts as separate segments, requires explicit renumbering",
    ),
    Spec::new(
        "particle-dir",
        "DIR",
        "Resolve a single input name in particle0..particleN-1",
    ),
    Spec::new(
        "particles",
        "N",
        "Number of particle subdirectories for --particle-dir",
    ),
    Spec::new(
        "discover",
        "",
        "Find chain.log or --trees chain.trees under input directories",
    ),
    Spec::new(
        "categorical",
        "NAMES",
        "Comma-separated log columns to treat as labels, even for numeric codes",
    ),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Log,
    Tree,
}

pub(super) struct Options<'a> {
    pub r: &'a Request,
    pub kind: Kind,
    pub paths: Vec<PathBuf>,
    pub resample: Option<i128>,
    pub anchor: Option<i128>,
    pub interval: Option<i128>,
    pub every: Option<usize>,
    pub thin_offset: usize,
    pub scale: Option<f64>,
    pub x_percent: Option<u8>,
    pub preview: bool,
    pub split: bool,
    pub decimal: bool,
    pub strip: bool,
    pub lossless: bool,
    pub keep: bool,
    pub categorical: HashSet<&'a str>,
}
fn detect(path: &Path) -> Result<Kind> {
    let mut input = reader(path)?;
    loop {
        let bytes = input.fill_buf()?;
        ensure!(!bytes.is_empty(), "empty input");
        let end = bytes.iter().position(|&b| b == b'\n');
        let mut s = &bytes[..end.unwrap_or(bytes.len())];
        s = s
            .strip_prefix(&[0xef, 0xbb, 0xbf])
            .unwrap_or(s)
            .trim_ascii_start();
        let begins = |word: &[u8]| {
            s.get(..word.len())
                .is_some_and(|v| v.eq_ignore_ascii_case(word))
        };
        if begins(b"#nexus")
            || begins(b"begin ")
            || begins(b"tree ")
            || begins(b"translate ")
            || begins(b"[&r]")
            || s.starts_with(b"(")
        {
            return Ok(Kind::Tree);
        }
        if s.starts_with(b"[") && s.contains(&b'(') && s.ends_with(b";") {
            return Ok(Kind::Tree);
        }
        if !s.is_empty() && !matches!(s[0], b'#' | b'[' | b'/') {
            return Ok(Kind::Log);
        }
        if let Some(i) = end {
            input.consume(i + 1)
        } else {
            let n = bytes.len();
            input.consume(n);
            input.skip_until(b'\n')?;
        }
    }
}
fn visit_inputs(
    r: &Request,
    mut check: impl FnMut() -> Result<()>,
    mut accept: impl FnMut(PathBuf),
) -> Result<()> {
    if let Some(dir) = r.opt("particle-dir") {
        ensure!(
            !r.flag("discover") && r.inputs.len() == 1,
            "--particle-dir requires one log basename"
        );
        let name = &r.inputs[0];
        ensure!(
            name.file_name() == Some(name.as_os_str()),
            "expected a log basename"
        );
        let n = r
            .opt("particles")
            .context("--particles required")?
            .parse::<usize>()?;
        ensure!(n > 0, "particle count must be positive");
        for i in 0..n {
            check()?;
            let path = Path::new(dir).join(format!("particle{i}")).join(name);
            ensure!(path.is_file(), "missing particle {i} input");
            accept(path);
        }
    } else if r.flag("discover") {
        ensure!(
            r.opt("particles").is_none(),
            "--particles requires --particle-dir"
        );
        let target = if r.flag("trees") {
            "chain.trees"
        } else {
            "chain.log"
        };
        for dir in &r.inputs {
            check()?;
            let mut stack = vec![fs::read_dir(dir)?];
            while let Some(entries) = stack.last_mut() {
                check()?;
                let Some(entry) = entries.next() else {
                    stack.pop();
                    continue;
                };
                let entry = entry?;
                let kind = entry.file_type()?;
                if kind.is_dir() {
                    stack.push(fs::read_dir(entry.path())?);
                } else if kind.is_file() && entry.file_name() == target {
                    accept(entry.path());
                }
            }
        }
    } else {
        if let Some(value) = r.opt("particles") {
            ensure!(
                r.compat == Compat::Beast2,
                "--particles requires --particle-dir"
            );
            value.parse::<i32>().context("invalid FX particle count")?;
        }
        for path in &r.inputs {
            check()?;
            accept(path.clone());
        }
    }
    Ok(())
}

pub fn expand(r: &Request) -> Result<Vec<PathBuf>> {
    let mut paths = vec![];
    visit_inputs(r, || Ok(()), |path| paths.push(path))?;
    if r.flag("discover") {
        paths.sort();
    }
    ensure!(!paths.is_empty(), "no matching input files");
    Ok(paths)
}
/// Keep only one path while validating every particle and walking all roots.
/// Discovery sorts globally, explicit and numbered inputs keep their order.
pub fn first_combine_input(r: &Request, check: impl FnMut() -> Result<()>) -> Result<PathBuf> {
    let sorted = r.flag("discover");
    let mut first = None;
    visit_inputs(r, check, |path| {
        if first.as_ref().is_none_or(|old| sorted && &path < old) {
            first = Some(path);
        }
    })?;
    first.context("no matching input files")
}

fn output_key(path: &Path) -> Result<PathBuf> {
    ensure!(
        matches!(fs::symlink_metadata(path),Err(ref e) if e.kind()==std::io::ErrorKind::NotFound),
        "refusing existing output"
    );
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    Ok(parent
        .canonicalize()?
        .join(path.file_name().context("invalid output name")?))
}

impl<'a> Options<'a> {
    pub fn new(r: &'a Request) -> Result<Self> {
        let mut opt = Self::parameters(r)?;
        let paths = expand(r)?;
        ensure!(
            r.chain_burnin.keys().all(|&n| n > 0 && n <= paths.len()),
            "chain number outside the expanded input list (1..={})",
            paths.len()
        );
        ensure!(
            !opt.lossless || paths.len() == 1,
            "--lossless requires one file"
        );
        let kind = if r.flag("trees") {
            Kind::Tree
        } else {
            detect(&paths[0])?
        };
        if kind == Kind::Log && opt.strip {
            bail!("--strip only applies to trees")
        }
        if kind == Kind::Tree {
            ensure!(
                r.columns.is_empty() && r.opt("categorical").is_none(),
                "log column options do not apply to trees"
            )
        }
        opt.kind = kind;
        opt.paths = paths;
        Ok(opt)
    }

    /// Resolve option conflicts independently of input expansion and type probing.
    pub(super) fn parameters(r: &'a Request) -> Result<Self> {
        ensure!(r.thin > 0, "thin must be positive");
        let x = r.compat == Compat::Beastx;
        let fx = r.compat == Compat::Beast2;
        let positive = |k: &str| -> Result<Option<i128>> {
            let v = r
                .opt(k)
                .map(str::parse::<i128>)
                .transpose()
                .with_context(|| format!("invalid --{k}"))?;
            ensure!(v.is_none_or(|v| v > 0), "--{k} must be positive");
            Ok(v)
        };
        let resample = positive("resample")?;
        let every = positive("include-every")?
            .map(usize::try_from)
            .transpose()?;
        let anchor = r
            .opt("resample-start")
            .map(str::parse::<i128>)
            .transpose()?;
        let thin_offset = r
            .opt("thin-offset")
            .map(str::parse::<usize>)
            .transpose()?
            .unwrap_or(0);
        ensure!(
            anchor.is_none() || (resample.is_some() && r.compat == Compat::Sophy),
            "--resample-start requires --resample in Sophy mode"
        );
        ensure!(
            usize::from(resample.is_some())
                + usize::from(every.is_some())
                + usize::from(r.thin != 1)
                <= 1,
            "choose one of --resample, --include-every, --thin"
        );
        ensure!(
            thin_offset == 0 || resample.is_none(),
            "--thin-offset conflicts with --resample"
        );
        let mut interval = positive("renumber-step")?;
        if r.flag("renumber") {
            ensure!(
                interval.is_none(),
                "--renumber conflicts with --renumber-step"
            );
            interval = Some(1)
        }
        let keep = r.flag("keep-states");
        ensure!(
            !r.flag("fx-gui-renumber")
                || (fx && interval.is_none() && !keep && !r.flag("lossless")),
            "--fx-gui-renumber requires beast2 without other numbering options"
        );
        ensure!(
            !keep || interval.is_none(),
            "--keep-states conflicts with renumbering"
        );
        let split = r.flag("split-restarts");
        ensure!(
            !split || interval.is_some(),
            "--split-restarts requires explicit renumbering"
        );
        let scale = r.opt("scale").map(str::parse::<f64>).transpose()?;
        ensure!(
            scale.is_none_or(|v| v.is_finite() && v > 0.),
            "--scale requires a positive finite factor"
        );
        ensure!(!fx || scale.is_none(), "--scale is not a BEAST 2 operation");
        let x_percent = if let Some(value) = r.opt("x-burnin-percent") {
            ensure!(
                x && r.burnin.is_none(),
                "--x-burnin-percent requires beastx without another global burn-in"
            );
            let value = value.parse::<f64>()?;
            ensure!((0.0..=100.0).contains(&value), "burn-in outside 0..100");
            Some(value.round() as u8)
        } else {
            None
        };
        let decimal = r.flag("decimal");
        let strip = r.flag("strip");
        let lossless = r.flag("lossless");
        let preview = r.flag("preview");
        ensure!(
            r.opt("mapping").is_none() || r.opt("audit").is_none(),
            "choose --mapping or --audit"
        );
        if let Some(p) = r.opt("mapping").or_else(|| r.opt("audit")) {
            let key = output_key(Path::new(p))?;
            if let Some(out) = &r.output {
                ensure!(
                    output_key(out)? != key,
                    "mapping and primary output must differ"
                )
            }
        }
        if lossless {
            ensure!(
                r.inputs.len() == 1
                    && !decimal
                    && !strip
                    && scale.is_none()
                    && interval.is_none()
                    && resample.is_none()
                    && every.is_none()
                    && r.thin == 1
                    && thin_offset == 0
                    && r.columns.is_empty()
                    && x_percent.is_none()
                    && r.chain_burnin.is_empty()
                    && matches!(
                        r.burnin,
                        None | Some(Burnin::Samples(0) | Burnin::Percent(0))
                    ),
                "--lossless requires a single unfiltered input"
            );
        }
        let categorical = r
            .opt("categorical")
            .into_iter()
            .flat_map(|s| s.split(','))
            .collect();
        Ok(Self {
            r,
            kind: Kind::Log,
            paths: Vec::new(),
            resample,
            anchor,
            interval,
            every,
            thin_offset,
            scale,
            x_percent,
            preview,
            split,
            decimal,
            strip,
            lossless,
            keep,
            categorical,
        })
    }
    pub fn burn(&self, chain: usize) -> Burnin {
        if self.lossless {
            return Burnin::Samples(0);
        }
        self.r
            .chain_burnin
            .get(&chain)
            .copied()
            .or(self.r.burnin)
            .or(self.x_percent.map(Burnin::Percent))
            .unwrap_or(if self.r.compat == Compat::Beastx {
                Burnin::Samples(0)
            } else {
                Burnin::Percent(10)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn burnin_limits_apply_after_directory_expansion() -> Result<()> {
        let root = tempfile::tempdir()?;
        for i in 0..2 {
            let chain = root.path().join(format!("chain_s{i}"));
            fs::create_dir(&chain)?;
            fs::write(chain.join("chain.log"), "state\tx\n0\t1\n")?;
        }
        let mut r = Request {
            action: sophy_model::Action::Combine,
            inputs: vec![root.path().to_path_buf()],
            options: [("discover".to_owned(), "true".to_owned())].into(),
            ..Default::default()
        };
        r.chain_burnin.insert(2, Burnin::Samples(0));
        let opt = Options::new(&r)?;
        assert_eq!(opt.paths.len(), 2);
        assert_eq!(opt.burn(2), Burnin::Samples(0));
        r.chain_burnin.insert(3, Burnin::Samples(0));
        assert!(Options::new(&r).is_err());
        Ok(())
    }
}
