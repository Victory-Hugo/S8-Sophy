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
