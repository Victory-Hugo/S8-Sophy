//! Posterior population trajectories. Group endpoints are coalescence times,
//! so transitions depend on the tree associated with the same state.
use super::{
    Frame, Input,
    grid::{Grid, Point},
    tree::Events,
};
use crate::{
    data::Column,
    stats::{hpd, quantile},
};
use anyhow::{Result, bail, ensure};
use sophy_model::{Compat, Request};
use std::collections::BTreeMap;

pub(super) type Mapping = BTreeMap<String, String>;
fn series_index(name: &str, prefix: &str) -> Option<usize> {
    name.strip_prefix(prefix)?
        .trim_start_matches(['.', '_', '['])
        .trim_end_matches(']')
        .parse()
        .ok()
}

fn indexed<'a>(f: &'a Frame, prefix: &str) -> Result<Vec<&'a Column>> {
    let mut found = vec![];
    for c in &f.columns {
        if let Some(i) = series_index(&c.name, prefix) {
            found.push((i, c));
        }
    }
    found.sort_unstable_by_key(|a| a.0);
    if !found.is_empty() {
        ensure!(
            found[0].0 <= 1 && found.windows(2).all(|w| w[0].0 + 1 == w[1].0),
            "non-consecutive or duplicate indices for {prefix}"
        );
    }
    Ok(found.into_iter().map(|(_, c)| c).collect())
}

pub(super) fn series<'a>(
    f: &'a Frame,
    spec: Option<&str>,
    defaults: &[&str],
    field: &str,
    meta: &mut Mapping,
) -> Result<Vec<&'a Column>> {
    let values = if let Some(s) = spec {
        if s.contains(',') || f.columns.iter().any(|c| c.name == s) {
            s.split(',')
                .map(|n| f.column(n))
                .collect::<Result<Vec<_>>>()?
        } else {
            indexed(f, s)?
        }
    } else {
        let mut cols = vec![];
        for &name in defaults {
            cols = indexed(f, name)?;
            if !cols.is_empty() {
                break;
            }
        }
        cols
    };
    ensure!(
        !values.is_empty(),
        "no {field} series found, specify a numbered prefix or comma-separated columns"
    );
    for (i, c) in values.iter().enumerate() {
        ensure!(
            !c.categorical() && values[..i].iter().all(|v| v.index != c.index),
            "invalid or repeated numeric series member {}",
            c.name
        );
    }
    meta.insert(
        field.to_owned(),
        values
            .iter()
            .map(|c| c.name.as_str())
            .collect::<Vec<_>>()
            .join(","),
    );
    Ok(values)
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    Step,
    Linear,
    Exponential,
    Skyride,
}
pub(super) struct Skyline<'a> {
    pops: Vec<&'a Column>,
    boundaries: Vec<Vec<f64>>,
    change: Change,
    growth: bool,
    tracer: bool,
}
impl<'a> Skyline<'a> {
    pub fn bind(
        r: &Request,
        f: &'a Frame,
        events: &[Events],
        skyride: bool,
        meta: &mut Mapping,
        budget: u64,
    ) -> Result<Self> {
        let (defaults, field): (&[&str], _) = if skyride {
            (
                &[
                    "skyride.logPopSize",
                    "skyride.logPopSizes",
                    "logPopSize",
                    "logPopSizes",
                    "logPop",
                    "skyride",
                ],
                "skyride-populations",
            )
        } else {
            (
                &[
                    "bPopSizes",
                    "popSize",
                    "popSizes",
                    "skyline.popSize",
                    "skyline.popSizes",
                    "populationSize",
                    "population",
                ],
                "skyline-populations",
            )
        };
        let pops = series(
            f,
            r.opt(field).or_else(|| r.opt("populations")),
            defaults,
            field,
            meta,
        )?;
        let change = if skyride {
            Change::Skyride
        } else {
            match r.opt("change").unwrap_or("stepwise") {
                "stepwise" => Change::Step,
                "linear" => Change::Linear,
                "exponential" => Change::Exponential,
                _ => bail!("Skyline change must be stepwise, linear or exponential"),
            }
        };
        let growth = r.flag("growth-rate") && !skyride;
        ensure!(
            !growth || change != Change::Step,
            "growth-rate requires a linear or exponential change"
        );
        let mut boundaries = Vec::new();
        let tracer = r.compat == Compat::Tracer;
        if skyride {
            ensure!(
                pops.len() >= 2,
                "Skyride needs at least two log populations"
            );
            for event in events {
                ensure!(
                    event.joins.len() == pops.len(),
                    "Skyride log population count does not match coalescences at state {}",
                    f.states[event.row]
                );
            }
        } else {
            let groups = series(
                f,
                r.opt("groups"),
                &[
                    "bGroupSizes",
                    "groupSize",
                    "groupSizes",
                    "skyline.groupSize",
                    "skyline.groupSizes",
                    "group",
                ],
                "groups",
                meta,
            )?;
            ensure!(
                pops.len() == groups.len() + usize::from(change != Change::Step),
                "{} populations and {} groups are incompatible with {} change",
                pops.len(),
                groups.len(),
                r.opt("change").unwrap_or("stepwise")
            );
            ensure!(
                (events.len() as u128) * (24 + 8 * groups.len()) as u128 <= budget as u128,
                "Skyline endpoints exceed memory limit"
            );
            for event in events {
                let state = f.states[event.row];
                let mut counts = Vec::with_capacity(groups.len());
                let mut n = 0usize;
                for &g in &groups {
                    let x = g.data[event.row];
                    ensure!(
                        x >= 1. && x.fract() == 0. && x <= event.joins.len() as f64,
                        "invalid group size in {} at state {state}",
                        g.name
                    );
                    n += x as usize;
                    ensure!(
                        n <= event.joins.len(),
                        "group sizes exceed coalescences at state {state}"
                    );
                    counts.push(event.joins[n - 1]);
                }
                ensure!(
                    n == event.joins.len(),
                    "group sizes do not cover {} coalescences at state {state}",
                    event.joins.len()
                );
                boundaries.push(counts);
            }
        }
        for event in events {
            for c in &pops {
                let x = c.data[event.row];
                let pop = if skyride { x.exp() } else { x };
                ensure!(
                    pop.is_finite() && pop > 0.,
                    "invalid population in {} at state {}",
                    c.name,
                    f.states[event.row]
                );
            }
        }
        Ok(Self {
            pops,
            boundaries,
            change,
            growth,
            tracer,
        })
    }
    pub fn at(&self, t: f64, j: usize, e: &Events) -> Option<f64> {
        let skyride = self.change == Change::Skyride;
        let times = if skyride {
            &e.joins
        } else {
            &self.boundaries[j]
        };
        let i = times.partition_point(|&end| end < t);
        if i >= times.len() {
            return None;
        }
        let population = |index: usize| {
            let p = self.pops[index].data[e.row];
            if skyride { p.exp() } else { p }
        };
        let p = population(i);
        if self.change == Change::Step {
            return Some(p);
        }
        // v1.7.2 has an empty exponential branch and excludes the final
        // linear group even when the last population is present.
        if self.tracer && (self.change == Change::Exponential || i + 1 == times.len()) {
            return None;
        }
        if i + 1 == self.pops.len() {
            return Some(p);
        }
        let q = population(i + 1);
        let last = if i == 0 { 0. } else { times[i - 1] };
        let span = times[i] - last;
        if span == 0. {
            return None;
        }
        let w = (t - last) / span;
        Some(if self.growth {
            (p.ln() - q.ln()) / span
        } else if self.change == Change::Exponential {
            (p.ln() + (q.ln() - p.ln()) * w).exp()
        } else {
            p + (q - p) * w
        })
    }
}

const GRID_SERIES: &[&str] = &[
    "skygrid.logPopSize",
    "skygrid.logPopSizes",
    "logPopSize",
    "logPopSizes",
    "logPop",
];
const GRID_CUTOFF: &str = "skygrid.cutOff";

/// Header-only hints for the first log. Never substitute them for per-chain
/// binding: numeric types, consecutive indices and transforms need real data.
pub fn skygrid_hints(names: &[String]) -> BTreeMap<&'static str, &str> {
    let mut hints = BTreeMap::new();
    for &prefix in GRID_SERIES {
        let mut indexes = names.iter().filter_map(|s| series_index(s, prefix));
        if indexes.next().is_some() {
            if indexes.next().is_some() && !names.iter().any(|s| s == prefix) {
                hints.insert("skygrid-populations", prefix);
            }
            break;
        }
    }
    if names.iter().any(|s| s == GRID_CUTOFF) {
        hints.insert("cutoff", GRID_CUTOFF);
    }
    if let Some(root) = super::model::resolve_name("root", names.iter().map(String::as_str)) {
        hints.insert("root-height", root);
    }
    hints
}

pub(super) struct Skygrid<'a> {
    logs: Vec<&'a Column>,
    cutoff: Input<'a>,
    first: f64,
}
impl<'a> Skygrid<'a> {
    pub fn bind(r: &Request, f: &'a Frame, meta: &mut Mapping) -> Result<Self> {
        let logs = series(
            f,
            r.opt("skygrid-populations")
                .or_else(|| r.opt("populations")),
            GRID_SERIES,
            "skygrid-populations",
            meta,
        )?;
        ensure!(
            logs.len() >= 2,
            "SkyGrid requires two or more log population columns"
        );
        let spec = r.opt("cutoff").unwrap_or(GRID_CUTOFF);
        let cutoff = if let Ok(n) = spec.parse::<f64>() {
            Input::Value(n)
        } else {
            Input::bind(spec, f)?
        };
        let first = match cutoff {
            Input::Value(n) => n,
            Input::Column(c, fun) => {
                fun(f.first_values[f.columns.iter().position(|x| x.index == c.index).unwrap()])
            }
        };
        meta.insert("cutoff".into(), spec.into());
        ensure!(
            r.compat != Compat::Tracer || (first.is_finite() && first > 0.),
            "invalid initial SkyGrid cutoff"
        );
        Ok(Self {
            logs,
            cutoff,
            first,
        })
    }
    pub fn varying_cutoff(&self, rows: &[usize]) -> bool {
        rows.iter().any(|&row| {
            self.cutoff
                .at(row)
                .map_or(true, |value| value != self.first)
        })
    }
    pub fn at(&self, height: f64, row: usize) -> Result<f64> {
        let cutoff = self.cutoff.at(row)?;
        ensure!(cutoff > 0., "nonpositive SkyGrid cutoff");
        let i = ((height / cutoff * (self.logs.len() - 1) as f64).floor() as usize)
            .min(self.logs.len() - 1);
        Ok(self.logs[i].data[row].exp())
    }
    pub fn tracer(&self, grid: Grid, rows: &[usize], budget: u64) -> Result<Vec<Point>> {
        let mut result = vec![];
        let mut values = Vec::with_capacity(rows.len());
        let spacing = self.first / (self.logs.len() - 1) as f64;
        let sign = if grid.calendar { -1. } else { 1. };
        let mut t = if grid.calendar { grid.youngest } else { 0. };
        let range = grid.min..=grid.max;
        ensure!(
            spacing > 0. && t + sign * spacing != t,
            "unrepresentable SkyGrid time step"
        );
        for (i, col) in self.logs.iter().enumerate() {
            if range.contains(&t) {
                values.clear();
                for &row in rows {
                    let x = col.data[row];
                    ensure!(
                        x.is_finite() && x.exp().is_finite(),
                        "invalid SkyGrid log population in {}",
                        col.name
                    );
                    values.push(x);
                }
                let avg = values.iter().sum::<f64>() / values.len() as f64;
                values.sort_unstable_by(f64::total_cmp);
                let constant = values[0] == values[values.len() - 1];
                let [lo, hi] = if constant {
                    [0., 0.]
                } else {
                    hpd(&values, 0.95, Compat::Tracer)
                };
                let med = if constant {
                    0.
                } else {
                    quantile(&values, 0.5, Compat::Tracer)
                };
                let point = |t| Point {
                    time: t,
                    height: if grid.calendar { grid.youngest - t } else { t },
                    mean: Some(avg.exp()),
                    median: Some(med.exp()),
                    lower: Some(lo.exp()),
                    upper: Some(hi.exp()),
                    count: rows.len(),
                };
                result.push(point(t));
                if i + 1 == self.logs.len() {
                    // Release duplicates the final knot before extrapolation.
                    while range.contains(&t) {
                        ensure!(
                            (result.len() + 1) as u64 * size_of::<Point>() as u64 <= budget,
                            "SkyGrid extension exceeds memory limit"
                        );
                        result.push(point(t));
                        let next = t + sign * spacing;
                        ensure!(next != t, "unrepresentable SkyGrid increment");
                        t = next;
                    }
                }
            }
            t += sign * spacing;
        }
        Ok(result)
    }
}
