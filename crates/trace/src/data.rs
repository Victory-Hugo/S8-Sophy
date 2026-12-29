//! Column-major storage. The input visitor lends cells only until the next row.
//! The ordinary numeric path stores a single f64 per draw and parameter.
use anyhow::{Context as _, Result, bail, ensure};
use serde::Serialize;
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum Kind {
    #[default]
    Auto,
    Real,
    Integer,
    Categorical,
    Time,
    Boolean,
}

#[derive(Debug, Default)]
pub(crate) struct Column {
    pub name: String,
    pub kind: Kind,
    pub codes: Vec<String>,
    pub data: Vec<f64>,
    pub index: usize,
    pub(crate) code_by_name: HashMap<String, u32>,
    pub(crate) reread: bool,
    pub(crate) lexical_real: bool,
}

// Keep absent cells distinct from IEEE NaN during selection, without a second
// bitmap. Only unmodified cell values are inspected for this payload.
pub(crate) const ABSENT_BITS: u64 = 0x7ff8_0000_0000_0001;
impl Column {
    fn new(name: &str, index: usize, kind: Kind) -> Self {
        Self {
            name: name.into(),
            kind,
            index,
            ..Self::default()
        }
    }
    /// A requested parameter absent from this particular workspace input.
    pub fn absent(&self) -> bool {
        self.index == usize::MAX
    }
    pub fn categorical(&self) -> bool {
        matches!(self.kind, Kind::Categorical | Kind::Boolean)
    }
    pub(crate) fn code(&mut self, s: &str) -> f64 {
        if let Some(&n) = self.code_by_name.get(s) {
            return n.into();
        }
        let n = self.codes.len() as u32;
        self.codes.push(s.to_owned());
        self.code_by_name.insert(s.to_owned(), n);
        n.into()
    }
    pub fn label(&self, x: f64) -> String {
        if !x.is_finite() {
            return "NA".into();
        }
        if self.categorical() {
            self.codes[x as usize].clone()
        } else {
            x.to_string()
        }
    }
    fn append(&mut self, s: &str, line: usize) -> Result<()> {
        let x = if missing(s) {
            s.trim()
                .parse::<f64>()
                .unwrap_or_else(|_| f64::from_bits(ABSENT_BITS))
        } else {
            match self.kind {
                Kind::Real | Kind::Integer => {
                    let x = s.trim().parse::<f64>().with_context(|| {
                        format!("expected number in {} at line {line}", self.name)
                    })?;
                    ensure!(
                        !x.is_finite()
                            || self.kind != Kind::Integer
                            || (x.fract() == 0. && x.abs() <= 9_007_199_254_740_991.),
                        "expected exactly representable integer in {} at line {line} (use categorical for large IDs)",
                        self.name
                    );
                    x
                }
                Kind::Time => calendar(s)
                    .with_context(|| format!("invalid date in {} at line {line}", self.name))?,
                Kind::Categorical => self.code(s),
                Kind::Boolean => {
                    ensure!(
                        matches!(s, "true" | "false"),
                        "expected true or false in {} at line {line}",
                        self.name
                    );
                    self.code(s)
                }
                Kind::Auto => match s.trim().parse::<f64>() {
                    Ok(x) => {
                        if !self.lexical_real {
                            self.lexical_real = s.contains(['.', 'e', 'E']);
                        }
                        x
                    }
                    Err(_) => {
                        self.kind = Kind::Categorical;
                        // Numeric-looking levels before the first textual level must
                        // preserve spellings, for example "001" and "1".
                        self.reread = self.data.iter().any(|v| v.is_finite());
                        self.code(s)
                    }
                },
            }
        };
        ensure!(
            x.is_finite() || missing(s),
            "number outside f64 range in {} at line {line}",
            self.name
        );
        self.data.push(x);
        Ok(())
    }
    pub fn clean(&self, start: usize) -> std::borrow::Cow<'_, [f64]> {
        let data = &self.data[start..];
        if data.iter().all(|v| v.is_finite()) {
            std::borrow::Cow::Borrowed(data)
        } else {
            std::borrow::Cow::Owned(data.iter().filter(|v| v.is_finite()).copied().collect())
        }
    }
}

pub(crate) fn missing(s: &str) -> bool {
    let t = s.trim();
    if matches!(t, "" | "?" | "NA" | "N/A" | "null" | ".") {
        return true;
    }
    let t = t.strip_prefix(['+', '-']).unwrap_or(t);
    t.eq_ignore_ascii_case("nan")
        || t.eq_ignore_ascii_case("inf")
        || t.eq_ignore_ascii_case("infinity")
}

/// Gregorian year with an exact leap-year denominator. A decimal year is
/// already a time value; do not infer a date origin from a column name.
pub(crate) fn calendar(s: &str) -> Result<f64> {
    if let Ok(year) = s.parse::<f64>() {
        ensure!(year.is_finite(), "non-finite date");
        return Ok(year);
    }
    let mut parts = s.split('-');
    let year = parts.next().context("missing year")?.parse::<i32>()?;
    let month = parts.next().context("missing month")?.parse::<usize>()?;
    let day = parts.next().context("missing day")?.parse::<usize>()?;
    let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
    let days = [
        31,
        if leap { 29 } else { 28 },
        31,
        30,
        31,
        30,
        31,
        31,
        30,
        31,
        30,
        31,
    ];
    ensure!(
        parts.next().is_none() && (1..=12).contains(&month) && (1..=days[month - 1]).contains(&day),
        "expected ISO date YYYY-MM-DD"
    );
    let ordinal = days[..month - 1].iter().sum::<usize>() + day - 1;
    Ok(year as f64 + ordinal as f64 / if leap { 366. } else { 365. })
}

pub(crate) fn types(r: &Request) -> Result<BTreeMap<&str, Kind>> {
    let mut result = BTreeMap::new();
    if let Some(spec) = r.opt("types") {
        for pair in spec.split(',') {
            let (name, k) = pair.split_once('=').context("types require name=type")?;
            let kind = match k {
                "real" => Kind::Real,
                "integer" => Kind::Integer,
                "categorical" => Kind::Categorical,
                "time" => Kind::Time,
                "boolean" => Kind::Boolean,
                "auto" => Kind::Auto,
                _ => bail!(
                    "unknown column type {k}: use real, integer, categorical, boolean, time or auto"
                ),
            };
            ensure!(
                result.insert(name, kind).is_none(),
                "duplicate type override for {name}"
            );
        }
    }
    Ok(result)
}

enum Filter<'a> {
    Range(usize, f64, f64),
    Set(usize, Vec<&'a str>),
}
impl<'a> Filter<'a> {
    fn parse(spec: &'a str, names: &[String]) -> Result<Self> {
        let (name, value) = spec
            .split_once('=')
            .context("filter requires name=lo..hi or name=category|category")?;
        let index = names
            .iter()
            .position(|s| s == name)
            .with_context(|| format!("missing filter column {name}"))?;
        if let Some((lo, hi)) = value.split_once("..") {
            let low = if lo.is_empty() {
                f64::NEG_INFINITY
            } else {
                calendar(lo)?
            };
            let high = if hi.is_empty() {
                f64::INFINITY
            } else {
                calendar(hi)?
            };
            ensure!(low <= high, "reversed filter bounds for {name}");
            ensure!(
                index > 0,
                "for exact state filtering use burnin-states or until-state"
            );
            Ok(Self::Range(index, low, high))
        } else {
            Ok(Self::Set(index, value.split('|').collect()))
        }
    }
    fn test(&self, fields: &[&str]) -> Result<bool> {
        Ok(match self {
            Self::Range(index, low, high) => {
                let s = fields[*index];
                if missing(s) {
                    false
                } else {
                    let x = calendar(s)?;
                    (*low..=*high).contains(&x)
                }
            }
            Self::Set(index, values) => values.contains(&fields[*index]),
        })
    }
}

#[derive(Debug)]
pub(crate) struct Frame {
    pub chain: usize,
    pub path: PathBuf,
    pub columns: Vec<Column>,
    pub states: Vec<i128>,
    pub indices: Vec<usize>,
    /// First retained sample. Earlier rows are included solely for visualisation.
    pub start: usize,
    pub raw_count: usize,
    pub burn_count: usize,
    pub burn: Burnin,
    pub step: i128,
    pub sample_step: i128,
    pub irregular: bool,
    pub delphy: bool,
    /// Original state sequence for identity-based log/tree pairing before selection.
    pub original_states: Vec<i128>,
    /// Workspace boundaries before displayed rows, including hidden restarts under thinning.
    pub breaks: Vec<bool>,
    pub first_values: Vec<f64>,
    pub raw_first: i128,
    pub raw_last: i128,
}

impl Frame {
    pub fn rows(&self) -> usize {
        self.states.len() - self.start
    }
    pub fn column(&self, name: &str) -> Result<&Column> {
        self.columns
            .iter()
            .find(|x| x.name == name)
            .with_context(|| format!("chain {} has no selected column {name}", self.chain))
    }
    pub fn memory(&self) -> u64 {
        let data: usize = self
            .columns
            .iter()
            .map(|c| {
                c.data.capacity() * 8 + c.codes.iter().map(|s| s.capacity() + 24).sum::<usize>()
            })
            .sum();
        (data
            + self.original_states.capacity() * 16
            + self.breaks.capacity()
            + self.first_values.capacity() * 8
            + self.states.capacity() * 16
            + self.indices.capacity() * size_of::<usize>()) as u64
    }
    pub fn selected(&self) -> &[i128] {
        &self.states[self.start..]
    }
}

// Walk without collecting or sorting a potentially enormous directory before
// the first cancellation check. Path ordering compares lexical components, so
// sorting each input's matches yields the same depth-first filename order.
fn walk_logs(
    dir: &Path,
    compat: Compat,
    check: &mut impl FnMut() -> Result<()>,
    mut accept: impl FnMut(PathBuf),
) -> Result<()> {
    let suffixes = if compat == Compat::Beastx {
        &[".log", ".p"][..]
    } else {
        &[".log", ".txt", ".p", ".log.gz", ".txt.gz"][..]
    };
    let mut stack = vec![std::fs::read_dir(dir)?];
    while let Some(entries) = stack.last_mut() {
        check()?;
        let Some(entry) = entries.next() else {
            stack.pop();
            continue;
        };
        let entry = entry?;
        let t = entry.file_type()?;
        if t.is_dir() {
            stack.push(std::fs::read_dir(entry.path())?);
        } else if t.is_file() {
            let name = entry.file_name();
            if suffixes
                .iter()
                .any(|suffix| name.to_string_lossy().ends_with(suffix))
            {
                accept(entry.path());
            }
        }
    }
    Ok(())
}

fn expand_root(
    r: &Request,
    p: &Path,
    check: &mut impl FnMut() -> Result<()>,
    mut accept: impl FnMut(PathBuf),
) -> Result<()> {
    check()?;
    if p.is_dir() {
        ensure!(
            r.flag("recursive") || r.compat == Compat::Beastx,
            "directory input requires --recursive"
        );
        walk_logs(p, r.compat, check, accept)
    } else {
        accept(p.to_owned());
        Ok(())
    }
}

fn check_count(r: &Request, count: usize) -> Result<()> {
    ensure!(count > 0, "no log files found");
    ensure!(
        r.chain_burnin.keys().all(|&k| (1..=count).contains(&k)),
        "chain burn-in must refer to an available input after directory expansion"
    );
    Ok(())
}

pub fn paths(r: &Request) -> Result<Vec<PathBuf>> {
    let mut paths = vec![];
    for p in &r.inputs {
        let start = paths.len();
        expand_root(r, p, &mut || Ok(()), |path| paths.push(path))?;
        paths[start..].sort_unstable();
    }
    check_count(r, paths.len())?;
    Ok(paths)
}

/// Select the first analysis input, with identical expansion and chain checks.
/// A metadata query needs just the minimum of the first nonempty input root.
pub fn first_input_path(r: &Request, mut check: impl FnMut() -> Result<()>) -> Result<PathBuf> {
    let mut first = None;
    let mut count = 0;
    for p in &r.inputs {
        let selecting = first.is_none();
        expand_root(r, p, &mut check, |path| {
            count += 1;
            if selecting && first.as_ref().is_none_or(|old| &path < old) {
                first = Some(path);
            }
        })?;
    }
    check_count(r, count)?;
    first.context("no log files found")
}

fn selection(
    r: &Request,
    chain: usize,
    states: &[i128],
    step: i128,
    irregular: bool,
    restarted: bool,
) -> Result<(Burnin, usize)> {
    let burn = r
        .chain_burnin
        .get(&chain)
        .copied()
        .or(r.burnin)
        .unwrap_or_else(|| match r.compat {
            _ if restarted => Burnin::Percent(10),
            Compat::Beastx if r.flag("short") => Burnin::States(0),
            Compat::Beastx | Compat::Tracer if states.len() > 1 => {
                Burnin::States((states[states.len() - 1] / 10).max(0))
            }
            _ => Burnin::Percent(10),
        });
    let count = match burn {
        Burnin::States(k) if matches!(r.compat, Compat::Beastx | Compat::Tracer) => {
            ensure!(k >= 0, "state burn-in must be nonnegative for X and Tracer");
            if irregular {
                states.partition_point(|s| *s < k)
            } else {
                usize::try_from(k / step).unwrap_or(usize::MAX)
            }
        }
        Burnin::States(k) => states.partition_point(|s| *s < k),
        _ => burn.removed(states.len(), false),
    };
    ensure!(
        count < states.len() || crate::workspace::enabled(r),
        "chain {chain}: burn-in removes all {} records",
        states.len()
    );
    Ok((burn, count.min(states.len())))
}

/// Enforce the caller's limit while accumulating partial lines as well as
/// when growing numeric buffers. This includes decompressed gzip records.
pub(crate) fn visit(
    path: &Path,
    ctx: &Context,
    limit: u64,
    mut f: impl FnMut(&[String], sophy_io::LogRecord<'_>) -> Result<()>,
) -> Result<()> {
    ensure!(
        limit >= 4096,
        "memory budget is too small to read trace headers"
    );
    let mut input = sophy_model::reader(path)?;
    let mut decoder = sophy_io::LogDecoder::with_limit(limit);
    loop {
        ctx.check()?;
        let bytes = input.fill_buf()?;
        if bytes.is_empty() {
            break;
        }
        decoder.push(bytes, &mut f)?;
        let len = bytes.len();
        input.consume(len);
    }
    decoder.finish_static(f)
}

fn load_one(
    r: &Request,
    ctx: &Context,
    chain: usize,
    path: &Path,
    requested: &[String],
    limit: u64,
) -> Result<Frame> {
    let overrides = types(r)?;
    let until = r.opt("until-state").map(str::parse::<i128>).transpose()?;
    let mut filters = vec![];
    let mut states: Vec<i128> = vec![];
    let show = !r.flag("quiet");
    let mut accepted = vec![];
    let mut columns: Vec<Column> = vec![];
    let mut auto = vec![];
    let mut column_count = 0;
    let mut delphy = false;
    let mut irregular = false;
    let paired = r.action == Action::Demography && r.opt("trees").is_some();
    let workspace = crate::workspace::enabled(r);
    let overhead = if paired || workspace { 41 } else { 25 };
    let mut restarted = false;
    let mut past_cutoff = false;
    let mut code_bytes = 0usize;
    if let Some(table) = crate::numeric::read(r, ctx, path, requested, limit)? {
        columns = table.columns;
        states = table.states;
        auto.extend(0..columns.len());
        column_count = table.width;
        delphy = table.delphy;
        irregular = table.irregular;
    } else {
        visit(path, ctx, limit, |names, row| {
            if until.is_some_and(|k| row.state > k) {
                past_cutoff = true;
                return Ok(());
            }
            ensure!(
                !past_cutoff,
                "chain {chain}: state cutoff is ambiguous on restarted logs (record {})",
                row.index + 1
            );
            if row.index == 0 {
                delphy = sophy_io::delphy::is_header(names);
            }
            if let Some(prev) = states.last() {
                ensure!(
                    workspace || row.state > *prev || (paired && row.state < *prev),
                    "chain {chain}: duplicate or decreasing state at record {}",
                    row.index + 1
                );
                restarted |= row.state <= *prev;
                irregular |= workspace && restarted;
                if states.len() >= 2
                    && row.state.checked_sub(*prev) != states[1].checked_sub(states[0])
                {
                    irregular = true;
                }
            }
            ensure!(
                row.segment == 1 || delphy || paired || workspace,
                "chain {chain}: state rollback, duplicate or step change at record {} (segment {})",
                row.index + 1,
                row.segment
            );
            if row.index == 0 {
                column_count = names.len() - 1;
                for &name in overrides.keys() {
                    ensure!(
                        names.iter().skip(1).any(|s| s == name)
                            || (workspace && requested.iter().any(|n| n == name)),
                        "unknown column for --types: {name}"
                    )
                }
                let choose = if requested.is_empty() {
                    &names[1..]
                } else {
                    requested
                };
                for name in choose {
                    let index = names
                        .iter()
                        .position(|v| v == name)
                        .or_else(|| workspace.then_some(usize::MAX))
                        .with_context(|| format!("chain {chain}: missing parameter {name}"))?;
                    ensure!(index > 0, "state is the sample axis, not a parameter");
                    ensure!(
                        !columns
                            .iter()
                            .any(|c| c.index == index && (!c.absent() || c.name == *name)),
                        "duplicate parameter {name}"
                    );
                    let kind = overrides.get(name.as_str()).copied().unwrap_or_default();
                    if kind == Kind::Auto {
                        auto.push(columns.len())
                    }
                    columns.push(Column::new(name, index, kind));
                }
                ensure!(!columns.is_empty(), "no parameters");
                if let Some(spec) = r.opt("filter") {
                    for cond in spec.split(';') {
                        filters.push(Filter::parse(cond, names)?)
                    }
                }
            }
            if states.len() == states.capacity() {
                let next = (states.capacity() * 2).max(4);
                ensure!(
                    (next as u128) * (overhead + 8 * columns.len()) as u128 + code_bytes as u128
                        <= limit as u128,
                    "memory budget exceeded while reading chain {chain}; select fewer parameters or raise --memory-limit"
                );
            }
            states.push(row.state);
            let mut take = true;
            for condition in &filters {
                if !condition.test(row.values)? {
                    take = false;
                    break;
                }
            }
            accepted.push(take);
            let width = columns.len();
            for c in &mut columns {
                if c.absent() {
                    c.data.push(f64::from_bits(ABSENT_BITS));
                    continue;
                }
                let before = c.codes.len();
                c.append(row.values[c.index], row.line)?;
                if c.codes.len() != before {
                    code_bytes += 2 * row.values[c.index].len() + 128;
                    ensure!(
                        code_bytes as u64 + (states.capacity() * (overhead + 8 * width)) as u64
                            <= limit,
                        "category dictionary exceeds memory budget in chain {chain}"
                    );
                }
            }
            if show && states.len().is_multiple_of(8192) {
                ctx.update("read rows", states.len() as u64, None)?;
            }
            Ok(())
        })?;
    }
    if show {
        ctx.update("read rows", states.len() as u64, Some(states.len() as u64))?;
    }
    ensure!(
        !states.is_empty(),
        "chain {chain}: no records before cutoff"
    );
    if r.columns.is_empty() && r.opt("tag").is_none() && !workspace {
        ensure!(
            column_count == columns.len(),
            "chain {chain}: unexpected additional columns"
        )
    }
    let step = if states.len() == 1 || (restarted && (!workspace || states[1] <= states[0])) {
        1
    } else {
        states[1]
            .checked_sub(states[0])
            .context("state distance overflow")?
    };
    ensure!(step > 0, "non-positive state step");
    if restarted {
        let explicit = r.chain_burnin.get(&chain).copied().or(r.burnin);
        ensure!(
            matches!(explicit, Some(Burnin::Samples(_) | Burnin::Percent(_)))
                || (workspace
                    && (explicit.is_none()
                        || (explicit == Some(Burnin::States(0))
                            && states.iter().all(|s| *s >= 0)))),
            "chain {chain}: restarted states require explicit sample or percent burn-in"
        );
        ensure!(
            until.is_none(),
            "state cutoff is ambiguous on restarted logs"
        );
    }
    let (burn, burn_count) = selection(r, chain, &states, step, irregular, restarted)?;
    // Keep an unthinned axis only when a discontinuity could be hidden by selection.
    let original_states = if paired || (workspace && irregular) {
        states.clone()
    } else {
        vec![]
    };
    let first_values = if r.action == Action::Demography {
        columns.iter().map(|c| c.data[0]).collect()
    } else {
        vec![]
    };
    let raw_count = states.len();
    let raw_first = states[0];
    let raw_last = states[raw_count - 1];
    let mut indices = Vec::with_capacity(states.len());
    if r.flag("workspace")
        || r.flag("display-burnin")
        || (r.compat == Compat::Tracer && r.opt("panel") == Some("trace") && !r.flag("hide-burnin"))
    {
        indices.extend(0..burn_count)
    }
    let start = indices.len();
    indices.extend(
        (burn_count..states.len())
            .step_by(r.thin)
            .filter(|&i| accepted.is_empty() || accepted[i]),
    );
    ensure!(
        workspace || indices.len() > start,
        "chain {chain}: empty selection after conditions"
    );
    // Compact after the sample count is known. The input need not be seekable for
    // a numeric trace. This keeps the burn-in anchor independent of filtering.
    let compact = |v: &mut Vec<f64>| {
        if !indices.is_empty() && indices[0] + indices.len() == indices[indices.len() - 1] + 1 {
            v.copy_within(indices[0]..indices[0] + indices.len(), 0);
        } else {
            for (dst, &src) in indices.iter().enumerate() {
                v[dst] = v[src]
            }
        }
        v.truncate(indices.len());
    };
    for (dst, &src) in indices.iter().enumerate() {
        states[dst] = states[src]
    }
    states.truncate(indices.len());
    for c in &mut columns {
        if c.reread {
            code_bytes = code_bytes.saturating_sub(c.codes.iter().map(|s| s.len() * 2 + 128).sum());
            c.codes.clear();
            c.code_by_name.clear();
            c.data.clear();
            visit(path, ctx, limit, |_, row| {
                if row.index < raw_count {
                    let before = c.codes.len();
                    c.append(row.values[c.index], row.line)?;
                    if c.codes.len() != before {
                        code_bytes += row.values[c.index].len() * 2 + 128;
                        ensure!(
                            code_bytes as u64
                                + (states.capacity() * (overhead + 8 * column_count)) as u64
                                <= limit,
                            "reconstructed category dictionary exceeds memory budget"
                        );
                    }
                }
                Ok(())
            })?;
            ensure!(
                c.data.len() == raw_count,
                "log changed during category inference"
            );
        }
        compact(&mut c.data);
        c.code_by_name = HashMap::new();
    }
    for i in auto {
        let c = &mut columns[i];
        if c.kind == Kind::Auto {
            let integer = !c.lexical_real
                && c.data[start..].iter().all(|v| {
                    !v.is_finite() || (v.fract() == 0. && v.abs() <= 9_007_199_254_740_991.)
                });
            let discrete = integer
                && c.data[start..]
                    .iter()
                    .filter(|x| x.is_finite())
                    .map(|x| *x as i64)
                    .try_fold(std::collections::HashSet::new(), |mut seen, x| {
                        seen.insert(x);
                        (seen.len() <= 200).then_some(seen)
                    })
                    .is_some();
            c.kind = if discrete { Kind::Integer } else { Kind::Real };
        } else if c
            .codes
            .iter()
            .all(|s| matches!(s.as_str(), "true" | "false"))
        {
            c.kind = Kind::Boolean
        }
    }
    Ok(Frame {
        chain,
        path: path.to_owned(),
        columns,
        states,
        indices,
        start,
        raw_count,
        burn_count,
        burn,
        step,
        irregular,
        delphy,
        sample_step: if irregular {
            1
        } else {
            step.checked_mul(r.thin as i128)
                .context("step after thinning overflows")?
        },
        original_states,
        breaks: vec![],
        first_values,
        raw_first,
        raw_last,
    })
}

pub(crate) fn load(r: &Request, ctx: &Context) -> Result<Vec<Frame>> {
    let paths = paths(r)?;
    let mut requested = if let Some(tag) = r.opt("tag") {
        ensure!(r.columns.is_empty(), "choose --tag or --column");
        tag.split(',').map(str::to_owned).collect()
    } else {
        r.columns.clone()
    };
    let mut frames: Vec<Frame> = Vec::new();
    let mut remaining = r.memory_limit;
    let all = requested.is_empty();
    for (i, p) in paths.iter().enumerate() {
        if !r.flag("quiet") {
            ctx.update("read traces", i as u64, Some(paths.len() as u64))?;
        }
        let mut frame = load_one(r, ctx, i + 1, p, &requested, remaining)?;
        if i == 0 && r.compat == Compat::Beast2 && r.opt("tag").is_some() {
            frame.columns.sort_by_key(|c| c.index);
            requested = frame.columns.iter().map(|c| c.name.clone()).collect();
        }
        remaining = remaining
            .checked_sub(frame.memory())
            .context("memory budget exceeded by trace data")?;
        if i == 0 && all && !r.flag("independent") {
            requested = frame.columns.iter().map(|c| c.name.clone()).collect();
        } else if all && !r.flag("independent") {
            ensure!(
                frame.columns.len() == requested.len(),
                "inconsistent parameter set"
            );
        }
        if !r.flag("independent")
            && !crate::workspace::enabled(r)
            && let Some(first) = frames.first()
        {
            for (a, b) in first.columns.iter().zip(&frame.columns) {
                ensure!(
                    a.categorical() == b.categorical(),
                    "incompatible parameter types for {} in chain {}",
                    a.name,
                    i + 1
                );
            }
        }
        frames.push(frame);
        if !r.flag("quiet") {
            ctx.update("read traces", frames.len() as u64, Some(paths.len() as u64))?;
        }
    }
    if r.flag("combined") {
        ensure!(
            frames
                .iter()
                .all(|m| !m.irregular && m.sample_step == frames[0].sample_step),
            "combined traces require matching steps"
        );
    }
    Ok(frames)
}
