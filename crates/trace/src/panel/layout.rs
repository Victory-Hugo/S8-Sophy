//! Presentation only. None of these choices change the analysed rows,
//! posterior summaries, parameter ordering, or the exported data table.
use super::{Layer, Request};
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use std::collections::BTreeSet;

pub(super) fn selection(r: &Request, count: usize) -> Result<Vec<usize>> {
    let Some(value) = r.opt("plot-layers") else {
        return Ok((0..count).collect());
    };
    let mut selected = BTreeSet::new();
    for token in value.split(',') {
        let n = token
            .parse::<usize>()
            .context("plot-layers requires one-based integers")?;
        ensure!(
            (1..=count).contains(&n) && selected.insert(n - 1),
            "plot-layers must reference distinct existing layers"
        );
    }
    Ok(selected.into_iter().collect())
}

pub(super) fn ranges(r: &Request, count: usize, vertical: bool) -> Result<Vec<Option<&str>>> {
    let (panels, all) = if vertical {
        ("plot-y-ranges", "y-range")
    } else {
        ("plot-x-ranges", "x-range")
    };
    let Some(value) = r.opt(panels) else {
        return Ok(vec![r.opt(all); count]);
    };
    let ranges: Vec<_> = value.split(',').map(Some).collect();
    ensure!(
        ranges.len() == count,
        "{panels} needs one range for each visible pane"
    );
    Ok(ranges)
}

pub(super) const BAND_ALPHA: f64 = 0.45;
#[derive(Clone, Copy, Serialize)]
pub(super) struct HistoryAxes {
    pub x: [f64; 2],
    pub y: [f64; 2],
    pub log: bool,
    pub positive: bool,
    pub band_alpha: f64,
}

/// Compute both boundaries from the unthinned curve. A log view never
/// substitutes an artificial positive value for zero or a negative rate.
pub(super) fn history(
    r: &Request,
    layers: &[Layer<'_>],
    group: &[usize],
    x_range: Option<&str>,
    y_range: Option<&str>,
) -> Result<HistoryAxes> {
    let mut xlo = f64::INFINITY;
    let mut xhi = f64::NEG_INFINITY;
    let mut ylo = f64::INFINITY;
    let mut yhi = f64::NEG_INFINITY;
    let mut grid = false;
    let mut root = false;
    for &index in group {
        let l = &layers[index];
        grid |= l.parameter == "skygrid";
        root |= l
            .root
            .is_some_and(|marks| marks.into_iter().any(f64::is_finite));
        for d in l.data.iter() {
            if !d.x.is_finite() {
                continue;
            }
            xlo = xlo.min(d.x);
            xhi = xhi.max(d.x);
            if d.y.is_finite() {
                ylo = ylo.min(d.y);
                yhi = yhi.max(d.y);
            }
            if !r.flag("hide-interval") {
                ylo = ylo.min(d.lower.unwrap_or(f64::INFINITY));
                yhi = yhi.max(d.upper.unwrap_or(f64::NEG_INFINITY));
            }
        }
    }
    let (lo, hi) = super::render::range(x_range, xlo, xhi, 0.)?;
    let spec = y_range;
    let (mut bottom, upper) = super::render::range(spec, ylo, yhi, 0.06)?;
    if spec.is_none() && ylo >= 0. && layers[group[0]].unit == "population" {
        bottom = bottom.max(0.);
    }
    let positive =
        ylo.is_finite() && yhi.is_finite() && ylo > 0. && (spec.is_none() || bottom > 0.);
    let log = layers[group[0]].unit == "population"
        && positive
        && r.opt("population-scale").map_or(grid, |v| v == "log");
    let y = if log && spec.is_none() {
        let mut base = ylo.log10().floor();
        let mut top = yhi.log10().ceil();
        // Tracer's LogAxis chooses the decade strictly below a positive
        // power of ten. Adding the root-marker layer calibrates it again.
        if grid && r.compat == sophy_model::Compat::Tracer {
            if ylo > 1. && 10f64.powf(base) >= ylo {
                base -= 1.;
            }
            if root && base > 0. {
                base -= 1.;
            }
        }
        if base == top {
            base -= 1.;
            top += 1.;
        }
        let a = 10_f64.powf(base);
        let b = 10_f64.powf(top);
        [
            if a > 0. { a } else { ylo },
            if b.is_finite() { b } else { yhi },
        ]
    } else {
        [bottom, upper]
    };
    Ok(HistoryAxes {
        x: [lo, hi],
        y,
        log,
        positive,
        band_alpha: BAND_ALPHA,
    })
}

/// Tracer 1.7.2 passes (mean, median) to a (median, mean) plot constructor.
/// Only the displayed vertical guide follows that historical convention.
/// Root summaries, the centre curve, and native Sophy guides stay literal.
pub(super) fn root_lines(r: &Request, layer: &Layer<'_>) -> Vec<(f64, &'static str)> {
    let Some(mark) = layer.root else {
        return vec![];
    };
    let swapped = layer.parameter == "skygrid" && r.compat == sophy_model::Compat::Tracer;
    let mean = (r.opt("center") == Some("mean")) != swapped;
    [
        (mark[0], "Lower 95% HPD"),
        if mean {
            (mark[2], "Mean")
        } else {
            (mark[1], "Median")
        },
        (mark[3], "Upper 95% HPD"),
    ]
    .into_iter()
    .filter(|(value, _)| value.is_finite())
    .collect()
}

pub(super) fn major_root(label: &str) -> bool {
    matches!(label, "Mean" | "Median")
}
