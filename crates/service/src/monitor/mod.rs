//! Live diagnostics. Polling and rendering are independent; a frame is a consistent
//! vector of per-source committed byte boundaries, not a shared wall-clock cutoff.
pub(crate) mod feed;
use anyhow::{Context as _, Result, ensure};
use feed::{Boundary, Feed};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sophy_model::{Burnin, Context, Format, Request, Spec};
use std::{
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

pub const SPECS: &[Spec] = &[
    Spec::new(
        "follow",
        "",
        "Continue until cancelled; emit changed snapshots as JSON lines",
    ),
    Spec::new(
        "interval-ms",
        "MS",
        "Poll interval in milliseconds, 10..3600000, default 1000",
    ),
    Spec::new(
        "snapshots",
        "N",
        "Stop after N changed frames (implies follow)",
    ),
    Spec::new(
        "trees",
        "PATHS",
        "Paired tree paths in chain order, comma-separated or JSON array",
    ),
    Spec::new(
        "intersection",
        "",
        "Use only exact log and tree state matches",
    ),
    Spec::new(
        "common-prefix",
        "",
        "Use equal retained prefixes for cross-chain diagnostics",
    ),
    Spec::new(
        "elapsed-seconds",
        "SECONDS",
        "Measured uninterrupted retained span per chain, comma-separated, static only",
    ),
    Spec::new(
        "curve-every",
        "N",
        "Compute diagnostic history every N retained observations by original state",
    ),
    Spec::new(
        "curve-points",
        "N",
        "Up to N diagnostic cutoffs including the latest retained state (1..512)",
    ),
    Spec::new("cutoffs", "JSON", "Replay verified committed prefixes only"),
    Spec::new(
        "snapshot-config",
        "PATH",
        "Write replay request for final snapshot, without outputs",
    ),
    Spec::new(
        "preview-points",
        "N",
        "Maximum point budget for chronological first/min/max/last display, default 200",
    ),
];

#[derive(Debug, Clone, Deserialize, Serialize, Default)]
pub struct Cutoff {
    pub log: Option<Boundary>,
    pub tree: Option<Boundary>,
}

#[derive(Default)]
struct Trace {
    decoder: sophy_io::LogDecoder,
    names: Vec<String>,
    indices: Vec<usize>,
    states: Vec<i128>,
    values: Vec<Vec<f64>>,
}
impl Trace {
    fn append(&mut self, bytes: &[u8], columns: &[String], budget: u64) -> Result<u64> {
        let Self {
            decoder,
            names,
            indices,
            states,
            values,
        } = self;
        let before = states.len();
        let result = decoder.push(bytes, |header, row| {
            ensure!(
                row.segment == 1,
                "restart: step change or non-increasing state at line {}",
                row.line
            );
            if indices.is_empty() {
                if columns.is_empty() {
                    // Automatic monitoring follows every numeric field. Infer
                    // the shape only from the first complete row of a source.
                    // Later malformed or nonfinite values still fail that
                    // chain atomically, as for explicit column selections.
                    for (i, cell) in row.values.iter().enumerate().skip(1) {
                        if cell.parse::<f64>().is_ok() {
                            names.push(header[i].clone());
                            indices.push(i);
                        }
                    }
                    ensure!(!indices.is_empty(), "no numeric column, specify --column");
                } else {
                    for name in columns {
                        let i = header
                            .iter()
                            .position(|s| s == name)
                            .context("selected column missing")?;
                        ensure!(i > 0, "state is not a parameter");
                        indices.push(i);
                        names.push(name.clone());
                    }
                }
                values.resize_with(indices.len(), Vec::new);
            }
            ensure!(
                (states.len() + 1) as u64 <= budget / (64 + 16 * indices.len() as u64),
                "memory limit exceeded by live trace"
            );
            for (&i, column) in indices.iter().zip(values.iter_mut()) {
                let n = row.values[i].parse::<f64>().with_context(|| {
                    format!("invalid numeric cell at line {} column {}", row.line, i + 1)
                })?;
                ensure!(
                    n.is_finite(),
                    "nonfinite cell at line {} column {}",
                    row.line,
                    i + 1
                );
                column.push(n);
            }
            states.push(row.state);
            Ok(())
        });
        // The feed commits byte boundaries only after this whole chunk is
        // accepted. An error after valid rows must not advance the frame.
        if let Err(error) = result {
            states.truncate(before);
            if before == 0 {
                indices.clear();
                names.clear();
                values.clear();
            } else {
                for column in values {
                    column.truncate(before);
                }
            }
            return Err(error);
        }
        Ok(decoder.offset())
    }
}

#[derive(Default)]
struct Trees {
    decoder: sophy_io::newick::Decoder,
    states: Vec<i128>,
}
impl Trees {
    fn append(&mut self, bytes: &[u8], budget: u64, paired: bool) -> Result<u64> {
        let before = self.states.len();
        let accept = |tree: sophy_io::newick::Tree| {
            ensure!(
                self.states.last().is_none_or(|&x| x < tree.state),
                "restart: repeated or reversed tree state"
            );
            ensure!(
                (self.states.len() + 1) as u64 <= budget / 32,
                "memory limit exceeded by tree index"
            );
            self.states.push(tree.state);
            Ok(())
        };
        let result = if paired {
            self.decoder.push_identified(bytes, accept)
        } else {
            self.decoder.push(bytes, accept)
        };
        if let Err(error) = result {
            self.states.truncate(before);
            return Err(error);
        }
        Ok(self.decoder.offset())
    }
}
struct Chain {
    log: Option<Feed>,
    tree: Option<Feed>,
    trace: Trace,
    trees: Trees,
    error: Option<String>,
}
impl Chain {
    fn poll(&mut self, r: &Request, c: &Context, budget: u64) -> Result<bool> {
        if self.error.is_some() {
            return Ok(false);
        }
        let mut changed = false;
        if let Some(f) = &mut self.log {
            changed |= f.poll(c, budget, |b| self.trace.append(b, &r.columns, budget))?;
        }
        if let Some(f) = &mut self.tree {
            changed |= f.poll(c, budget, |b| {
                self.trees.append(b, budget, self.log.is_some())
            })?;
        }
        Ok(changed)
    }
    fn cutoff(&self) -> Cutoff {
        Cutoff {
            log: self.log.as_ref().map(|f| f.committed.clone()),
            tree: self.tree.as_ref().map(|f| f.committed.clone()),
        }
    }
    fn states(&self) -> &[i128] {
        if self.log.is_some() {
            &self.trace.states
        } else {
            &self.trees.states
        }
    }
    fn select(&self, r: &Request, id: usize) -> Vec<usize> {
        if self.error.is_some() {
            return vec![];
        }
        let states = self.states();
        let skip = match r.burn(id) {
            Burnin::States(n) => states.partition_point(|&s| s < n),
            other => other.removed(states.len(), false),
        };
        (skip..states.len())
            .step_by(r.thin)
            .filter(|&i| {
                !r.flag("intersection") || self.trees.states.binary_search(&states[i]).is_ok()
            })
            .collect()
    }
    fn pairing(&self) -> Value {
        if self.log.is_none() || self.tree.is_none() {
            return Value::Null;
        }
        let log = &self.trace.states;
        let trees = &self.trees.states;
        let mut n = 0;
        let mut first = None;
        for &t in trees {
            if log.binary_search(&t).is_ok() {
                n += 1
            } else if first.is_none() {
                first = Some(t)
            }
        }
        json!({"matched":n,"unmatched_log":log.len()-n,"unmatched_tree":trees.len()-n,
 "tree_fraction":(!trees.is_empty()).then(||n as f64/trees.len() as f64),"first_unmatched_tree":first,
 "first_unmatched_log":log.iter().find(|x|trees.binary_search(x).is_err())})
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Frame {
    pub generation: u64,
    pub observed_seconds: f64,
    pub chains: Vec<Value>,
    pub parameters: Vec<Value>,
    pub cutoffs: Vec<Cutoff>,
}
impl Frame {
    /// Snapshot the boundaries that were actually shown, even if the source
    /// grows while the user edits a destination or the request is queued.
    pub fn export_request(&self, r: &Request) -> Result<Request> {
        let mut saved = self.replay(r)?;
        saved.output.clone_from(&r.output);
        if let Some(path) = r.opt("snapshot-config") {
            saved.options.insert("snapshot-config".into(), path.into());
        }
        Ok(saved)
    }
    pub fn replay(&self, r: &Request) -> Result<Request> {
        ensure!(
            self.chains.iter().all(|ch| ch["error"].is_null()),
            "resolve failed chains before snapshot export"
        );
        let mut saved = r.clone();
        saved.output = None;
        for name in ["follow", "snapshots", "snapshot-config"] {
            saved.options.remove(name);
        }
        saved
            .options
            .insert("cutoffs".into(), serde_json::to_string(&self.cutoffs)?);
        Ok(saved)
    }
}

pub struct Monitor {
    r: Request,
    chains: Vec<Chain>,
    generation: u64,
    started: Instant,
    budget: u64,
    elapsed: Vec<f64>,
    curve: Option<usize>,
    curve_points: Option<usize>,
    points: usize,
    pub interval: Duration,
    pub frames: Option<u64>,
}

struct Column<'a> {
    name: &'a str,
    sources: Vec<(usize, usize)>,
    history: Option<History>,
}
struct History {
    axis: usize,
    count: usize,
    stride: Option<usize>,
}
fn paths(s: &str) -> Result<Vec<PathBuf>> {
    if s.starts_with('[') {
        Ok(serde_json::from_str(s)?)
    } else {
        Ok(s.split(',').map(PathBuf::from).collect())
    }
}
fn tree_path(p: &Path) -> bool {
    p.extension().and_then(|x| x.to_str()).is_some_and(|s| {
        matches!(
            s.to_lowercase().as_str(),
            "trees" | "tree" | "tre" | "nex" | "nexus" | "nwk" | "newick"
        )
    })
}
impl Monitor {
    pub fn new(r: &Request) -> Result<Self> {
        r.validate()?;
        ensure!(
            r.format != Format::Native,
            "monitor supports JSON lines and TSV"
        );
        let interval = r.opt("interval-ms").unwrap_or("1000").parse::<u64>()?;
        ensure!(
            (10..=3600000).contains(&interval),
            "interval must be 10..3600000 ms"
        );
        let frames = if let Some(x) = r.opt("snapshots") {
            let n = x.parse()?;
            ensure!(n > 0, "snapshots must be positive");
            Some(n)
        } else if r.flag("follow") {
            None
        } else {
            Some(1)
        };
        let paired = r.opt("trees").map(paths).transpose()?;
        let n = r.inputs.len();
        ensure!(
            paired.as_ref().is_none_or(|v| v.len() == n),
            "supply one tree path per log"
        );
        ensure!(
            !r.flag("intersection") || paired.is_some(),
            "intersection requires --trees"
        );
        let stops: Option<Vec<Cutoff>> = r.opt("cutoffs").map(serde_json::from_str).transpose()?;
        ensure!(
            stops
                .as_ref()
                .is_none_or(|v| v.len() == n && frames == Some(1)),
            "cutoffs require one static frame and one entry per chain"
        );
        let elapsed = r
            .opt("elapsed-seconds")
            .map(|s| {
                s.split(',')
                    .map(str::parse::<f64>)
                    .collect::<Result<Vec<_>, _>>()
            })
            .transpose()?
            .unwrap_or_default();
        ensure!(
            elapsed.is_empty()
                || (frames == Some(1)
                    && elapsed.len() == n
                    && elapsed.iter().all(|s| s.is_finite() && *s > 0.)),
            "provide one positive measured duration per static chain"
        );
        let curve = r.opt("curve-every").map(str::parse::<usize>).transpose()?;
        ensure!(curve != Some(0), "curve interval must be positive");
        let curve_points = r.opt("curve-points").map(str::parse::<usize>).transpose()?;
        ensure!(
            curve_points.is_none_or(|n| (1..=512).contains(&n)),
            "curve-points must be 1..512"
        );
        ensure!(
            curve_points.is_none() || curve.is_none(),
            "choose either curve-every or curve-points"
        );
        let points = r.opt("preview-points").unwrap_or("200").parse()?;
        ensure!(
            (4..=1_000_000).contains(&points),
            "preview-points must be 4..1000000"
        );
        let budget = r.memory_limit / (n as u64 * 4);
        ensure!(
            budget >= 65536,
            "memory limit insufficient for live cursors"
        );
        let mut chains = vec![];
        for (i, p) in r.inputs.iter().enumerate() {
            let tree_only = tree_path(p) && paired.is_none();
            let tp = if tree_only {
                Some(p)
            } else {
                paired.as_ref().map(|v| &v[i])
            };
            let stop = stops.as_ref().map(|v| v[i].clone()).unwrap_or_default();
            ensure!(
                stops.is_none()
                    || (stop.log.is_some() != tree_only && stop.tree.is_some() == tp.is_some()),
                "snapshot source mismatch"
            );
            chains.push(Chain {
                log: (!tree_only).then(|| Feed::open(p, stop.log)),
                tree: tp.map(|p| Feed::open(p, stop.tree)),
                trace: Trace {
                    decoder: sophy_io::LogDecoder::with_limit(budget),
                    ..Trace::default()
                },
                trees: Trees {
                    decoder: sophy_io::newick::Decoder::with_limit(budget),
                    states: vec![],
                },
                error: None,
            });
        }
        Ok(Self {
            r: r.clone(),
            chains,
            generation: 0,
            started: Instant::now(),
            budget,
            elapsed,
            curve,
            curve_points,
            points,
            interval: Duration::from_millis(interval),
            frames,
        })
    }

    pub fn poll(&mut self, c: &Context) -> Result<Option<Frame>> {
        let _precision = sophy_model::precision::enter();
        let mut dirty = self.generation == 0;
        for ch in &mut self.chains {
            c.check()?;
            match ch.poll(&self.r, c, self.budget) {
                Ok(x) => dirty |= x,
                Err(e) => {
                    c.check()?;
                    if self.frames == Some(1) {
                        return Err(e);
                    }
                    ch.error = Some(format!("{e:#}"));
                    dirty = true;
                }
            }
        }
        if !dirty {
            return Ok(None);
        }
        self.generation += 1;
        Ok(Some(self.snapshot(c)?))
    }

    // Fixed intervals use the first contributing chain. A bounded curve
    // uses the chain that reaches furthest and includes its final draw.
    fn history(&self, selected: &[Vec<usize>], column: &Column<'_>) -> Option<History> {
        if let Some(n) = self.curve_points {
            let (axis, &(chain, _)) =
                column
                    .sources
                    .iter()
                    .enumerate()
                    .max_by_key(|&(_, &(i, _))| {
                        selected[i].last().map(|&j| self.chains[i].trace.states[j])
                    })?;
            Some(History {
                axis,
                count: n.min(selected[chain].len()),
                stride: None,
            })
        } else {
            let stride = self.curve?;
            let &(chain, _) = column.sources.first()?;
            Some(History {
                axis: 0,
                count: selected[chain].len() / stride,
                stride: Some(stride),
            })
        }
    }

    fn snapshot(&self, c: &Context) -> Result<Frame> {
        let r = &self.r;
        let selected: Vec<_> = self
            .chains
            .iter()
            .enumerate()
            .map(|(i, ch)| ch.select(r, i + 1))
            .collect();
        let mut chains = vec![];
        // Retain first-seen column order even for partially overlapping
        // headers. One pass avoids a full header scan for every statistic.
        let mut columns = Vec::new();
        let mut seen = std::collections::HashMap::new();
        for (i, (ch, ix)) in self.chains.iter().zip(&selected).enumerate() {
            let states = ch.states();
            for (col, name) in ch.trace.names.iter().enumerate() {
                let slot = *seen.entry(name.as_str()).or_insert_with(|| {
                    columns.push(Column {
                        name,
                        sources: Vec::new(),
                        history: None,
                    });
                    columns.len() - 1
                });
                let sources = &mut columns[slot].sources;
                if !ix.is_empty() && sources.last().is_none_or(|&(id, _)| id != i) {
                    sources.push((i, col));
                }
            }
            let restart = ch.error.as_ref().is_some_and(|s| s.contains("restart:"));
            chains.push(json!({"chain":i+1,"segment":if restart{2}else{1},"status":if restart{"restarted"}else if ch.error.is_some(){"failed"}else if states.is_empty(){"waiting"}else{"ready"},
 "error":ch.error,"complete":states.len(),"retained":ix.len(),"latest":states.last(),"first":ix.first().map(|&j|states[j]),"cutoff":ix.last().map(|&j|states[j]),
 "log_updated":ch.log.as_ref().and_then(Feed::updated),"tree_updated":ch.tree.as_ref().and_then(Feed::updated),
 "tree_count":ch.trees.states.len(),"tree_latest":ch.trees.states.last(),"pairing":ch.pairing()}));
        }
        // Budget the JSON display independently of the compact numeric
        // columns. A consumer can still be rendering the previous frame.
        // Charge before doing prefix work or allocating any large previews.
        let mut remaining = r.memory_limit / if self.frames == Some(1) { 2 } else { 4 };
        for column in &mut columns {
            c.check()?;
            column.history = self.history(&selected, column);
            // A pair is an array of two arbitrary-precision JSON numbers,
            // including the vector and strings. Summary objects include keys.
            let mut bytes = 2048_u64;
            for &(i, _) in &column.sources {
                bytes =
                    bytes.saturating_add(4096 + 224 * self.points.min(selected[i].len()) as u64);
            }
            if let Some(History { count, .. }) = column.history {
                let entry =
                    2048_u64.saturating_add(96_u64.saturating_mul(column.sources.len() as u64));
                bytes = bytes.saturating_add(entry.saturating_mul(count as u64));
            }
            remaining=remaining.checked_sub(bytes).context(
                "memory limit exceeded by monitor preview or history · lower preview-points or curve-points, increase curve-every, or select fewer columns"
            )?;
        }
        let mut parameters = Vec::with_capacity(columns.len());
        for Column {
            name,
            sources,
            history: plan,
        } in columns
        {
            c.check()?;
            let mut values = vec![];
            let mut records = vec![];
            let mut axes = vec![];
            for (i, col) in sources {
                let chain = &self.chains[i];
                let indices = &selected[i];
                let x: Vec<_> = indices
                    .iter()
                    .map(|&j| chain.trace.values[col][j])
                    .collect();
                let states: Vec<_> = indices.iter().map(|&j| chain.trace.states[j]).collect();
                let step = states
                    .windows(2)
                    .next()
                    .map(|p| p[1].abs_diff(p[0]))
                    .unwrap_or(1);
                let regular = states.windows(2).all(|p| p[1].abs_diff(p[0]) == step);
                let summary =
                    sophy_trace::summarize(&x, if regular { step as f64 } else { 1. }, r.compat)?;
                let seconds = self.elapsed.get(i);
                records.push(json!({"chain":i+1,"summary":summary,"act_unit":if regular{"states"}else{"retained observations"},
 "elapsed_seconds":seconds,"timing_source":if seconds.is_some(){"user-measured retained span"}else{"unavailable"},
 "ess_per_hour":seconds.and_then(|t|summary.ess.map(|e|e*3600./t)),
 "preview":envelope(&states,&x,self.points)}));
                values.push(x);
                axes.push(states);
            }
            let refs: Vec<_> = values.iter().map(Vec::as_slice).collect();
            let cross = sophy_trace::diagnostics(&refs, r.flag("common-prefix"));
            let mut history = vec![];
            if let Some(History {
                axis,
                count,
                stride,
            }) = plan
            {
                let axis = &axes[axis];
                for pos in 1..=count {
                    let end = match stride {
                        Some(step) => pos * step,
                        None => {
                            ((pos as u128) * (axis.len() as u128)).div_ceil(count as u128) as usize
                        }
                    };
                    let state = axis[end - 1];
                    c.check()?;
                    let prefixes: Vec<_> = axes
                        .iter()
                        .zip(&values)
                        .map(|(a, v)| &v[..a.partition_point(|s| *s <= state)])
                        .collect();
                    let ess = prefixes
                        .iter()
                        .map(|v| {
                            if v.is_empty() {
                                Ok(None)
                            } else {
                                Ok(sophy_trace::summarize(v, 1., r.compat)?.ess)
                            }
                        })
                        .collect::<Result<Vec<_>>>()?;
                    history.push(json!({"state":state,"ess":ess,"diagnostics":sophy_trace::diagnostics(&prefixes,r.flag("common-prefix"))}));
                }
            }
            let mut parameter = json!({"column":name,"diagnostics":cross});
            parameter["chains"] = Value::Array(records);
            parameter["history"] = Value::Array(history);
            parameters.push(parameter);
        }
        Ok(Frame {
            generation: self.generation,
            observed_seconds: self.started.elapsed().as_secs_f64(),
            chains,
            parameters,
            cutoffs: self.chains.iter().map(Chain::cutoff).collect(),
        })
    }
}

/// Preserve temporal order even when the maximum precedes the minimum in a bucket.
pub fn envelope(states: &[i128], x: &[f64], points: usize) -> Vec<(i128, f64)> {
    let mut result = Vec::new();
    let width = x.len().div_ceil((points / 4).max(1)).max(1);
    for (i, b) in x.chunks(width).enumerate() {
        let mut lo = 0;
        let mut hi = 0;
        for j in 1..b.len() {
            if b[j] < b[lo] {
                lo = j
            }
            if b[j] > b[hi] {
                hi = j
            }
        }
        let mut prev = None;
        for j in [0, lo.min(hi), lo.max(hi), b.len() - 1] {
            if Some(j) != prev {
                result.push((states[i * width + j], b[j]));
                prev = Some(j);
            }
        }
    }
    result
}

pub fn run(r: &Request, c: &Context, out: &mut dyn Write) -> Result<()> {
    let mut mon = Monitor::new(r)?;
    if r.format == Format::Tsv {
        writeln!(
            out,
            "generation\tchain\tstatus\tcomplete\tretained\tcutoff\tparameters_json"
        )?
    }
    loop {
        if let Some(f) = mon.poll(c)? {
            match r.format {
                Format::Tsv => {
                    for ch in &f.chains {
                        writeln!(
                            out,
                            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                            f.generation,
                            ch["chain"],
                            ch["status"].as_str().unwrap_or("unknown"),
                            ch["complete"],
                            ch["retained"],
                            ch["cutoff"],
                            serde_json::to_string(&f.parameters)?
                        )?
                    }
                }
                _ => {
                    serde_json::to_writer(&mut *out, &f)?;
                    writeln!(out)?;
                }
            }
            out.flush()?;
            if mon.frames == Some(f.generation) {
                if let Some(p) = r.opt("snapshot-config") {
                    let saved = f.replay(r)?;
                    c.atomic(Path::new(p), |w| {
                        Ok(serde_json::to_writer_pretty(w, &saved)?)
                    })?
                }
                return Ok(());
            }
        }
        let deadline = Instant::now() + mon.interval;
        while Instant::now() < deadline {
            c.check()?;
            std::thread::sleep(
                deadline
                    .saturating_duration_since(Instant::now())
                    .min(Duration::from_millis(25)),
            )
        }
    }
}
