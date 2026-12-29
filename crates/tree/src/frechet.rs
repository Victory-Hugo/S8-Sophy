//! Fréchet correlation ESS for a single chain of rooted trees.
//!
//! The sufficient statistic is the sum of squared RF distances for each
//! lag. Accumulate each unordered pair just once; input order matters.
use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
pub struct Frechet {
    pub samples: usize,
    pub pairs: u128,
    pub variance: Option<f64>,
    pub lag_pairs: Vec<usize>,
    pub lag_squares: Vec<u128>,
    pub rho: Vec<f64>,
    /// First lag whose correlation and predecessor have nonpositive sum.
    /// Equal to the sample count if no such pair is encountered.
    pub cutoff: Option<usize>,
    pub act: Option<f64>,
    pub ess: Option<f64>,
    pub reason: Option<&'static str>,
}

/// `sums[d]` is the sum for lag d. The entry at lag zero is zero.
pub fn frechet(sums: Vec<u128>) -> Frechet {
    let n = sums.len();
    let pairs = (n as u128) * (n.saturating_sub(1) as u128) / 2;
    let mut out = Frechet {
        samples: n,
        pairs,
        variance: None,
        lag_pairs: (1..=n).rev().collect(),
        lag_squares: sums,
        rho: vec![],
        cutoff: None,
        act: None,
        ess: None,
        reason: None,
    };
    if n < 2 {
        out.reason = Some("fewer than two retained samples");
        return out;
    }
    let total: f64 = out.lag_squares.iter().map(|s| *s as f64).sum();
    let var = total / (2 * pairs) as f64;
    out.variance = Some(var);
    if var == 0.0 {
        out.reason = Some("zero RF variance (identical rooted topologies)");
        return out;
    }
    out.rho = out
        .lag_squares
        .iter()
        .zip(&out.lag_pairs)
        .map(|(&s, &k)| 1.0 - 0.5 * (s as f64 / k as f64) / var)
        .collect();
    let stop = out
        .rho
        .windows(2)
        .position(|p| p[0] + p[1] <= 0.)
        .map_or(n, |i| i + 1);
    out.cutoff = Some(stop);
    let act = out.rho[1..stop].iter().fold(1.0, |acc, r| acc + 2. * r);
    out.act = Some(act);
    if act <= 0.0 {
        out.reason = Some("nonpositive integrated autocorrelation time");
    } else {
        out.ess = Some(n as f64 / act);
        if n < 3 {
            out.reason = Some("short chain (only one RF pair)");
        }
    }
    out
}

/// Sizes of the two one-sided differences between sorted sets.
pub fn rf_sides(a: &[u32], b: &[u32]) -> (usize, usize) {
    let (mut i, mut j, mut common) = (0, 0, 0);
    while i < a.len() && j < b.len() {
        let (x, y) = (a[i], b[j]);
        i += usize::from(x <= y);
        j += usize::from(y <= x);
        common += usize::from(x == y);
    }
    (a.len() - common, b.len() - common)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delphy_three_points() {
        let x = frechet(vec![0, 2 * 2 + 2 * 2, 4 * 4]);
        assert_eq!(x.variance, Some(4.0));
        assert_eq!(x.lag_pairs, [3, 2, 1]);
        assert_eq!(x.rho, [1., 0.5, -1.]);
        assert_eq!(x.cutoff, Some(2));
        assert_eq!(x.act, Some(2.));
        assert_eq!(x.ess, Some(1.5));
    }
    #[test]
    fn degenerate_and_short() {
        for n in [0, 1, 2, 10] {
            let x = frechet(vec![0; n]);
            assert!(x.reason.is_some() && x.ess.is_none());
        }
        let x = frechet(vec![0, 16]);
        assert_eq!(x.ess, Some(2.));
        assert!(x.reason.is_some());
    }
    #[test]
    fn all_small_set_pairs() {
        let sets: Vec<Vec<_>> = (0..128)
            .map(|m| (0..7).filter(|x| m & (1 << x) != 0).collect())
            .collect();
        for a in &sets {
            for b in &sets {
                let left = a.iter().filter(|x| !b.contains(x)).count();
                let right = b.iter().filter(|x| !a.contains(x)).count();
                assert_eq!(rf_sides(a, b), (left, right));
            }
        }
    }
}
