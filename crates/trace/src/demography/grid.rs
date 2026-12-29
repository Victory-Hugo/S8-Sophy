//! A single, explicit time coordinate system for all demographic layers.
use super::{Frame, Input, model};
use crate::{
    data::calendar,
    stats::{hpd, quantile, stable_mean},
};
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use sophy_model::{Compat, Request};

#[derive(Clone, Debug, Serialize)]
pub(super) struct Root {
    pub column: String,
    pub mean: f64,
    pub median: f64,
    pub hpd95: [f64; 2],
    pub count: usize,
}
impl Root {
    pub fn summary(
        r: &Request,
        f: &Frame,
        rows: &[usize],
        tree_heights: &[f64],
    ) -> Result<Option<Self>> {
        let mut v = Vec::with_capacity(rows.len());
        let column = if let Some(name) = r.opt("root-height").or_else(|| model::resolve("root", f))
        {
            if f.delphy {
                ensure!(
                    sophy_io::delphy::meaning(name) != sophy_io::delphy::Meaning::CalendarYear,
                    "calendar column {name} is not a relative root height"
                );
            }
            let input = Input::bind(name, f)?;
            for &i in rows {
                v.push(input.at(i)?);
            }
            name.to_owned()
        } else if !tree_heights.is_empty() {
            v.extend_from_slice(tree_heights);
            "paired tree length to latest tip".into()
        } else {
            return Ok(None);
        };
        ensure!(v.iter().all(|&x| x >= 0.), "root height cannot be negative");
        let mean = if r.compat == Compat::Tracer {
            v.iter().sum::<f64>() / v.len() as f64
        } else {
            stable_mean(&v)
        };
        v.sort_unstable_by(f64::total_cmp);
        let constant = r.compat == Compat::Tracer && v[0] == v[v.len() - 1];
        Ok(Some(Self {
            column,
            mean,
            median: if constant {
                0.
            } else {
                quantile(&v, 0.5, r.compat)
            },
            hpd95: if constant {
                [0.; 2]
            } else {
                hpd(&v, 0.95, r.compat)
            },
            count: v.len(),
        }))
    }
}

#[derive(Clone, Copy, Debug, Serialize)]
pub(super) struct Grid {
    pub youngest: f64,
    pub calendar: bool,
    pub min: f64,
    pub max: f64,
    pub max_height: f64,
    pub bins: usize,
    pub spacing: f64,
    pub tracer: bool,
}
impl Grid {
    pub fn new(r: &Request, root: Option<&Root>) -> Result<Self> {
        let tracer = r.compat == Compat::Tracer;
        let bins = r.opt("bins").unwrap_or("100").parse::<usize>()?;
        ensure!(
            (2..=2000).contains(&bins),
            "bins must be between 2 and 2000"
        );
        let youngest = calendar(r.opt("age-of-youngest").unwrap_or("0"))?;
        let calendar_axis = match r.opt("direction").unwrap_or("auto") {
            "auto" => youngest > 0.,
            "calendar" => true,
            "backward" => false,
            _ => anyhow::bail!("direction must be auto, backward or calendar"),
        };
        let manual = if let Some(range) = r.opt("time-range") {
            let (lo, hi) = range
                .split_once("..")
                .context("expected time-range min..max")?;
            Some((calendar(lo)?, calendar(hi)?))
        } else {
            None
        };
        let max_height = match r.opt("max-height") {
            Some("lower") => root.context("lower requires root heights")?.hpd95[0],
            Some("median") => root.context("median requires root heights")?.median,
            Some("mean") => root.context("mean requires root heights")?.mean,
            Some("upper") => root.context("upper requires root heights")?.hpd95[1],
            Some(s) => s.parse::<f64>().context("invalid max-height")?,
            None => {
                if let Some(v) = root {
                    v.hpd95[usize::from(!tracer || r.opt("model") == Some("skygrid"))]
                } else if let Some((lo, hi)) = manual {
                    if calendar_axis {
                        youngest - lo
                    } else {
                        hi + youngest
                    }
                } else {
                    anyhow::bail!("select --root-height or provide --max-height or --time-range")
                }
            }
        };
        ensure!(
            max_height.is_finite()
                && (max_height > 0. || (tracer && max_height == 0. && manual.is_some())),
            "maximum height must be positive (for a constant root in Tracer choose --max-height mean)"
        );
        let (min, max) = manual.unwrap_or({
            if calendar_axis {
                (youngest - max_height, youngest)
            } else {
                (0., max_height - youngest)
            }
        });
        let spacing = (max - min) / (bins - 1) as f64;
        ensure!(
            min.is_finite()
                && max.is_finite()
                && spacing.is_finite()
                && spacing > 0.
                && min + spacing > min,
            "invalid or unrepresentable time range"
        );
        Ok(Self {
            youngest,
            calendar: calendar_axis,
            min,
            max,
            max_height,
            bins,
            spacing,
            tracer,
        })
    }
    pub fn time(self, height: f64) -> f64 {
        if self.calendar {
            self.youngest - height
        } else {
            height - self.youngest
        }
    }
    pub fn points(self) -> Vec<(f64, f64)> {
        let start = if self.calendar { self.max } else { self.min };
        let initial = if self.calendar {
            self.youngest - start
        } else if self.tracer {
            self.youngest
        } else {
            start + self.youngest
        };
        let d = if self.calendar {
            -self.spacing
        } else {
            self.spacing
        };
        let mut t = start;
        let mut h = initial;
        let mut pairs = Vec::with_capacity(self.bins);
        for k in 0..self.bins {
            if !self.tracer {
                t = start + d * k as f64;
                h = initial + self.spacing * k as f64;
                if k + 1 == self.bins {
                    t = if self.calendar { self.min } else { self.max };
                    let tolerance =
                        16. * f64::EPSILON * self.max.abs().max(self.max_height.abs()).max(1.);
                    if (h - self.max_height).abs() < tolerance {
                        h = self.max_height
                    }
                }
            }
            pairs.push((t, h));
            h += self.spacing;
            t += d;
        }
        pairs
    }
}

#[derive(Default, Clone, Copy, Debug, Serialize)]
pub(super) struct Point {
    pub time: f64,
    pub height: f64,
    pub count: usize,
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub lower: Option<f64>,
    pub upper: Option<f64>,
}
impl Point {
    pub fn sample(time: f64, height: f64, v: &mut [f64], compat: Compat) -> Self {
        let mut result = Self {
            time,
            height,
            count: v.len(),
            ..Self::default()
        };
        if !v.is_empty() {
            let mean = if compat == Compat::Tracer {
                v.iter().sum::<f64>() / v.len() as f64
            } else {
                stable_mean(v)
            };
            result.mean = mean.is_finite().then_some(mean);
            // NaN sorts after positive infinity in the release's quantile path.
            // A negative NaN can arise at t=0 in the first exp-logistic draw.
            if compat == Compat::Tracer && !mean.is_finite() {
                for x in v.iter_mut().filter(|x| x.is_nan()) {
                    *x = f64::NAN;
                }
            }
            v.sort_unstable_by(f64::total_cmp);
            let q = |p| {
                let x = quantile(v, p, compat);
                x.is_finite().then_some(x)
            };
            result.median = q(0.5);
            result.lower = q(0.025);
            result.upper = q(0.975);
        }
        result
    }
}
