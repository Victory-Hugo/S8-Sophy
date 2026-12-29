//! Gaussian KDE and explicit frequency-bin coordinates. The Tracer drawing
//! grid and the underlying FFT grid have different resolutions and origins.
use crate::stats::{quantile, stable_mean};
use anyhow::{Result, ensure};
use rustfft::{FftPlanner, num_complex::Complex};
use sophy_model::{Compat, Request};

#[derive(Debug)]
pub(super) struct Curve {
    pub points: Vec<[f64; 2]>,
    pub counts: Vec<usize>,
    pub width: f64,
    pub bandwidth: Option<f64>,
    pub relative: bool,
}

#[derive(Clone, Copy)]
struct Ticks {
    first: f64,
    width: f64,
    count: usize,
    major: usize,
}

fn ticks(lo: f64, hi: f64, requested: usize) -> Result<Ticks> {
    let range = hi - lo;
    let mut decade = 10f64.powf((range.ln() / std::f64::consts::LN_10).floor());
    ensure!(
        range.is_finite() && decade.is_finite() && decade > 0.,
        "density range exceeds floating-point resolution"
    );
    let mut first = (lo / decade).floor() * decade;
    let mut last = (hi / decade).ceil() * decade;
    let span = last - first;
    ensure!(span.is_finite() && span > 0., "unresolvable density range");
    let (step, divisor) = 'scale: loop {
        for d in [1, 2, 4, 5] {
            let step = decade / d as f64;
            if (span / step) as usize >= requested {
                break 'scale (step, d);
            }
        }
        decade /= 10.;
    };
    let mut major = ((span / step) as usize).saturating_add(1);
    ensure!(
        first + step > first && last - step < last,
        "increment below trace precision"
    );
    let tolerance = range * 1e-10;
    while first + step - tolerance < lo && major > 0 {
        first += step;
        major -= 1
    }
    while last - step + tolerance > hi && major > 0 {
        last -= step;
        major -= 1
    }
    let width = step / if divisor == 4 { 5. } else { 4. };
    ensure!(
        width > 0. && first + width > first && last - width < last,
        "density bin width below trace precision"
    );
    let count = ((last - first) / width) as usize + 2;
    Ok(Ticks {
        first,
        width,
        count,
        major,
    })
}

fn tracer_grid(lo: f64, hi: f64, target: usize) -> Result<Ticks> {
    let mut major = ticks(lo, hi, 5)?.major;
    // The v1.7.2 JAR does not cap the requested bins at the draw count.
    loop {
        let grid = ticks(lo, hi, major)?;
        if grid.count >= target || major >= 1000 {
            return Ok(grid);
        }
        major += 1;
    }
}
fn range(v: &[f64]) -> Result<(f64, f64)> {
    ensure!(!v.is_empty(), "density needs finite samples");
    let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
    let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    if lo == hi {
        let half = if lo == 0. { 1. } else { lo.abs() / 10. };
        Ok((lo - half, hi + half))
    } else {
        Ok((lo, hi))
    }
}
fn normalize(points: &mut [[f64; 2]], peak: f64) {
    let max = points.iter().map(|p| p[1]).fold(0., f64::max);
    if max > 0. {
        for p in points {
            p[1] *= peak / max;
        }
    }
}

pub(super) fn histogram(v: &[f64], r: &Request, default: usize, budget: u64) -> Result<Curve> {
    let (lo, hi) = range(v)?;
    let count = r
        .opt("bins")
        .map(str::parse::<usize>)
        .transpose()?
        .unwrap_or(default);
    ensure!(
        (1..=100000).contains(&count),
        "histogram bins must be in 1..100000"
    );
    let tracer = r.compat == Compat::Tracer;
    let grid = if tracer {
        tracer_grid(lo, hi, count)?
    } else {
        Ticks {
            first: lo,
            width: (hi - lo) / count as f64,
            count,
            major: 0,
        }
    };
    let Ticks {
        first,
        width,
        count,
        ..
    } = grid;
    ensure!(
        width.is_finite() && width > 0. && first + width > first,
        "invalid histogram width"
    );
    ensure!(
        (count + 2) as u128 * (size_of::<crate::panel::Datum>() + 32) as u128 <= budget as u128,
        "histogram data exceeds memory limit"
    );
    let mut counts = vec![0; count + 2];
    for x in v {
        let index = ((x - first) / width).floor() as usize;
        counts[1 + index.min(count - 1)] += 1;
    }
    let mut points = Vec::with_capacity(count + 2);
    let mut left = first - width;
    for &k in &counts {
        points.push([left + width / 2., k as f64 / width / v.len() as f64]);
        left += width;
    }
    let relative = r.flag("relative");
    if relative {
        normalize(&mut points, 1.);
    }
    Ok(Curve {
        points,
        counts,
        width,
        bandwidth: None,
        relative,
    })
}

fn bandwidth(r: &Request, v: &[f64]) -> Result<f64> {
    if let Some(option) = r.opt("bandwidth") {
        let number = option.parse::<f64>()?;
        ensure!(
            number.is_finite() && number > 0.,
            "bandwidth must be positive"
        );
        return Ok(number);
    }
    let mut s = v.to_vec();
    s.sort_unstable_by(f64::total_cmp);
    let q = |p| {
        quantile(
            &s,
            p,
            if r.compat == Compat::Tracer {
                Compat::Tracer
            } else {
                Compat::Sophy
            },
        )
    };
    let iqr = (q(0.75) - q(0.25)) / 1.34;
    let mean = if r.compat == Compat::Tracer {
        v.iter().sum::<f64>() / v.len() as f64
    } else {
        stable_mean(v)
    };
    let sd =
        (v.iter().map(|x| (x - mean).powi(2)).sum::<f64>() / (v.len() - 1).max(1) as f64).sqrt();
    let scale = if iqr > 0. { sd.min(iqr) } else { sd };
    let h = 1.06 * scale * (s.len() as f64).powf(-0.2);
    ensure!(
        h.is_finite() && h > 0.,
        "constant density requires explicit --bandwidth"
    );
    Ok(h)
}

struct Kernel {
    x: Vec<f64>,
    y: Vec<f64>,
}
impl Kernel {
    fn new(v: &[f64], h: f64, n: usize, tracer: bool) -> Result<Self> {
        let low = (v.iter().copied().fold(f64::INFINITY, f64::min) - 3. * h) - 4. * h;
        let high = (v.iter().copied().fold(f64::NEG_INFINITY, f64::max) + 3. * h) + 4. * h;
        let step = (high - low) / (n - 1) as f64;
        ensure!(
            step.is_finite() && step > 0. && low + step > low && high - step < high,
            "KDE bandwidth or grid exceeds numerical resolution"
        );
        let mut x = Vec::with_capacity(n);
        let mut cursor = low;
        for _ in 0..n {
            x.push(cursor);
            cursor += step;
        }
        let mut mass = vec![Complex::<f64>::default(); 2 * n];
        let unit = 1. / v.len() as f64;
        for &value in v {
            let p = (value - low) / step;
            let i = p.floor() as usize;
            let w = p - i as f64;
            mass[i].re += (1. - w) * unit;
            mass[i + 1].re += w * unit;
        }
        let mut kernel = vec![Complex::<f64>::default(); 2 * n];
        let dx = if tracer {
            2. * (high - low) / (2 * n - 1) as f64
        } else {
            step
        };
        let normal = 1. / ((2. * std::f64::consts::PI).sqrt() * h);
        let mut at = 0.;
        for i in 0..=n {
            kernel[i].re = normal * (-0.5 * (at / h).powi(2)).exp();
            if i > 0 {
                kernel[2 * n - i] = kernel[i]
            }
            at += dx;
        }
        let mut plans = FftPlanner::new();
        let forward = plans.plan_fft_forward(2 * n);
        forward.process(&mut kernel);
        forward.process(&mut mass);
        for (z, k) in mass.iter_mut().zip(kernel) {
            *z *= k.conj();
        }
        plans.plan_fft_inverse(2 * n).process(&mut mass);
        let y = mass
            .iter()
            .take(n)
            .map(|z| (z.re / (2 * n) as f64).max(0.))
            .collect();
        Ok(Self { x, y })
    }
    fn pdf(&self, at: f64) -> f64 {
        if at < self.x[0] || at > self.x[self.x.len() - 1] {
            return 0.;
        }
        let j = self.x.partition_point(|&x| x < at);
        if j == 0 {
            return self.y[0];
        }
        let i = j - 1;
        self.y[i] + (self.y[j] - self.y[i]) * ((at - self.x[i]) / (self.x[j] - self.x[i]))
    }
}

pub(super) fn gaussian(v: &[f64], r: &Request, violin: bool, budget: u64) -> Result<Curve> {
    let (lo, hi) = range(v)?;
    let h = bandwidth(r, v)?;
    let tracer = r.compat == Compat::Tracer;
    let n = r.opt("density-grid").unwrap_or("512").parse::<usize>()?;
    ensure!(
        n.is_power_of_two() && (64..=65536).contains(&n),
        "density-grid must be a power of two in 64..65536"
    );
    let point_size = (size_of::<crate::panel::Datum>() + 32) * if violin { 2 } else { 1 };
    let cap = usize::try_from(budget.saturating_sub((n * 16) as u64) / point_size as u64)
        .unwrap_or(usize::MAX);
    ensure!(
        (n * 192) as u64 <= budget && (tracer || n <= cap),
        "density workspace exceeds memory limit"
    );
    let kernel = Kernel::new(v, h, n, tracer)?;
    let (mut points, width) = if tracer {
        let Ticks {
            first,
            width,
            count,
            ..
        } = tracer_grid(lo, hi, 5000)?;
        let mut x = first - width / 2.;
        let mut extra = 0;
        while x > 0. && kernel.pdf(x) > 1e-5 {
            ensure!(
                extra < cap && x - width < x,
                "KDE tail exceeds memory or precision limit"
            );
            x -= width;
            extra += 1;
        }
        let mut pts = vec![[if lo >= 0. { x.max(0.) } else { x }, 0.]];
        x += width;
        while pts.len() <= count + extra || kernel.pdf(x) > 1e-5 {
            ensure!(
                pts.len() + 1 < cap && x + width > x,
                "KDE plot exceeds memory or precision limit"
            );
            pts.push([x, kernel.pdf(x)]);
            x += width;
        }
        pts.push([x, 0.]);
        (pts, width)
    } else {
        let width = kernel.x[1] - kernel.x[0];
        let area = kernel
            .y
            .windows(2)
            .map(|w| (w[0] + w[1]) * 0.5 * width)
            .sum::<f64>();
        ensure!(area > 0. && area.is_finite(), "KDE normalization failed");
        (
            kernel
                .x
                .into_iter()
                .zip(kernel.y)
                .map(|(x, y)| [x, y / area])
                .collect(),
            width,
        )
    };
    if violin {
        normalize(&mut points, 0.4);
        let len = points.len();
        points.reserve(len);
        for i in (0..len).rev() {
            let [x, y] = points[i];
            points.push([x, -y]);
        }
    } else if r.flag("relative") {
        normalize(&mut points, 1.);
    }
    Ok(Curve {
        points,
        counts: vec![],
        width,
        bandwidth: Some(h),
        relative: r.flag("relative") || violin,
    })
}
