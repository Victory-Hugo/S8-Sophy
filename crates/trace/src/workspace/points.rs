//! State-space buckets preserve observation order even on a restarted axis.
use crate::data::Frame;
use anyhow::Result;
use sophy_model::Context;

#[derive(Default)]
pub(super) struct Axis {
    pub lo: i128,
    pub hi: i128,
    pub restarts: usize,
    pub gaps: usize,
    pub interrupted: bool,
}

impl Axis {
    /// Reproduce the log decoder's interval rules before thinning. A rollback
    /// inside a discarded stride must still disconnect the next retained point.
    pub fn prepare(f: &mut Frame, thin: usize, ctx: &Context) -> Result<Self> {
        let mut axis = Self {
            lo: f.raw_first.min(f.raw_last),
            hi: f.raw_first.max(f.raw_last),
            ..Self::default()
        };
        let mut step = None;
        let mut next = 0;
        let mut broken = false;
        if !f.original_states.is_empty()
            || f.rows() > 1 && f.indices[f.start..].windows(2).any(|w| w[1] - w[0] != thin)
        {
            f.breaks.resize(f.states.len(), false);
        }
        for (raw, &state) in f.original_states.iter().enumerate() {
            if raw.is_multiple_of(8192) {
                ctx.check()?;
            }
            axis.lo = axis.lo.min(state);
            axis.hi = axis.hi.max(state);
            if raw > 0 {
                let previous = f.original_states[raw - 1];
                let delta = state.abs_diff(previous);
                if state <= previous {
                    axis.restarts += 1;
                    step = None;
                    broken = true;
                } else if !f.delphy && step.is_some_and(|s| s != delta) {
                    axis.gaps += 1;
                    step = None;
                    broken = true;
                } else {
                    step = Some(delta);
                }
            }
            if f.indices.get(next) == Some(&raw) {
                f.breaks[next] = broken && next > 0;
                broken = false;
                next += 1;
            }
        }
        // Filters can remove complete strides. Burn-in is never filtered.
        for i in f.start + 1..f.indices.len() {
            if f.indices[i] - f.indices[i - 1] != thin {
                if !f.breaks[i] {
                    axis.gaps += 1;
                }
                f.breaks[i] = true;
            }
            axis.interrupted |= f.breaks.get(i).copied().unwrap_or_default();
        }
        Ok(axis)
    }
}

pub(super) type Segments = Vec<Vec<(String, f64)>>;

#[derive(Clone, Copy)]
struct Point {
    i: usize,
    run: usize,
    y: f64,
}

/// Exact floor(distance * width / span), saturating at the last pixel.
/// The rare 128-bit product overflow path compares integer bucket boundaries.
fn bucket(distance: u128, span: u128, width: usize) -> usize {
    if span == 0 {
        return 0;
    }
    let w = width as u128;
    if let Some(product) = distance.checked_mul(w) {
        return (product / span).min(w - 1) as usize;
    }
    let mut lo = 0;
    let mut hi = w;
    while hi - lo > 1 {
        let m = (lo + hi) / 2;
        let cutoff = (span / w) * m + (span % w * m).div_ceil(w);
        if distance >= cutoff {
            lo = m;
        } else {
            hi = m;
        }
    }
    lo as usize
}

#[derive(Default)]
pub(super) struct Plot {
    pub burnin: Segments,
    pub retained: Segments,
    pub missing_runs: usize,
}

impl Plot {
    pub fn select(f: &Frame, lo: i128, hi: i128, width: usize, ctx: &Context) -> Result<Self> {
        let mut plot = Self::default();
        let span = hi.abs_diff(lo);
        let mut run = 0;
        let mut missing = false;
        for (section, output) in [
            (0..f.start, &mut plot.burnin),
            (f.start..f.states.len(), &mut plot.retained),
        ] {
            let mut pixels = vec![None; width];
            for i in section {
                if i.is_multiple_of(8192) {
                    ctx.check()?;
                }
                let y = f.columns[0].data[i];
                if !y.is_finite() {
                    if !missing {
                        plot.missing_runs += 1;
                        missing = true;
                    }
                    continue;
                }
                if missing || f.breaks.get(i).copied().unwrap_or_default() {
                    run += 1;
                }
                missing = false;
                if !(lo..=hi).contains(&f.states[i]) {
                    run += 1;
                    continue;
                }
                let p = Point { i, run, y };
                let x = bucket(f.states[i].abs_diff(lo), span, width);
                let [_, low, high, last] = pixels[x].get_or_insert([p; 4]);
                if y < low.y {
                    *low = p;
                }
                if y > high.y {
                    *high = p;
                }
                *last = p;
            }
            let mut selected: Vec<_> = pixels.into_iter().flatten().flatten().collect();
            selected.sort_unstable_by_key(|v| v.i);
            selected.dedup_by_key(|v| v.i);
            let mut prev = None;
            for p in selected {
                if prev != Some(p.run) {
                    output.push(vec![]);
                }
                output
                    .last_mut()
                    .unwrap()
                    .push((f.states[p.i].to_string(), p.y));
                prev = Some(p.run);
            }
        }
        Ok(plot)
    }
}

#[cfg(test)]
mod tests {
    use super::bucket;

    #[test]
    fn state_buckets_do_not_round_across_pixel_boundaries() {
        let span = u128::MAX;
        assert_eq!(bucket(span / 2, span, 2048), 1023);
        assert_eq!(bucket(span / 2 + 1, span, 2048), 1024);
        assert_eq!(bucket(span, span, 2048), 2047);
        assert_eq!(bucket(0, 0, 2048), 0);
    }
}
