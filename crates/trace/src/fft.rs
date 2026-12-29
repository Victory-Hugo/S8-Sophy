//! Linear autocorrelation by a zero-padded DFT. Inputs are centred per chain.
use rustfft::{FftPlanner, num_complex::Complex};

pub(crate) fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

pub(crate) fn pooled_covariance(x: &[f64], n: usize) -> Vec<f64> {
    let size = (2 * n).next_power_of_two();
    let mut planner = FftPlanner::new();
    let forward = planner.plan_fft_forward(size);
    let inverse = planner.plan_fft_inverse(size);
    let mut work = vec![Complex::default(); size];
    let mut powers = vec![0.; size];
    for chain in x.chunks_exact(n) {
        for (z, &v) in work.iter_mut().zip(chain) {
            *z = Complex::new(v, 0.);
        }
        work[n..].fill(Complex::default());
        forward.process(&mut work);
        for (p, v) in powers.iter_mut().zip(&work) {
            *p += v.norm_sqr();
        }
    }
    for (v, p) in work.iter_mut().zip(powers) {
        *v = Complex::new(p, 0.)
    }
    inverse.process(&mut work);
    work[..n].iter().map(|z| z.re / size as f64).collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn linear_not_circular() {
        for n in [7, 13, 127, 256, 511] {
            let data: Vec<_> = (0..n * 3).map(|i| (0.07 * i as f64).cos()).collect();
            for (lag, approx) in super::pooled_covariance(&data, n).iter().enumerate() {
                let exact: f64 = data.chunks_exact(n).map(|x| super::dot(x, &x[lag..])).sum();
                assert!((approx - exact).abs() < 1e-10, "lag {lag} n {n}");
            }
        }
    }
}
