//! Rank-normalised split diagnostics. Only original chain boundaries define a split.
//! The folding median, MCSE numerator and tail quantiles include the centre draws
//! of odd chains, even though splitting drops those draws.
use serde::Serialize;
use std::f64::consts::{PI, SQRT_2};

#[derive(Clone, Debug, Serialize, Default)]
pub struct Diagnostics {
    pub rhat: Option<f64>,
    pub rhat_rank: Option<f64>,
    pub rhat_folded: Option<f64>,
    pub ess_bulk: Option<f64>,
    pub ess_tail: Option<f64>,
    pub ess_mean: Option<f64>,
    pub mcse_mean: Option<f64>,
    pub reason: Option<String>,
    /// Counts before dropping the centre of odd-length chains.
    pub used: Vec<usize>,
    pub discarded: Vec<usize>,
    pub split_length: usize,
}

fn variance(v: &[f64]) -> f64 {
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (v.len() - 1) as f64
}

/// Invert a normal CDF using a closed-form erf approximation followed by
/// Newton iterations on the smaller of the two tails. Avoids CDF cancellation.
fn probit(p: f64) -> f64 {
    let q = p.min(1. - p);
    let w = (4. * q * (1. - q)).ln();
    let z = 2. / (PI * 0.147) + w / 2.;
    let mut x = (2. * ((z * z - w / 0.147).sqrt() - z)).max(0.).sqrt();
    for _ in 0..4 {
        let delta = (libm::erfc(x / SQRT_2) / 2. - q) * (2. * PI).sqrt() * (0.5 * x * x).exp();
        x += delta;
        if delta.abs() < 1e-15 {
            break;
        }
    }
    if p < 0.5 { -x } else { x }
}

fn rank_normalize(x: &mut [f64]) {
    let mut ord: Vec<usize> = (0..x.len()).collect();
    ord.sort_unstable_by(|&a, &b| x[a].total_cmp(&x[b]));
    let mut start = 0;
    while start < x.len() {
        let mut end = start + 1;
        while end < x.len() && x[ord[end]] == x[ord[start]] {
            end += 1
        }
        let rank = (start + end + 1) as f64 / 2.;
        let value = probit((rank - 0.375) / (x.len() as f64 + 0.25));
        for &i in &ord[start..end] {
            x[i] = value;
        }
        start = end;
    }
}

fn split<F: Fn(f64) -> f64>(chains: &[&[f64]], n: usize, f: F) -> Vec<f64> {
    let mut data = Vec::with_capacity((n / 2) * 2 * chains.len());
    for start in [0, n - n / 2] {
        for x in chains {
            data.extend(x[start..start + n / 2].iter().copied().map(&f));
        }
    }
    data
}

fn constant(x: &[f64]) -> bool {
    let (lo, hi) = x
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), &y| {
            (a.min(y), b.max(y))
        });
    lo == hi || hi - lo <= f64::EPSILON * hi.abs().max(lo.abs())
}

/// Compute R-hat and optionally autocorrelation ESS on a split matrix, in
/// column-major order. Using the common 1/N covariance denominator is critical.
fn evaluate(x: Vec<f64>, n: usize, need_ess: bool) -> (Option<f64>, Option<f64>) {
    evaluate_inner(x, n, need_ess, true)
}
fn evaluate_inner(
    mut x: Vec<f64>,
    n: usize,
    need_ess: bool,
    use_fft: bool,
) -> (Option<f64>, Option<f64>) {
    if constant(&x) {
        return (None, None);
    }
    let size = x.len() as f64;
    let mut means = Vec::with_capacity(x.len() / n);
    for chain in x.chunks_exact_mut(n) {
        let mean = chain.iter().sum::<f64>() / n as f64;
        means.push(mean);
        for obs in chain {
            *obs -= mean
        }
    }
    let between = variance(&means);
    let acov0 = x.iter().map(|v| v * v).sum::<f64>() / size;
    let within = acov0 * n as f64 / (n - 1) as f64;
    let total = acov0 + between;
    let rh = (total / within).sqrt();
    let rhat = rh.is_finite().then_some(rh);
    if !need_ess || n < 3 || !total.is_finite() || total <= 0. || within == 0. {
        return (rhat, None);
    }
    let normalize = |s: f64| 1. - (within - s / size) / total;
    let direct = |lag: usize| {
        normalize(
            x.chunks_exact(n)
                .map(|chain| crate::fft::dot(&chain[..n - lag], &chain[lag..]))
                .sum(),
        )
    };
    let mut fft: Option<Vec<f64>> = None;
    let mut rho = |lag: usize| {
        // Avoid a transform if the positive sequence stops after the first lags.
        if use_fft && lag >= 64 && n >= 1024 && fft.is_none() {
            fft = Some(crate::fft::pooled_covariance(&x, n));
        }
        match &fft {
            Some(terms) => normalize(terms[lag]),
            None => direct(lag),
        }
    };
    // Small FFT roundoff can flip the sign of a nearly cancelling pair and
    // change every following term. Recompute such decisions directly.
    let sign_guard = 64. * f64::EPSILON * (n as f64).log2().ceil() * (1. + within / total);
    // Geyer's initial positive sequence, monotone in adjacent-pair sums. The
    // last unpaired positive even lag contributes once, not twice.
    let mut pair = 1. + rho(1);
    let mut t = 0;
    let mut sum = 0.;
    let mut last = 1.;
    let mut previous = f64::INFINITY;
    while t + 5 < n && pair > 0. {
        sum += pair.min(previous);
        previous = previous.min(pair);
        t += 2;
        let mut even = rho(t);
        pair = even + rho(t + 1);
        if use_fft && t >= 64 && n >= 1024 && (pair.abs() <= sign_guard || even.abs() <= sign_guard)
        {
            even = direct(t);
            pair = even + direct(t + 1);
        }
        last = even.max(0.);
    }
    // posterior 1.8.1's short-chain case uses the lag-zero coefficient in
    // both the paired and unpaired terms.
    let raw_tau = if t == 0 { 2. } else { 2. * sum - 1. + last };
    let tau = raw_tau.max(1. / size.log10());
    (rhat, Some(size / tau))
}

/// Compute modern between-chain diagnostics. A short common prefix is used
/// only on explicit request. Inputs are post-selection and remain unmodified.
pub fn diagnostics(chains: &[&[f64]], common_prefix: bool) -> Diagnostics {
    let mut d = Diagnostics {
        used: vec![0; chains.len()],
        discarded: chains.iter().map(|s| s.len()).collect(),
        ..Default::default()
    };
    let n = chains.iter().map(|s| s.len()).min().unwrap_or(0);
    let reason = if chains.len() < 2 {
        Some("at least two chains required")
    } else if !common_prefix && chains.iter().any(|s| s.len() != n) {
        Some("unequal chain lengths; request a common prefix")
    } else if n < 4 {
        Some("need at least four retained draws per chain")
    } else if chains.iter().any(|s| s[..n].iter().any(|x| !x.is_finite())) {
        Some("non-finite draw")
    } else if chains.iter().all(|s| constant(&s[..n])) {
        Some(if chains.iter().any(|s| s[0] != chains[0][0]) {
            "constant within chains at different levels"
        } else {
            "constant draws"
        })
    } else {
        None
    };
    if let Some(s) = reason {
        d.reason = Some(s.into());
        return d;
    }
    d.used.fill(n);
    for lost in &mut d.discarded {
        *lost -= n
    }
    d.split_length = n / 2;
    let mut bulk = split(chains, n, |v| v);
    rank_normalize(&mut bulk);
    (d.rhat_rank, d.ess_bulk) = evaluate(bulk, n / 2, true);
    let mut all: Vec<f64> = chains.iter().flat_map(|s| s[..n].iter().copied()).collect();
    let sd = variance(&all).sqrt();
    all.sort_unstable_by(f64::total_cmp);
    let mid = crate::stats::interpolate(&all, 0.5);
    let (lower, upper) = (
        crate::stats::interpolate(&all, 0.05),
        crate::stats::interpolate(&all, 0.95),
    );
    drop(all);
    let mut folded = split(chains, n, |v| (v - mid).abs());
    rank_normalize(&mut folded);
    d.rhat_folded = evaluate(folded, n / 2, false).0;
    d.rhat = d.rhat_rank.zip(d.rhat_folded).map(|(r, f)| r.max(f));
    let low = evaluate(split(chains, n, |v| f64::from(v <= lower)), n / 2, true).1;
    let high = evaluate(split(chains, n, |v| f64::from(v >= upper)), n / 2, true).1;
    d.ess_tail = low.zip(high).map(|(l, h)| l.min(h));
    d.ess_mean = evaluate(split(chains, n, |v| v), n / 2, true).1;
    d.mcse_mean = d
        .ess_mean
        .map(|ess| sd / ess.sqrt())
        .filter(|v| v.is_finite());
    if d.rhat.is_none() || d.ess_bulk.is_none() || d.ess_tail.is_none() || d.mcse_mean.is_none() {
        d.reason = Some("constant or degenerate split, folded or tail series".into());
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normal_tails() {
        for (p, expected) in [
            (0.5, 0.),
            (0.975, 1.959963984540054),
            (1e-12, -7.034483825301132),
            (0.01, -2.32634787404084),
        ] {
            assert!((probit(p) - expected).abs() < 1e-12);
        }
    }
    #[test]
    fn tied_ranks() {
        let mut x = [1., 0., -0., 1., 1., 0.];
        rank_normalize(&mut x);
        assert!(x[0] > 0.0 && (x[1] + x[0]).abs() < 1e-14);
        assert_eq!(x[1], x[2]);
        assert_eq!(x[0], x[4]);
    }
    #[test]
    fn edge_cases() {
        let a = [0.; 10];
        let b = [1.; 7];
        let c = [2., 3., 4., 3., 2., 1., 2., 1., 4.];
        assert!(diagnostics(&[&a], false).rhat.is_none());
        assert!(
            diagnostics(&[&a, &b], false)
                .reason
                .unwrap()
                .contains("unequal")
        );
        assert!(
            diagnostics(&[&a, &b], true)
                .reason
                .unwrap()
                .contains("different")
        );
        let both = diagnostics(&[&c, &b], true);
        assert_eq!(both.discarded, [2, 0]);
        assert_eq!(both.used, [7, 7]);
        let mut d = c;
        d[2] = f64::NAN;
        assert!(
            diagnostics(&[&c, &d], false)
                .reason
                .unwrap()
                .contains("non-finite")
        );
    }
    #[test]
    fn posterior_181() {
        // Independent R posterior values for X <- matrix(sin((1:(2*n))^1.1), nrow=n).
        for (n, want) in [
            (6, [1.0761779901212238, 6., 6., 0.297_230_814_238_379_2]),
            (
                15,
                [
                    0.932_331_645_637_198_1,
                    30.481196348805252,
                    39.595_959_595_959_61,
                    0.13488263505338902,
                ],
            ),
            (
                100,
                [
                    0.990_998_699_080_321_8,
                    260.506_466_907_704,
                    225.67417051108615,
                    0.042452410336541305,
                ],
            ),
            (
                1001,
                [
                    0.9994324478008878,
                    2003.5982092573288,
                    1862.8018233033647,
                    0.014558374809756225,
                ],
            ),
        ] {
            let x: Vec<_> = (1..=n * 2).map(|i| (i as f64).powf(1.1).sin()).collect();
            let d = diagnostics(&[&x[..n], &x[n..]], false);
            for (v, expected) in [d.rhat, d.ess_bulk, d.ess_tail, d.mcse_mean]
                .into_iter()
                .zip(want)
            {
                assert!(
                    (v.unwrap() / expected - 1.).abs() < 1e-9,
                    "{n}, {d:?}, {expected}"
                )
            }
        }
    }

    #[test]
    fn fft_and_direct_cutoff_agree_for_short_periods_and_long_tails() {
        for n in [1024, 1025, 2049] {
            for cycle in [5.5, 2.25, 3., 512., 513., 4096.] {
                let v: Vec<_> = (0..n * 4)
                    .map(|j| ((j % n) as f64 * 2. * PI / cycle).cos() + (j / n) as f64 * 0.0001)
                    .collect();
                let direct = super::evaluate_inner(v.clone(), n, true, false);
                let fft = super::evaluate_inner(v, n, true, true);
                assert_eq!(direct.0, fft.0);
                assert!(
                    (direct.1.unwrap() - fft.1.unwrap()).abs() <= 1e-10 * direct.1.unwrap().max(1.)
                );
            }
        }
    }
}
