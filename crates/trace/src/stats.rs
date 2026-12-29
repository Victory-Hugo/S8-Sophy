/// Linear interpolation at p*(n-1), equivalent to R quantile type 7.
pub(crate) fn interpolate(sorted: &[f64], p: f64) -> f64 {
    let t = p * ((sorted.len() - 1) as f64);
    let lo = t as usize;
    if t.fract() == 0. {
        sorted[lo]
    } else {
        sorted[lo] * (1. - t.fract()) + sorted[lo + 1] * t.fract()
    }
}

use anyhow::{Result, ensure};
use serde::Serialize;
use sophy_model::{Compat, Context};

#[derive(Clone, Debug, Serialize)]
pub struct Summary {
    pub count: usize,
    pub mean: f64,
    pub variance: f64,
    pub sd: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub q1: f64,
    pub q3: f64,
    pub cpd95: [f64; 2],
    pub hpd50: [f64; 2],
    pub hpd95: [f64; 2],
    pub geometric_mean: Option<f64>,
    pub act: Option<f64>,
    pub ess: Option<f64>,
    pub mcse: Option<f64>,
    pub step: f64,
    pub constant: bool,
    /// Last lag included in the integrated autocovariance.
    pub last_lag: usize,
    /// First rejected even lag. None means the lag limit was reached.
    pub cutoff: Option<usize>,
    pub warnings: Vec<&'static str>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Lag {
    pub lag: usize,
    pub pairs: usize,
    pub covariance: f64,
    pub correlation: Option<f64>,
}

pub(crate) fn quantile(sorted: &[f64], p: f64, compat: Compat) -> f64 {
    match compat {
        Compat::Sophy => interpolate(sorted, p),
        Compat::Beast2 => sorted[((sorted.len() as f64 * p) as usize).min(sorted.len() - 1)],
        _ => sorted[((sorted.len() as f64 * p).ceil() as usize).saturating_sub(1)],
    }
}

pub(crate) fn hpd(sorted: &[f64], p: f64, compat: Compat) -> [f64; 2] {
    let n = sorted.len();
    let count = match compat {
        Compat::Beast2 => (p * (n - 1) as f64).floor() as usize + 1,
        Compat::Sophy => (p * n as f64).ceil() as usize,
        _ => (p * n as f64).round() as usize,
    }
    .clamp(1, n);
    let d = count - 1;
    let mut low = 0;
    let mut width = sorted[d] - sorted[0];
    for i in 1..n - d {
        let next = sorted[i + d] - sorted[i];
        if next < width {
            low = i;
            width = next
        }
    }
    [sorted[low], sorted[low + d]]
}

pub(crate) fn stable_mean(v: &[f64]) -> f64 {
    let sum = compensated(v.iter().copied());
    if sum.is_finite() {
        sum / v.len() as f64
    } else {
        let scale = v.iter().map(|x| x.abs()).fold(0., f64::max);
        (compensated(v.iter().map(|&x| x / scale)) / v.len() as f64) * scale
    }
}

fn compensated(it: impl Iterator<Item = f64>) -> f64 {
    let mut sum: f64 = 0.;
    let mut adjustment = 0.;
    for x in it {
        let next = sum + x;
        adjustment += if sum.abs() > x.abs() {
            (sum - next) + x
        } else {
            (x - next) + sum
        };
        sum = next;
    }
    sum + adjustment
}

#[derive(Default)]
struct Correlation {
    act: Option<f64>,
    ess: Option<f64>,
    mcse: Option<f64>,
    last: usize,
    cutoff: Option<usize>,
    lags: Vec<Lag>,
}

/// A direct lag sum is the reference implementation. FX accumulates uncentred
/// products and separately shrinks each window sum at both ends. Centring first
/// would change the result on a high-offset trace.
struct Covariance<'a> {
    data: &'a [f64],
    profile: Compat,
    mean: f64,
    left: f64,
    right: f64,
}
impl<'a> Covariance<'a> {
    fn new(data: &'a [f64], profile: Compat, mean: f64) -> Self {
        let total = if profile == Compat::Beast2 {
            data.iter().sum()
        } else {
            0.
        };
        Self {
            data,
            profile,
            mean,
            left: total,
            right: total,
        }
    }
    fn next(&mut self, lag: usize) -> f64 {
        let n = self.data.len() - lag;
        let a = &self.data[..n];
        let b = &self.data[lag..];
        let numerator = if self.profile == Compat::Beast2 {
            let products = crate::fft::dot(a, b);
            let result =
                products - (self.left + self.right) * self.mean + self.mean * self.mean * n as f64;
            self.left -= a[n - 1];
            self.right -= b[0];
            result
        } else {
            let m = self.mean;
            a.iter().zip(b).map(|(x, y)| (x - m) * (y - m)).sum()
        };
        numerator / n as f64
    }
}

fn finite(x: f64) -> Option<f64> {
    x.is_finite().then_some(x)
}

fn correlation(
    v: &[f64],
    mean: f64,
    step: f64,
    compat: Compat,
    show_lags: usize,
    ctx: &Context,
) -> Result<Correlation> {
    let n = v.len();
    let limit = match compat {
        Compat::Beastx | Compat::Tracer => n.saturating_sub(1),
        _ => n,
    }
    .clamp(1, 2000);
    let mut direct = Covariance::new(v, compat, mean);
    let mut lags = Vec::with_capacity(show_lags.min(n));
    let base = direct.next(0);
    if show_lags > 0 {
        lags.push(Lag {
            lag: 0,
            pairs: n,
            covariance: base,
            correlation: finite(base / base.abs()),
        });
    }
    let mut total = base;
    let mut previous = 0.;
    let mut last = 0;
    let mut cutoff = None;
    for lag in 1..limit.max(show_lags.min(n)) {
        if lag >= show_lags && (cutoff.is_some() || lag + lag % 2 >= limit) {
            break;
        }
        if lag % 16 == 1 {
            ctx.check()?
        }
        let g = direct.next(lag);
        if lag < show_lags {
            lags.push(Lag {
                lag,
                pairs: n - lag,
                covariance: g,
                correlation: finite(g / base),
            })
        }
        if lag % 2 == 0 && cutoff.is_none() && lag < limit {
            if previous + g > 0. {
                total += 2. * (previous + g);
                last = lag;
            } else {
                cutoff = Some(lag);
            }
        }
        previous = g;
    }
    let (act, ess) = if compat == Compat::Beastx && base == 0. {
        (Some(0.), Some(1.))
    } else if base > 0. && total > 0. {
        let act = step * total / base;
        (finite(act), finite(step * (n as f64) / act))
    } else {
        (None, None)
    };
    Ok(Correlation {
        act,
        ess,
        mcse: finite((total / n as f64).sqrt()),
        last,
        cutoff,
        lags,
    })
}

/// Summarize a single chain after selection. ACT uses the supplied state step.
/// Values must be finite; missing-data rules are applied by the table layer.
pub fn summarize(values: &[f64], step: f64, compat: Compat) -> Result<Summary> {
    Ok(analyze(values, step, compat, 0, &Context::default())?.0)
}

fn center(v: &[f64], min: f64, max: f64, compat: Compat) -> (bool, bool, f64) {
    let constant = match compat {
        Compat::Beastx => (max / min - 1.).abs() <= f64::EPSILON.sqrt(),
        _ => max == min,
    };
    let upstream_constant = constant && matches!(compat, Compat::Beastx | Compat::Tracer);
    let mean = if upstream_constant {
        v[0]
    } else if compat == Compat::Sophy {
        stable_mean(v)
    } else {
        v.iter().sum::<f64>() / v.len() as f64
    };
    (constant, upstream_constant, mean)
}

fn variance(v: &[f64], compat: Compat, mean: f64, upstream_constant: bool) -> f64 {
    let n = v.len();
    let nf = n as f64;
    if upstream_constant {
        0.
    } else if compat == Compat::Beast2 {
        v.iter().map(|x| x * x).sum::<f64>() / nf - mean * mean
    } else {
        let terms = v.iter().map(|x| (x - mean).powi(2));
        let s = if compat == Compat::Sophy {
            compensated(terms)
        } else {
            terms.sum()
        };
        s / (n - 1).max(1) as f64
    }
}

/// Pooled descriptive statistics follow the selected profile. Concatenation
/// is never used to compute an ACT or the variance of the Monte Carlo error.
#[derive(Default, Serialize)]
pub(crate) struct Description {
    pub mean: Option<f64>,
    pub median: Option<f64>,
    pub sd: Option<f64>,
    pub hpd95: Option<[f64; 2]>,
    pub mcse: Option<f64>,
}
pub(crate) fn pooled(v: &mut [f64], compat: Compat, mcse: Option<f64>) -> Description {
    let (min, max) = v
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &x| {
            (lo.min(x), hi.max(x))
        });
    let (_, upstream, mean) = center(v, min, max, compat);
    let sd = variance(v, compat, mean, upstream).sqrt();
    v.sort_unstable_by(f64::total_cmp);
    Description {
        mean: finite(mean),
        sd: finite(sd),
        mcse,
        median: finite(if upstream {
            0.
        } else {
            quantile(v, 0.5, compat)
        }),
        hpd95: Some(if upstream {
            [0.; 2]
        } else {
            hpd(v, 0.95, compat)
        }),
    }
}

pub(crate) fn analyze(
    v: &[f64],
    step: f64,
    compat: Compat,
    show_lags: usize,
    ctx: &Context,
) -> Result<(Summary, Vec<Lag>)> {
    analyze_selected(v, step, compat, show_lags, ctx, true)
}

pub(crate) fn analyze_selected(
    v: &[f64],
    step: f64,
    compat: Compat,
    show_lags: usize,
    ctx: &Context,
    contiguous: bool,
) -> Result<(Summary, Vec<Lag>)> {
    ensure!(!v.is_empty(), "empty chain");
    ensure!(
        step.is_finite() && step > 0.,
        "step must be finite and positive"
    );
    ensure!(v.iter().all(|x| x.is_finite()), "non-finite trace value");
    let n = v.len();
    let nf = n as f64;
    let mut sorted = v.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    ctx.check()?;
    let (min, max) = (sorted[0], sorted[n - 1]);
    let mut warnings = vec![];
    let (constant, upstream_constant, mean) = center(v, min, max, compat);
    let variance = variance(v, compat, mean, upstream_constant);
    let sd = variance.sqrt();
    if !sd.is_finite() {
        warnings.push("non-finite standard deviation (overflow or cancellation)")
    }
    if !mean.is_finite() {
        warnings.push("sum overflow")
    }
    let gm = if !upstream_constant && min > 0. {
        finite((v.iter().map(|x| x.ln()).sum::<f64>() / nf).exp())
    } else {
        warnings.push(if upstream_constant {
            "geometric mean omitted for compatibility constant"
        } else {
            "geometric mean requires all positive draws"
        });
        None
    };
    let q = |p| {
        if upstream_constant {
            0.
        } else {
            quantile(&sorted, p, compat)
        }
    };
    let interval = |p| {
        if upstream_constant {
            [0.; 2]
        } else {
            hpd(&sorted, p, compat)
        }
    };
    let mut corr = if contiguous {
        correlation(v, mean, step, compat, show_lags, ctx)?
    } else {
        Correlation::default()
    };
    if upstream_constant || n < 2 {
        corr.act = None;
        corr.ess = None;
        corr.mcse = contiguous.then_some(0.);
        if upstream_constant {
            warnings.push("upstream constant trace reports zero quantiles and HPD endpoints");
        }
    }
    if n < 2 {
        warnings.push("single sample")
    }
    if contiguous && corr.ess.is_none() {
        warnings.push("ACT or ESS unavailable: degenerate trace or non-finite autocovariance")
    }
    if corr.ess.is_some_and(|e| e < 100.) {
        warnings.push("ESS below 100")
    }
    let (min, max) = if upstream_constant {
        (mean, mean)
    } else {
        (min, max)
    };
    Ok((
        Summary {
            count: n,
            mean,
            variance,
            sd,
            median: q(0.5),
            min,
            max,
            q1: q(0.25),
            q3: q(0.75),
            cpd95: [q(0.025), q(0.975)],
            hpd50: interval(0.5),
            hpd95: interval(0.95),
            geometric_mean: gm,
            act: corr.act,
            ess: corr.ess,
            mcse: corr.mcse,
            step,
            constant,
            last_lag: corr.last,
            cutoff: corr.cutoff,
            warnings,
        },
        corr.lags,
    ))
}

/// Deterministic non-parametric bootstrap. The SplitMix64 stream is exposed so
/// independent reference drivers can replay exactly the same index sequences.
pub fn bootstrap_indices(seed: u64, n: usize) -> impl Iterator<Item = usize> {
    let mut state = seed;
    std::iter::from_fn(move || {
        if n == 0 {
            return None;
        }
        loop {
            state = state.wrapping_add(0x9e3779b97f4a7c15);
            let mut r = state;
            r = (r ^ (r >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
            r = (r ^ (r >> 27)).wrapping_mul(0x94d049bb133111eb);
            r ^= r >> 31;
            // Rejection makes the reduction unbiased even when n is not a power of two.
            if r >= (n as u64).wrapping_neg() % (n as u64) {
                return Some((r % (n as u64)) as usize);
            }
        }
    })
}

#[derive(Debug, Clone, Serialize)]
pub struct Marginal {
    pub aicm: f64,
    pub bootstrap_se: f64,
    pub replicates: usize,
    pub seed: u64,
}

pub fn marginal(x: &[f64], seed: u64, ctx: &Context) -> Result<Marginal> {
    ensure!(
        x.len() > 1 && x.iter().all(|v| v.is_finite()),
        "AICM requires two or more finite sample values"
    );
    let n = x.len();
    let aicm = |v: &[f64]| {
        let mean = v.iter().sum::<f64>() / n as f64;
        let variance = v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (n - 1) as f64;
        2. * (variance - mean)
    };
    let mut rng = bootstrap_indices(seed, n);
    let mut sample = vec![0.; n];
    let mut values = [0.; 1000];
    for (rep, value) in values.iter_mut().enumerate() {
        if rep % 10 == 0 {
            ctx.update("bootstrap", rep as u64, Some(1000))?
        }
        for (dst, src) in sample.iter_mut().zip(&mut rng) {
            *dst = x[src]
        }
        *value = aicm(&sample);
    }
    ctx.update("bootstrap", 1000, Some(1000))?;
    let mean = values.iter().sum::<f64>() / 1000.;
    let se = (values.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / 999.).sqrt();
    ensure!(
        se.is_finite() && aicm(x).is_finite(),
        "AICM or bootstrap overflow"
    );
    Ok(Marginal {
        aicm: aicm(x),
        bootstrap_se: se,
        replicates: 1000,
        seed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frozen_statistics() {
        let mut rows = 0;
        for record in include_str!("../../../tests/fixtures/expected-statistics.tsv")
            .lines()
            .skip(1)
        {
            let f: Vec<_> = record.split('\t').collect();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../tests/fixtures/inputs")
                .join(f[0]);
            let data = sophy_io::load(&path, &Context::default()).unwrap();
            let values: Vec<_> = data
                .rows
                .iter()
                .skip(f[2].parse().unwrap())
                .map(|row| row.values[1].parse().unwrap())
                .collect();
            let s = summarize(
                &values,
                1000.,
                if f[1] == "X" {
                    Compat::Beastx
                } else {
                    Compat::Beast2
                },
            )
            .unwrap();
            let actual = [s.median, s.hpd95[0], s.hpd95[1]];
            for (a, b) in actual.iter().zip(&f[3..]) {
                assert_eq!(*a, b.parse::<f64>().unwrap(), "{record}");
            }
            rows += 1;
        }
        assert_eq!(rows, 8);
    }
    #[test]
    fn constant_profiles() {
        for profile in [
            Compat::Sophy,
            Compat::Beastx,
            Compat::Tracer,
            Compat::Beast2,
        ] {
            let s = summarize(&[5.; 4], 10., profile).unwrap();
            assert!(s.constant);
            assert_eq!(s.mean, 5.);
            assert_eq!(
                s.median,
                if matches!(profile, Compat::Tracer | Compat::Beastx) {
                    0.
                } else {
                    5.
                }
            );
            assert_eq!(s.ess, None);
        }
        assert_eq!(
            summarize(&[0.; 4], 10., Compat::Beastx).unwrap().ess,
            Some(1.)
        );
    }
    #[test]
    fn covariance_pairs() {
        let values = [1., 2., 3., 4., 5., 6.];
        let (x, lags) = analyze(&values, 7., Compat::Beastx, 6, &Context::default()).unwrap();
        let g0 = 17.5 / 6.;
        let total = g0 + 2. * (8.75 / 5. + 1. / 4.);
        assert!((x.act.unwrap() - 7. * total / g0).abs() < 1e-12);
        assert!((x.mcse.unwrap() - (total / 6.).sqrt()).abs() < 1e-12);
        assert_eq!(x.cutoff, Some(4));
        for (k, row) in lags.iter().enumerate() {
            assert_eq!(row.pairs, 6 - k)
        }
        assert_eq!(lags[5].covariance, -6.25);
        let x2 = summarize(&values, 70., Compat::Beastx).unwrap();
        assert!((x.ess.unwrap() - x2.ess.unwrap()).abs() < 1e-12);
        assert_eq!(x.hpd50, [1., 3.]);
    }
    #[test]
    fn stable_accumulation() {
        let x = [1e16, 1., -1e16];
        assert_eq!(summarize(&x, 1., Compat::Sophy).unwrap().mean, 1. / 3.);
        let infinite = [1., f64::INFINITY];
        assert!(summarize(&infinite, 1., Compat::Beastx).is_err());
    }
    #[test]
    fn bootstrap_replay() {
        let ctx = Context::default();
        let x = [-3., -5., -7.];
        let a = marginal(&x, 887, &ctx).unwrap();
        assert_eq!(a.aicm, 18.);
        let second = marginal(&x, 887, &ctx).unwrap();
        assert_eq!(a.bootstrap_se, second.bootstrap_se);
        let other = marginal(&x, 17, &ctx).unwrap();
        assert_ne!(a.bootstrap_se, other.bootstrap_se);
        assert_eq!(a.replicates, 1000);
    }
}
