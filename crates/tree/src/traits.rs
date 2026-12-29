//! Node and incoming edge attributes are kept in separate namespaces.
//! The typed accumulators contain only values observed on the target clade.
use crate::distribution::{Distribution, Grid};
use crate::options::{Heights, Settings};
use anyhow::{Context as _, Result, bail, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use sophy_io::newick::PackedTree;
use sophy_model::Compat;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Fields = BTreeMap<String, Value>;

#[derive(Default, Serialize, serde::Deserialize, Debug)]
#[serde(default)]
pub(crate) struct Summary {
    pub attributes: Fields,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub edge_attributes: Fields,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub observations: BTreeMap<String, usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}
#[derive(Default)]
pub(crate) struct Schema {
    node: BTreeSet<String>,
    edge: BTreeSet<String>,
}
impl Schema {
    pub fn first(t: &PackedTree<'_>) -> Result<Self> {
        let mut schema = Self::default();
        fn inspect<'a>(
            attrs: impl Iterator<Item = &'a str>,
            names: &mut BTreeSet<String>,
        ) -> Result<()> {
            for raw in attrs {
                fields(raw, |k, _| {
                    if !names.contains(k) {
                        names.insert(k.to_owned());
                    }
                    Ok(())
                })?;
            }
            Ok(())
        }
        for i in 0..t.nodes.len() {
            inspect(t.node_attrs(i), &mut schema.node)?;
            inspect(t.edge_attrs(i), &mut schema.edge)?;
        }
        Ok(schema)
    }
}

/// Split only at top-level commas. The Newick lexer has already validated
/// the surrounding square brackets; arrays and quoted categories have
/// their own nesting and escaping conventions.
fn split<'a>(s: &'a str, mut f: impl FnMut(&'a str) -> Result<()>) -> Result<()> {
    let mut depth = 0i32;
    let mut quote = 0;
    let mut start = 0;
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if quote != 0 {
            if b == b'\\' && i + 1 < bytes.len() {
                i += 1;
            } else if b == quote {
                if bytes.get(i + 1) == Some(&quote) {
                    i += 1;
                } else {
                    quote = 0;
                }
            }
        } else {
            match b {
                b'"' | b'\'' => quote = b,
                b'{' | b'[' | b'(' => depth += 1,
                b'}' | b']' | b')' => {
                    depth -= 1;
                    ensure!(depth >= 0, "unexpected closing delimiter in trait");
                }
                b',' if depth == 0 => {
                    f(s[start..i].trim())?;
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    ensure!(
        quote == 0 && depth == 0,
        "unterminated trait array or string"
    );
    f(s[start..].trim())
}
fn fields<'a>(raw: &'a str, mut f: impl FnMut(&'a str, &'a str) -> Result<()>) -> Result<()> {
    let Some(s) = raw.strip_prefix("[&").and_then(|s| s.strip_suffix(']')) else {
        return Ok(());
    };
    let mut one = |field: &'a str| {
        if let Some((name, value)) = field.split_once('=') {
            let key = name.trim();
            ensure!(
                !key.is_empty() && !key.contains(['\t', '\n', '\r', '[', ']', '"', '{', '}']),
                "invalid trait name"
            );
            if !matches!(key, "posterior" | "height" | "length") {
                f(key, value.trim())?;
            }
        }
        Ok(())
    };
    if s.contains(',') {
        split(s, one)
    } else {
        one(s)
    }
}

enum Series {
    Numbers {
        data: Vec<f64>,
        observed: usize,
        min: f64,
        max: f64,
    },
    Bool {
        positive: usize,
        n: usize,
    },
    Discrete(BTreeMap<String, usize>),
    Vector(Vec<Vec<f64>>),
    Skip,
}

fn unquote(x: &str) -> String {
    if x.len() >= 2 && x.starts_with('"') && x.ends_with('"') {
        x[1..x.len() - 1]
            .replace("\"\"", "\"")
            .replace("\\\"", "\"")
    } else if x.len() >= 2 && x.starts_with('\'') && x.ends_with('\'') {
        x[1..x.len() - 1].replace("''", "'")
    } else {
        x.to_string()
    }
}
fn vector(x: &str) -> Option<Vec<f64>> {
    let body = x.strip_prefix('{')?.strip_suffix('}')?;
    body.split(',')
        .map(|s| s.trim().parse::<f64>().ok().filter(|v| v.is_finite()))
        .collect()
}
impl Series {
    fn start(x: &str, cap: usize, opts: &Settings) -> Self {
        if x.eq_ignore_ascii_case("true") || x.eq_ignore_ascii_case("false") {
            return if opts.compat == Compat::Beast2 {
                Self::Discrete(BTreeMap::new())
            } else {
                Self::Bool { positive: 0, n: 0 }
            };
        }
        if x.starts_with('{')
            && let Some(v) = vector(x)
        {
            return Self::Vector(
                (0..v.len())
                    .map(|_| Vec::with_capacity(cap.min(64)))
                    .collect(),
            );
        }
        // The X importer uses Integer for integral lexemes. The bundled
        // FX Newick parser reads numeric metadata as Double, even with
        // -forceDiscrete. The option still affects Integer root length.
        let categorical =
            opts.compat == Compat::Beastx || (opts.discrete && opts.compat == Compat::Sophy);
        if !(categorical && x.parse::<i32>().is_ok()) && x.parse::<f64>().is_ok() {
            return Self::Numbers {
                data: Vec::with_capacity(cap),
                observed: 0,
                min: f64::INFINITY,
                max: f64::NEG_INFINITY,
            };
        }
        Self::Discrete(BTreeMap::new())
    }
    fn push(&mut self, x: &str, seen: usize, compat: Compat) -> Result<()> {
        match self {
            Self::Skip => {}
            Self::Numbers {
                data,
                observed,
                min,
                max,
            } => {
                let value = x.parse::<f64>().context("numeric trait changed type")?;
                ensure!(value.is_finite(), "non-finite trait value");
                if compat != Compat::Sophy && data.len() + 1 < seen {
                    data.resize(seen - 1, 0.);
                }
                *min = min.min(value);
                *max = max.max(value);
                *observed += 1;
                data.push(value);
            }
            Self::Bool { positive, n } => {
                if x.eq_ignore_ascii_case("true") {
                    *positive += 1;
                } else {
                    ensure!(
                        x.eq_ignore_ascii_case("false"),
                        "boolean trait changed type"
                    );
                }
                *n += 1;
            }
            Self::Discrete(counts) => {
                *counts.entry(unquote(x)).or_default() += 1;
            }
            Self::Vector(series) => {
                let mut row = vector(x).context("numeric vector changed type")?;
                ensure!(row.len() == series.len(), "trait vector changed length");
                for (s, v) in series.iter_mut().zip(row.drain(..)) {
                    s.push(v);
                }
            }
        }
        Ok(())
    }
    fn len(&self) -> usize {
        match self {
            Self::Numbers { observed, .. } => *observed,
            Self::Bool { n, .. } => *n,
            Self::Discrete(counts) => counts.values().sum(),
            Self::Vector(v) => v.first().map_or(0, Vec::len),
            Self::Skip => 0,
        }
    }
    fn finish(self, key: &str, out: &mut Fields, opt: &Settings, n: usize) -> Result<()> {
        match self {
            Self::Skip => {}
            Self::Numbers {
                mut data, min, max, ..
            } => {
                if opt.compat != Compat::Sophy {
                    data.resize(n, 0.);
                }
                // Both releases decide whether a continuous trait varies
                // on observed values only. Missing draws still occupy zero
                // slots when the conditional mean and intervals are formed.
                if min < max {
                    numerical(&mut data, key, out, opt, false, true)?;
                } else {
                    let d = Distribution::sort(&mut data)?;
                    out.insert(key.into(), json!(d.mean));
                }
            }
            Self::Bool { positive, n } => {
                out.insert(key.into(), json!(positive as f64 / n as f64));
            }
            Self::Discrete(counts) => discrete(key, &counts, out),
            Self::Vector(mut v) => {
                let pair = v.len() == 2
                    && key != "dmv"
                    && (!opt.bivariate.is_empty() || opt.x_default_2d_omitted)
                    && v.iter().all(|s| s.iter().any(|&x| x != s[0]));
                if pair && !opt.bivariate.is_empty() {
                    let grid = Grid::new(&v[0], &v[1])?;
                    for &level in &opt.bivariate {
                        let suffix = format!("_{}%HPD", (100. * level) as u32);
                        let paths = grid.paths(level, opt.compat != Compat::Sophy)?;
                        out.insert(format!("{key}{suffix}_modality"), json!(paths.len()));
                        for (i, mut path) in paths.into_iter().enumerate() {
                            if !path.is_empty()
                                && (opt.compat != Compat::Sophy || path.first() != path.last())
                            {
                                path.push(path[0]);
                            }
                            for axis in 0..2 {
                                out.insert(
                                    format!("{key}{}{suffix}_{}", axis + 1, i + 1),
                                    json!(path.iter().map(|p| p[axis]).collect::<Vec<_>>()),
                                );
                            }
                        }
                    }
                }
                if opt.compat == Compat::Beast2 {
                    out.insert(
                        key.into(),
                        json!(v.iter().map(|s| s[0]).collect::<Vec<_>>()),
                    );
                }
                for (i, s) in v.iter_mut().enumerate() {
                    numerical(s, &format!("{key}{}", i + 1), out, opt, true, !pair)?;
                }
            }
        }
        Ok(())
    }
}

fn discrete(name: &str, counts: &BTreeMap<String, usize>, out: &mut Fields) {
    let total = counts.values().sum::<usize>() as f64;
    let max = *counts.values().max().unwrap();
    let modes = counts
        .iter()
        .filter(|(_, n)| **n == max)
        .map(|(s, _)| s.as_str())
        .collect::<Vec<_>>();
    let freq = counts
        .values()
        .map(|&k| k as f64 / total)
        .collect::<Vec<_>>();
    out.insert(name.into(), json!(modes.join("+")));
    out.insert(
        format!("{name}.prob"),
        json!(max as f64 / total * modes.len() as f64),
    );
    out.insert(
        format!("{name}.set"),
        json!(counts.keys().collect::<Vec<_>>()),
    );
    out.insert(format!("{name}.set.prob"), json!(freq));
}
fn numerical(
    x: &mut [f64],
    key: &str,
    out: &mut Fields,
    opt: &Settings,
    vector: bool,
    hpd: bool,
) -> Result<()> {
    // X DiscreteStatistics.negativeProbability starts at sample index one.
    let negative = if opt.compat == Compat::Beastx {
        x[1..].iter().filter(|&&y| y < 0.).count() as f64 / x.len() as f64
    } else {
        0.
    };
    let d = Distribution::sort(x)?;
    out.insert(key.into(), json!(d.mean));
    if d.max > d.min {
        out.insert(format!("{key}_median"), json!(d.median));
        out.insert(format!("{key}_range"), json!([d.min, d.max]));
        if hpd {
            out.insert(format!("{key}_95%_HPD"), json!(d.hpd(0.95)));
        }
        if opt.compat == Compat::Beastx {
            if vector {
                out.insert(format!("{key}_positiveProb"), json!(1. - negative));
            } else {
                out.insert(format!("{key}_sign"), json!([negative, 1. - negative]));
            }
        }
    }
    Ok(())
}
#[derive(Default)]
struct Traits(BTreeMap<String, Series>);
impl Traits {
    fn add<'a>(
        &mut self,
        attrs: impl Iterator<Item = &'a str>,
        known: &BTreeSet<String>,
        opts: &Settings,
        cap: usize,
        seen: usize,
    ) -> Result<()> {
        for raw in attrs {
            // The common case is a single numeric attribute with the same
            // key across draws. An exact prefix match lets us reuse that
            // series without re-tokenizing the key and searching two maps.
            if self.0.len() == 1
                && let Some(mut entry) = self.0.first_entry()
                && matches!(entry.get(), Series::Numbers { .. })
                && let Some(text) = raw
                    .strip_prefix("[&")
                    .and_then(|s| s.strip_prefix(entry.key().as_str()))
                    .and_then(|s| s.strip_prefix('='))
                    .and_then(|s| s.strip_suffix(']'))
                && !text.as_bytes().contains(&b',')
            {
                let value = text.trim();
                if !matches!(value, "" | "?" | "NA" | "NaN" | "null") {
                    entry.get_mut().push(value, seen, opts.compat)?;
                }
                continue;
            }
            fields(raw, |k, x| {
                if matches!(x, "" | "?" | "NA" | "NaN" | "null") {
                    return Ok(());
                }
                if opts.compat != Compat::Sophy && !known.contains(k) {
                    return Ok(());
                }
                if let Some(existing) = self.0.get_mut(k) {
                    existing.push(x, seen, opts.compat)
                } else {
                    let mut series = if seen > 1 && opts.compat == Compat::Beast2 {
                        Series::Skip
                    } else {
                        Series::start(x, cap, opts)
                    };
                    series.push(x, seen, opts.compat)?;
                    self.0.insert(k.to_string(), series);
                    Ok(())
                }
            })?;
        }
        Ok(())
    }
    fn finish(
        self,
        known: &BTreeSet<String>,
        edge: bool,
        summary: &mut Summary,
        opt: &Settings,
        n: usize,
    ) -> Result<()> {
        let out = if edge {
            &mut summary.edge_attributes
        } else {
            &mut summary.attributes
        };
        if opt.compat == Compat::Beastx && n > 0 {
            for key in known {
                if !self.0.contains_key(key) {
                    out.insert(key.clone(), json!(0.));
                    summary.observations.insert(
                        if edge {
                            format!("edge.{key}")
                        } else {
                            key.clone()
                        },
                        0,
                    );
                }
            }
        }
        for (key, s) in self.0 {
            let k = s.len();
            ensure!(k <= n, "duplicate metadata key on same node");
            if k != n {
                summary
                    .warnings
                    .push(format!("trait {key} observed {k}/{n} times"));
            }
            summary.observations.insert(
                if edge {
                    format!("edge.{key}")
                } else {
                    key.clone()
                },
                k,
            );
            s.finish(&key, out, opt, n)?;
        }
        Ok(())
    }
}

#[derive(Default)]
pub(crate) struct Observations {
    heights: Vec<f64>,
    lengths: Vec<f64>,
    ca: Vec<f64>,
    node: Traits,
    edge: Traits,
    total: usize,
    keep_traits: bool,
    cap: usize,
}
impl Observations {
    pub fn new(count: usize, n: usize, leaf: bool, opt: &Settings) -> Self {
        let keep = leaf || count >= opt.min_count && count as f64 / n as f64 >= opt.min_frequency;
        Self {
            heights: Vec::with_capacity(count),
            lengths: Vec::with_capacity(if keep && opt.compat != Compat::Beastx {
                count
            } else {
                0
            }),
            ca: Vec::with_capacity(if opt.heights == Heights::Ca && !opt.fixed {
                n
            } else {
                0
            }),
            keep_traits: keep,
            total: n,
            cap: count,
            ..Default::default()
        }
    }
    pub fn observe<'a>(
        &mut self,
        node_attrs: impl Iterator<Item = &'a str>,
        edge_attrs: impl Iterator<Item = &'a str>,
        h: f64,
        length: f64,
        schema: &Schema,
        opt: &Settings,
    ) -> Result<()> {
        self.heights.push(h);
        if self.keep_traits {
            let seen = self.heights.len();
            if opt.compat != Compat::Beastx {
                self.lengths.push(length);
            }
            self.node
                .add(node_attrs, &schema.node, opt, self.cap, seen)?;
            self.edge
                .add(edge_attrs, &schema.edge, opt, self.cap, seen)?;
        }
        Ok(())
    }
    pub fn verify_count(&mut self, expected: usize, leaf: bool, opt: &Settings) -> Result<()> {
        ensure!(
            self.heights.len() == expected,
            "conditional height count mismatch ({} vs {expected})",
            self.heights.len()
        );
        // External selection discovers the target supports on the annotation
        // pass. Do not emit traits below the requested support thresholds.
        self.keep_traits = leaf
            || expected >= opt.min_count
                && expected as f64 / self.total as f64 >= opt.min_frequency;
        Ok(())
    }
    pub fn observe_ca(&mut self, h: f64) {
        self.ca.push(h);
    }
    pub fn finish(
        mut self,
        initial: f64,
        leaf: bool,
        root: bool,
        schema: &Schema,
        opt: &Settings,
    ) -> Result<(f64, Summary)> {
        let mut result = Summary::default();
        let n = self.heights.len();
        let fields = &mut result.attributes;
        if !leaf {
            fields.insert("posterior".into(), json!(n as f64 / self.total as f64));
        }
        let mut height = initial;
        if n > 0 {
            let d = Distribution::sort(&mut self.heights)?;
            match opt.heights {
                Heights::Mean => height = d.mean,
                Heights::Median => height = d.median,
                _ => {}
            }
            if opt.fixed && opt.heights == Heights::Ca {
                // Every MRCA is that same matched node. Sort its heights only once.
                height = d.mean;
                if opt.compat == Compat::Beastx {
                    heights(&d, "height", fields, opt, 3e-8, true)?;
                } else {
                    heights(&d, "CAheight", fields, opt, 1e-10, true)?;
                }
            }
            if opt.compat == Compat::Beastx {
                if opt.heights != Heights::Ca {
                    heights(&d, "height", fields, opt, 3e-8, true)?;
                }
            } else if self.keep_traits {
                fields.insert("height".into(), json!(d.mean));
                heights(&d, "height", fields, opt, 0., false)?;
                if root && opt.discrete && opt.compat == Compat::Beast2 {
                    discrete("length", &BTreeMap::from([("0".into(), n)]), fields);
                } else {
                    numerical(&mut self.lengths, "length", fields, opt, false, true)?;
                }
            }
        } else if opt.heights != Heights::Ca {
            result
                .warnings
                .push("not observed in posterior, retaining target height".into());
        }
        if opt.heights == Heights::Ca && !opt.fixed {
            ensure!(self.ca.len() == self.total, "MRCA sample count mismatch");
            let d = Distribution::sort(&mut self.ca)?;
            height = d.mean;
            if opt.compat == Compat::Beastx {
                heights(&d, "height", fields, opt, 3e-8, true)?;
            } else {
                heights(&d, "CAheight", fields, opt, 1e-10, true)?;
            }
        }
        if self.keep_traits {
            self.node.finish(&schema.node, false, &mut result, opt, n)?;
            self.edge.finish(&schema.edge, true, &mut result, opt, n)?;
        }
        if !height.is_finite() {
            bail!("non-finite node height");
        }
        Ok((height, result))
    }
}

fn heights(
    d: &Distribution<'_>,
    prefix: &str,
    out: &mut Fields,
    opt: &Settings,
    eps: f64,
    mean: bool,
) -> Result<()> {
    if d.max - d.min <= eps {
        return Ok(());
    }
    if mean {
        out.insert(format!("{prefix}_mean"), json!(d.mean));
    }
    out.insert(format!("{prefix}_median"), json!(d.median));
    out.insert(format!("{prefix}_range"), json!([d.min, d.max]));
    if d.sorted.len() >= opt.min_hpd {
        for &p in &opt.hpd {
            let percent = p * 100.;
            let level = if opt.compat == Compat::Beastx && percent.fract() == 0. {
                format!("{percent:.1}")
            } else {
                percent.to_string()
            };
            out.insert(format!("{prefix}_{level}%_HPD"), json!(d.hpd(p)));
        }
    }
    if opt.kde && d.sorted.len() >= opt.min_kde {
        out.insert(format!("{prefix}_KDE"), json!(d.height_kde(opt.kde_steps)?));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoted_strings_nested_arrays() {
        let mut parsed = vec![];
        fields(r#"[&x="a,b",y={{1,2},{"q,;"}},z='a''b',k=1]"#, |k, v| {
            parsed.push((k, v));
            Ok(())
        })
        .unwrap();
        assert_eq!(parsed.len(), 4);
        assert_eq!(unquote(parsed[0].1), "a,b");
        assert_eq!(unquote(parsed[2].1), "a'b");
    }
    #[test]
    fn tied_modes_include_all_mass() {
        let mut x = Fields::new();
        discrete(
            "state",
            &BTreeMap::from([("b".into(), 2), ("z".into(), 1), ("a".into(), 2)]),
            &mut x,
        );
        assert_eq!(x["state"], "a+b");
        assert_eq!(x["state.prob"], 0.8);
        assert_eq!(x["state.set.prob"], json!([0.4, 0.4, 0.2]));
    }
}
