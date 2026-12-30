//! Numerical layers shared by exact TSV export, vector graphics and previews.
//! Raw trace and joint rows borrow the input to avoid another posterior copy.
mod build;
mod layout;
mod pdf;
mod render;

use crate::{
    data::{Column, Frame},
    export::quote,
};
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use serde_json::{Value, json};
use sophy_model::{Context, Request};
use std::{io::Write, path::Path};

pub(super) fn validate_styles(r: &Request) -> Result<()> {
    render::slots(r)?;
    render::column_span(r)?;
    Ok(())
}

fn state_delta(state: i128, origin: i128) -> f64 {
    state
        .checked_sub(origin)
        .map_or_else(|| state as f64 - origin as f64, |x| x as f64)
}
pub(super) const NAMES: &[&str] = &[
    "estimates",
    "interval",
    "trace",
    "density",
    "kde",
    "histogram",
    "violin",
    "box",
    "bar",
    "scatter",
    "bubble",
    "group",
    "correlation",
    "joint",
    "acf",
    "diagnostics",
];

#[derive(Clone, Copy, Default, Debug)]
pub(crate) struct Datum {
    pub x: f64,
    pub y: f64,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
    pub count: Option<usize>,
    pub probability: Option<f64>,
    pub marginal_x: Option<usize>,
    pub marginal_y: Option<usize>,
    pub state: Option<i128>,
    pub index: Option<usize>,
    pub peer_index: Option<usize>,
    pub burn: bool,
    pub break_before: bool,
    pub weight: Option<f64>,
}
impl Datum {
    pub fn point(x: f64, y: f64) -> Self {
        Self {
            x,
            y,
            ..Self::default()
        }
    }
}

/// Align observations by original state, retaining both raw record indices.
/// These frames have already rejected restarts outside paired tree analysis.
#[derive(Clone, Copy, Debug)]
struct Series<'a> {
    f: &'a Frame,
    c: &'a Column,
    ess: Option<f64>,
}
impl<'a> Series<'a> {
    fn label(self, across: bool) -> String {
        if across {
            format!("{} · {}", self.f.chain, self.c.name)
        } else {
            self.c.name.clone()
        }
    }

    fn pairs(self, other: Self) -> impl Iterator<Item = (usize, usize, f64, f64)> + 'a {
        let (mut i, mut j) = (self.f.start, other.f.start);
        std::iter::from_fn(move || {
            while i < self.f.states.len() && j < other.f.states.len() {
                match self.f.states[i].cmp(&other.f.states[j]) {
                    std::cmp::Ordering::Less => i += 1,
                    std::cmp::Ordering::Greater => j += 1,
                    std::cmp::Ordering::Equal => {
                        let (x, y) = (self.c.data[i], other.c.data[j]);
                        i += 1;
                        j += 1;
                        if x.is_finite() && y.is_finite() {
                            return Some((i - 1, j - 1, x, y));
                        }
                    }
                }
            }
            None
        })
    }
}

#[derive(Debug)]
enum Data<'a> {
    Owned(Vec<Datum>),
    Trace {
        f: &'a Frame,
        c: &'a Column,
        origin: i128,
        skip: usize,
    },
    Paired {
        x: Series<'a>,
        y: Series<'a>,
        count: usize,
    },
}
impl Data<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Owned(v) => v.len(),
            Self::Trace { f, skip, .. } => f.states.len() - skip,
            Self::Paired { count, .. } => *count,
        }
    }
    fn iter(&self) -> Box<dyn Iterator<Item = Datum> + '_> {
        match self {
            Self::Owned(v) => Box::new(v.iter().copied()),
            Self::Trace { f, c, origin, skip } => Box::new(
                f.states
                    .iter()
                    .enumerate()
                    .skip(*skip)
                    .map(move |(i, &state)| {
                        let delta = state_delta(state, *origin);
                        Datum {
                            x: delta,
                            y: c.data[i],
                            state: Some(state),
                            index: Some(f.indices[i]),
                            burn: i < f.start,
                            break_before: f.breaks.get(i).copied().unwrap_or_default(),
                            ..Datum::default()
                        }
                    }),
            ),
            Self::Paired { x, y, .. } => Box::new(x.pairs(*y).map(move |(i, j, u, v)| Datum {
                x: u,
                y: v,
                state: Some(x.f.states[i]),
                index: Some(x.f.indices[i]),
                peer_index: Some(y.f.indices[j]),
                ..Datum::default()
            })),
        }
    }
}
#[derive(Default, Debug, Clone, Copy, Serialize)]
struct Bounds {
    min: f64,
    low: f64,
    mean: f64,
    median: f64,
    high: f64,
    max: f64,
}
#[derive(Debug)]
pub(crate) struct Layer<'a> {
    pub chain: usize,
    pub label: String,
    pub kind: &'static str,
    pub parameter: String,
    pub group: Option<String>,
    pub unit: String,
    data: Data<'a>,
    source: Vec<Series<'a>>,
    preview_count: Option<usize>,
    pub x_labels: Vec<String>,
    pub y_labels: Vec<String>,
    bounds: Option<Bounds>,
    pub width: Option<f64>,
    pub bandwidth: Option<f64>,
    pub relative: bool,
    pub cutoff: Option<usize>,
    pub root: Option<[f64; 4]>,
    pub total: usize,
}
impl<'a> Layer<'a> {
    pub fn new(chain: usize, parameter: &str, kind: &'static str, points: Vec<Datum>) -> Self {
        let total = points.len();
        Self {
            chain,
            parameter: parameter.into(),
            label: format!("{chain} · {parameter}"),
            kind,
            source: vec![],
            preview_count: None,
            data: Data::Owned(points),
            bounds: None,
            x_labels: vec![],
            y_labels: vec![],
            bandwidth: None,
            width: None,
            relative: false,
            cutoff: None,
            root: None,
            group: None,
            unit: String::new(),
            total,
        }
    }
    fn raw_x(&self, d: &Datum) -> String {
        if self.kind == "trace" {
            d.state
                .map(|n| n.to_string())
                .unwrap_or_else(|| d.x.to_string())
        } else {
            d.x.to_string()
        }
    }
    fn metadata(&self) -> Value {
        json!({"chain":self.chain,"label":self.label,"kind":self.kind,"column":self.parameter,"group":self.group,
        "count":self.total,"points":self.data.len(),"preview_count":self.preview_count,
        "x_labels":self.x_labels,"y_labels":self.y_labels,
        "source_chains":self.source.iter().map(|v|v.f.chain).collect::<Vec<_>>(),"width":self.width,"bandwidth":self.bandwidth,"relative":self.relative,
        "summary":self.bounds,"cutoff":self.cutoff,"unit":self.unit,
        "state_origin":if let Data::Trace{origin,..}=&self.data{Some(origin.to_string())}else{None}})
    }
}

fn sampled(values: impl Iterator<Item = Datum>, len: usize, width: usize) -> Vec<[f64; 2]> {
    let size = if len <= width {
        1
    } else {
        len.div_ceil((width / 4).max(1))
    };
    let mut result = Vec::with_capacity(width);
    let mut values = values.enumerate().peekable();
    while values.peek().is_some() {
        let mut first = None;
        let mut min = None;
        let mut max = None;
        let mut last = None;
        for (i, d) in values.by_ref().take(size) {
            let (x, y) = if let Some(v) = d.weight {
                (i as f64, v)
            } else {
                (d.x, d.y)
            };
            if !x.is_finite() || !y.is_finite() {
                continue;
            }
            let p = (i, [x, y]);
            first.get_or_insert(p);
            if min.is_none_or(|(_, v): (_, [f64; 2])| y < v[1]) {
                min = Some(p);
            }
            if max.is_none_or(|(_, v): (_, [f64; 2])| y > v[1]) {
                max = Some(p);
            }
            last = Some(p);
        }
        let mut selected = [first, min, max, last];
        selected.sort_unstable_by_key(|p| p.map(|x| x.0));
        let mut previous = None;
        for (i, p) in selected.into_iter().flatten() {
            if previous != Some(i) {
                result.push(p);
                previous = Some(i);
            }
        }
    }
    result
}
pub(crate) fn preview(r: &Request, layers: &[Layer<'_>]) -> Result<Value> {
    let width = r.opt("preview-width").unwrap_or("320").parse::<usize>()?;
    ensure!(width >= 4, "preview-width must be at least four");
    let count = layers.len().clamp(1, 64);
    // Each independent density, histogram or joint layer needs usable
    // resolution. At 64 layers the default histogram still fits in full.
    let budget = if layers.iter().any(|l| {
        matches!(
            l.kind,
            "kde" | "violin" | "histogram" | "bar" | "scatter" | "bubble"
        )
    }) {
        16384
    } else {
        1600
    };
    let mut limit = width.min(budget / count);
    if let Some(number) = r.opt("sample") {
        let n = number.parse::<usize>()?;
        ensure!(n >= 4, "sample must be at least four");
        limit = limit.min(n);
    }
    if r.flag("sample-only") {
        limit = limit.min(500);
    }
    let mut previews = vec![];
    let (paints, _) = render::palette(r, layers)?;
    let mut axes = vec![None; layers.len()];
    if layers.first().is_some_and(|l| l.kind == "demography") {
        let groups = render::groups(r, layers, 0..layers.len());
        for group in groups {
            let axis = layout::history(r, layers, &group, r.opt("x-range"), r.opt("y-range"))?;
            for index in group {
                axes[index] = Some(axis);
            }
        }
    }
    for (index, (layer, paint)) in layers.iter().zip(paints).take(count).enumerate() {
        // A correlation cell carries a coefficient, not the point's y coordinate.
        // Missing coefficients (constant or disjoint series) stay null. Keep
        // all cells of every 16-column screen including multi-chain views.
        if layer.kind == "correlation" {
            let stride = layer.data.len().div_ceil(32768 / count).max(1);
            let points: Vec<_> = layer
                .data
                .iter()
                .enumerate()
                .step_by(stride)
                .map(|(i, d)| (i, d.weight))
                .collect();
            let colors = render::cell_colors(layer, points.iter().map(|p| p.1));
            previews
                .push(json!({"label":layer.label,"points":points,"paint":paint,"cells":colors}));
            continue;
        }
        let points = if let Some(n) = layer.preview_count {
            let stride = (layer.data.len() / n).max(1);
            sampled(layer.data.iter().step_by(stride).take(n), n, limit)
        } else {
            sampled(layer.data.iter(), layer.data.len(), limit)
        };
        let cells = render::cell_colors(layer, points.iter().map(|p| Some(p[1])));
        let mut preview = json!({"label":layer.label,"points":points,"paint":paint,"cells":cells});
        if let Some(axis) = axes[index] {
            preview["axis"] = json!(axis);
            preview["root_lines"] = json!(layout::root_lines(r, layer));
        }
        previews.push(preview);
    }
    Ok(Value::Array(previews))
}

fn text<T: ToString>(v: Option<T>) -> String {
    v.map_or_else(|| "NA".into(), |v| v.to_string())
}
fn label(labels: &[String], index: f64) -> String {
    if !index.is_finite() || index < 0. || index.fract() != 0. {
        return String::new();
    }
    labels
        .get(index as usize)
        .map_or_else(String::new, |name| quote(name))
}
fn tsv(panel: &str, layers: &[Layer<'_>], ctx: &Context, w: &mut dyn Write) -> Result<()> {
    writeln!(
        w,
        "panel\tchain\tlayer\tkind\tparameter\tgroup\tx\ty\tx_label\ty_label\tindex\tstate\tburnin\tcount\tprobability\tmarginal_x\tmarginal_y\tweight\tlower\tupper\tmean\tmedian\twhisker_min\twhisker_max\tbandwidth\twidth\trelative\tcutoff\tunit\tpeer_index"
    )?;
    for layer in layers {
        let b = layer.bounds;
        let prefix = format!(
            "{panel}\t{}\t{}\t{}\t{}\t{}",
            layer.chain,
            quote(&layer.label),
            layer.kind,
            quote(&layer.parameter),
            quote(layer.group.as_deref().unwrap_or(""))
        );
        let suffix = format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
            text(b.map(|v| v.mean)),
            text(b.map(|v| v.median)),
            text(b.map(|v| v.min)),
            text(b.map(|v| v.max)),
            text(layer.bandwidth),
            text(layer.width),
            layer.relative,
            text(layer.cutoff),
            quote(&layer.unit)
        );
        for (i, d) in layer.data.iter().enumerate() {
            if i.is_multiple_of(8192) {
                ctx.check()?;
            }
            writeln!(
                w,
                "{prefix}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{suffix}\t{}",
                layer.raw_x(&d),
                text(d.y.is_finite().then_some(d.y)),
                label(&layer.x_labels, d.x),
                label(&layer.y_labels, d.y),
                text(d.index),
                text(d.state),
                d.burn,
                text(d.count),
                text(d.probability),
                text(d.marginal_x),
                text(d.marginal_y),
                text(d.weight),
                text(d.lower.or_else(|| b.map(|b| b.low))),
                text(d.upper.or_else(|| b.map(|b| b.high))),
                text(d.peer_index)
            )?;
        }
    }
    Ok(())
}
pub(crate) fn draw(r: &Request, ctx: &Context, panel: &str, layers: &[Layer<'_>]) -> Result<()> {
    if ctx.vector.is_some() || r.opt("pdf").is_some() || r.opt("svg").is_some() {
        render::write(r, ctx, panel, layers)?;
    }
    Ok(())
}
pub(crate) fn run(r: &Request, ctx: &Context, frames: &[Frame], rows: &mut [Value]) -> Result<()> {
    if ctx.vector.is_none()
        && ["panel", "preview-width", "panel-data", "svg", "pdf"]
            .iter()
            .all(|k| r.opt(k).is_none())
    {
        return Ok(());
    }
    let panel = r.opt("panel").unwrap_or("estimates");
    let layers = build::layers(r, ctx, frames, rows)?;
    ensure!(!layers.is_empty(), "panel has no finite observations");
    if let Some(path) = r.opt("panel-data") {
        ctx.atomic(Path::new(path), |w| tsv(panel, &layers, ctx, w))?;
    }
    draw(r, ctx, panel, &layers)?;
    if r.flag("workspace") {
        return Ok(());
    }
    let first = rows.first_mut().context("empty panel")?;
    first["preview"] = preview(r, &layers)?;
    first["panel"] = json!(panel);
    first["layers"] = Value::Array(layers.iter().map(Layer::metadata).collect());
    if layers.len() > 64 {
        first["preview_omitted_layers"] = json!(layers.len() - 64);
    }
    Ok(())
}
