//! Exact order statistics and density contours. Only the contour grid is
//! discretized; the HPD endpoints always come from individual observations.
use anyhow::{Result, ensure};
use std::f64::consts::TAU;

pub(crate) struct Distribution<'a> {
    pub mean: f64,
    pub median: f64,
    pub min: f64,
    pub max: f64,
    pub sorted: &'a [f64],
}
impl<'a> Distribution<'a> {
    pub fn sort(x: &'a mut [f64]) -> Result<Self> {
        let n = x.len();
        ensure!(n > 0, "cannot summarize an empty distribution");
        let sum = x.iter().sum::<f64>();
        let mean = if sum.is_finite() {
            sum / n as f64
        } else {
            x.iter().map(|v| v / n as f64).sum()
        };
        ensure!(mean.is_finite(), "non-finite tree attribute mean");
        x.sort_unstable_by(f64::total_cmp);
        let median = x[(n - 1) / 2].midpoint(x[n / 2]);
        Ok(Self {
            mean,
            median,
            min: x[0],
            max: x[n - 1],
            sorted: x,
        })
    }
    pub fn hpd(&self, p: f64) -> [f64; 2] {
        let x = self.sorted;
        let len = ((p * x.len() as f64).round() as usize).clamp(1, x.len());
        let mut best = [x[0], x[len - 1]];
        let mut width = best[1] - best[0];
        for (left, right) in x.iter().zip(&x[len - 1..]).skip(1) {
            if right - left < width {
                best = [*left, *right];
                width = right - left;
            }
        }
        best
    }

    fn bandwidth(&self, interpolate: bool) -> f64 {
        let x = self.sorted;
        let n = x.len();
        let quantile = |p: f64| {
            if interpolate {
                let pos = (n - 1) as f64 * p;
                let i = pos as usize;
                let t = pos - i as f64;
                x[i] * (1. - t) + x[pos.ceil() as usize] * t
            } else {
                x[(n as f64 * p).ceil() as usize - 1]
            }
        };
        let scale = (quantile(0.75) - quantile(0.25)) / 1.34;
        let sd =
            (x.iter().map(|v| (v - self.mean).powi(2)).sum::<f64>() / (n - 1).max(1) as f64).sqrt();
        1.06 * sd.min(scale) * (n as f64).powf(-0.2)
    }

    /// Evaluate the binned normal kernel on BEAST X's 512-point mass grid.
    /// A direct dot product at each requested neighbor is algebraically
    /// equivalent to the zero-padded convolution, without an FFT dependency.
    pub fn height_kde(&self, steps: usize) -> Result<Vec<[f64; 2]>> {
        let h = self.bandwidth(false);
        ensure!(
            h.is_finite() && h > 0.,
            "height KDE has zero bandwidth (constant quartiles)"
        );
        const N: usize = 512;
        let low = (self.min - 3. * h) - 4. * h;
        let high = (self.max + 3. * h) + 4. * h;
        let dx = (high - low) / (N - 1) as f64;
        let dk = 2. * (high - low) / (2 * N - 1) as f64;
        let mut x = [0.; N];
        let mut kernel = [0.; N];
        let mut mass = [0.; N];
        let mut q = 0.;
        let mut p = low;
        for i in 0..N {
            x[i] = p;
            kernel[i] = (-0.5 * q * q / (h * h)).exp() / (TAU.sqrt() * h);
            q += dk;
            p += dx;
        }
        let weight = 1. / self.sorted.len() as f64;
        for v in self.sorted {
            let pos = (v - low) / dx;
            let i = pos as usize;
            ensure!(i < N, "invalid KDE grid (data range underflow)");
            let t = pos - i as f64;
            mass[i] += (1. - t) * weight;
            if i + 1 < N {
                mass[i + 1] += t * weight;
            }
        }
        let mut density = [f64::NAN; N];
        let mut pdf = |i: usize| {
            if density[i].is_nan() {
                density[i] = mass
                    .iter()
                    .enumerate()
                    .map(|(j, a)| kernel[i.abs_diff(j)] * a)
                    .sum();
            }
            density[i]
        };
        let mut curve = Vec::with_capacity(steps + 1);
        let step = (self.max - self.min) / steps as f64;
        let mut p = self.min;
        for _ in 0..=steps {
            let j = x.partition_point(|v| *v <= p).clamp(1, N - 1);
            let i = j - 1;
            let t = (p - x[i]) / (x[j] - x[i]);
            curve.push([p, pdf(i) + (pdf(j) - pdf(i)) * t]);
            p += step;
        }
        Ok(curve)
    }
}

const SIDE: usize = 50;
type Point = [f64; 2];
pub(crate) struct Grid {
    origin: Point,
    step: Point,
    density: Vec<f64>,
    sorted: Vec<f64>,
}
impl Grid {
    pub fn new(x: &[f64], y: &[f64]) -> Result<Self> {
        ensure!(
            x.len() == y.len() && x.len() > 1,
            "bivariate observations must be paired"
        );
        fn axis(values: &[f64]) -> Result<(f64, f64, f64)> {
            let mut v = values.to_vec();
            let d = Distribution::sort(&mut v)?;
            let h = d.bandwidth(true);
            ensure!(
                h.is_finite() && h > 0.,
                "bivariate HPD has zero bandwidth (constant quartiles)"
            );
            let margin = 0.1 * (d.max - d.min);
            let (start, stop) = (d.min - margin, d.max + margin);
            Ok((start, (stop - start) / (SIDE - 1) as f64, h))
        }
        let (x0, dx, hx) = axis(x)?;
        let (y0, dy, hy) = axis(y)?;
        let mut density = vec![0.; SIDE * SIDE];
        let weights = |v: f64, mut a: f64, step: f64, h: f64| {
            let mut w = [0.; SIDE];
            for z in &mut w {
                *z = (-0.5 * ((v - a) / h).powi(2)).exp() / TAU.sqrt();
                a += step;
            }
            w
        };
        for (&u, &v) in x.iter().zip(y) {
            let wx = weights(u, x0, dx, hx);
            let wy = weights(v, y0, dy, hy);
            for (row, a) in density.as_chunks_mut::<SIDE>().0.iter_mut().zip(wx) {
                for (z, b) in row.iter_mut().zip(wy) {
                    *z += a * b;
                }
            }
        }
        let scale = x.len() as f64 * hx * hy;
        for d in &mut density {
            *d /= scale;
        }
        let mut sorted = density.clone();
        sorted.sort_unstable_by(f64::total_cmp);
        Ok(Self {
            origin: [x0, y0],
            step: [(x0 + dx) - x0, (y0 + dy) - y0],
            density,
            sorted,
        })
    }
    fn level(&self, mass: f64) -> Result<f64> {
        let tail = 1. - mass;
        let area = self.step[0] * self.step[1];
        let mut cumulative = self.sorted[0] * area;
        ensure!(tail >= cumulative, "HPD mass exceeds finite density grid");
        for pair in self.sorted.windows(2) {
            let next = cumulative + pair[1] * area;
            if next > tail {
                return Ok(pair[1] - (next - tail) / (next - cumulative) * (pair[1] - pair[0]));
            }
            cumulative = next;
        }
        anyhow::bail!("cannot identify HPD level on the finite density grid")
    }
    /// Edges receive global indices, so contours meet exactly without
    /// rounding or hashing the coordinates. Each crossed edge has degree
    /// one (boundary) or two (interior). Walk open components first.
    pub fn paths(&self, mass: f64, legacy: bool) -> Result<Vec<Vec<Point>>> {
        let precision = |x: f64| if legacy { x as f32 as f64 } else { x };
        let level = precision(self.level(mass)?);
        let mut points = vec![None; 2 * SIDE * SIDE];
        let mut neighbors = vec![Vec::<usize>::new(); 2 * SIDE * SIDE];
        let idx = |i: usize, j: usize| i * SIDE + j;
        for i in 0..SIDE {
            for j in 0..SIDE {
                let k = idx(i, j);
                for (direction, next) in [(0, k + SIDE), (1, k + 1)] {
                    if (direction == 0 && i + 1 == SIDE) || (direction == 1 && j + 1 == SIDE) {
                        continue;
                    }
                    let a = precision(self.density[k]);
                    let b = precision(self.density[next]);
                    if (a < level) == (b < level) {
                        continue;
                    }
                    let mut coord = [i as f64, j as f64];
                    coord[direction] += (level - a) / (b - a);
                    points[2 * k + direction] = Some(coord);
                }
            }
        }
        for i in 0..SIDE - 1 {
            for j in 0..SIDE - 1 {
                let k = idx(i, j);
                let edges = [2 * k, 2 * (k + SIDE) + 1, 2 * (k + 1), 2 * k + 1];
                let mut crossed = [0usize; 4];
                let mut count = 0;
                for e in edges {
                    if points[e].is_some() {
                        crossed[count] = e;
                        count += 1;
                    }
                }
                let mut link = |a: usize, b: usize| {
                    neighbors[a].push(b);
                    neighbors[b].push(a);
                };
                let [bottom, right, top, left] = crossed;
                if count == 2 {
                    link(bottom, right);
                } else if count == 4 {
                    if points[top].unwrap()[0] < points[bottom].unwrap()[0] {
                        link(top, left);
                        link(bottom, right);
                    } else {
                        link(top, right);
                        link(bottom, left);
                    }
                }
            }
        }
        let mut paths = vec![];
        let mut seen = vec![false; points.len()];
        for degree in [1, 2] {
            for start in 0..points.len() {
                if seen[start] || neighbors[start].len() != degree {
                    continue;
                }
                let mut path = vec![];
                let mut k = start;
                loop {
                    seen[k] = true;
                    let p = points[k].context("disconnected contour edge")?;
                    path.push([
                        self.origin[0] + self.step[0] * p[0],
                        self.origin[1] + self.step[1] * p[1],
                    ]);
                    if let Some(&next) = neighbors[k].iter().find(|&&v| !seen[v]) {
                        k = next;
                    } else {
                        break;
                    }
                }
                if degree == 2 {
                    path.push(path[0]);
                }
                paths.push(path);
            }
        }
        Ok(paths)
    }
}
use anyhow::Context as _;

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn order_median_and_first_equal_window() {
        let mut values = [4., 3., 2., 1.];
        let d = Distribution::sort(&mut values).unwrap();
        assert_eq!(d.median, 2.5);
        assert_eq!(d.hpd(0.5), [1., 2.]);
        assert_eq!(d.hpd(0.95), [1., 4.]);
        let kde = d.height_kde(100).unwrap();
        assert_eq!(kde.len(), 101);
        assert!((kde[0][1] - kde[100][1]).abs() < 1e-12);
    }
    #[test]
    fn two_modes() {
        let x: Vec<_> = (0..400)
            .map(|i| (i % 2) as f64 * 6. + (i as f64).sin())
            .collect();
        let y: Vec<_> = (0..400)
            .map(|i| (i % 2) as f64 * 6. + (i as f64 * 3.).cos())
            .collect();
        let paths = Grid::new(&x, &y).unwrap().paths(0.5, true).unwrap();
        assert_eq!(paths.len(), 2);
        for p in paths {
            assert_eq!(p.first(), p.last());
        }
    }
}
