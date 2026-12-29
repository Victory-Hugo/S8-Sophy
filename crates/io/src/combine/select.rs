use super::options::Options;
use anyhow::{Context as _, Result, ensure};
use serde::Serialize;
use sophy_model::{Burnin, Compat};
use std::io::Write;

#[derive(Debug, Default)]
pub(super) struct OutputClock {
    pub total: usize,
    last: Option<i128>,
    x_step: Option<i128>,
    fx_interval: Option<i128>,
    fx_period: Option<i128>,
    observed_step: Option<i128>,
}
#[derive(Debug, Serialize)]
pub(super) struct Report {
    pub chain: usize,
    pub burnin: Burnin,
    pub input: usize,
    pub burned: usize,
    pub thinned: usize,
    pub retained: usize,
    pub first_state: Option<i128>,
    pub last_state: Option<i128>,
    pub first_output: Option<i128>,
    pub last_output: Option<i128>,
    pub step: Option<i128>,
    pub segments: usize,
    pub interval_changes: usize,
    pub origin: Option<i128>,
    pub source_width: usize,
    pub width: usize,
    /// Output position -> zero-based source position. Includes the state
    /// column for logs and addresses label ordinals, not Translate codes.
    pub order: Vec<usize>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub delphy_columns: Vec<crate::delphy::Meaning>,
    pub warnings: Vec<String>,
}
pub(super) struct Selection<'a, 'b> {
    pub opt: &'a Options<'a>,
    across: &'b mut OutputClock,
    pub report: Report,
    drop_rows: usize,
    total: Option<usize>,
    prior_raw: Option<i128>,
    prior_kept: Option<i128>,
    first_candidate: Option<i128>,
    prior_candidate: Option<i128>,
    mapping: Option<&'b mut dyn Write>,
}
#[derive(Clone, Copy)]
pub(super) struct Position {
    pub index: usize,
    pub state: i128,
    pub offset: u64,
    pub segment: usize,
}

/// Consecutive matches of two integer grids are spaced by their least
/// common multiple, even when the requested period is not a multiple of the
/// input interval. Divide before multiplication to avoid false overflows.
fn kept_interval(raw: i128, period: Option<i128>, stride: usize) -> Result<i128> {
    let factor = if let Some(period) = period {
        let (mut a, mut b) = (raw, period);
        while b != 0 {
            (a, b) = (b, a % b);
        }
        period / a
    } else {
        stride as i128
    };
    raw.checked_mul(factor)
        .context("retained interval overflow")
}

impl<'a, 'b> Selection<'a, 'b> {
    pub fn new(
        opt: &'a Options<'a>,
        across: &'b mut OutputClock,
        chain: usize,
        total: Option<usize>,
        mapping: Option<&'b mut dyn Write>,
    ) -> Result<Self> {
        let burnin = opt.burn(chain);
        let drop_rows = match burnin {
            Burnin::Samples(k) => k,
            Burnin::States(_) | Burnin::Percent(0) => 0,
            Burnin::Percent(p) => {
                let n = total.context("missing input count for burn-in")?;
                if opt.r.compat == Compat::Beastx {
                    (n as f64 * (p as f64 / 100.)).round() as usize
                } else {
                    burnin.removed(n, false)
                }
            }
        };
        let report = Report {
            chain,
            burnin,
            input: 0,
            burned: 0,
            thinned: 0,
            retained: 0,
            first_state: None,
            last_state: None,
            first_output: None,
            last_output: None,
            step: None,
            segments: 1,
            interval_changes: 0,
            origin: None,
            source_width: 0,
            width: 0,
            order: vec![],
            delphy_columns: vec![],
            warnings: vec![],
        };
        Ok(Self {
            opt,
            across,
            report,
            drop_rows,
            total,
            prior_raw: None,
            prior_kept: None,
            prior_candidate: None,
            first_candidate: None,
            mapping,
        })
    }
    pub fn finish(mut self) -> Result<Report> {
        if let Some(total) = self.total {
            ensure!(total == self.report.input, "input changed between passes")
        }
        if self.report.interval_changes > 0 {
            self.report
                .warnings
                .push("variable raw intervals; samples are not equally spaced".into());
        }
        if self.report.retained == 0 {
            self.report.warnings.push("no samples retained".into());
        }
        Ok(self.report)
    }
    pub fn next(&mut self, p: Position) -> Result<Option<i128>> {
        let Position {
            state,
            index,
            segment,
            offset,
        } = p;
        let r = &mut self.report;
        let x = self.opt.r.compat == Compat::Beastx;
        let fx = self.opt.r.compat == Compat::Beast2;
        let across = &mut self.across;
        ensure!(index == r.input, "non-contiguous record index");
        if segment > r.segments {
            ensure!(
                self.opt.split,
                "restart or sampling interval changed at record {}, use --split-restarts with explicit renumbering",
                index + 1
            );
            r.segments = segment;
            self.prior_raw = None;
            self.prior_candidate = None;
            self.first_candidate = None;
            self.prior_kept = None;
        }
        if let Some(last) = self.prior_raw {
            let delta = state
                .checked_sub(last)
                .context("state difference overflow")?;
            ensure!(delta > 0, "unmarked state restart");
            if r.step.is_some_and(|v| v != delta) {
                r.interval_changes += 1
            }
            r.step = Some(delta);
            if let Some(step) = across.observed_step {
                if index == 1 && step != delta && self.opt.interval.is_none() && !self.opt.keep {
                    ensure!(
                        r.chain == 1,
                        "different source intervals, choose explicit renumbering"
                    );
                }
            } else {
                across.observed_step = Some(delta)
            }
        }
        self.prior_raw = Some(state);
        if x && state > 0 && across.x_step.is_none() {
            across.x_step = Some(state);
            ensure!(
                self.opt.resample.is_none_or(|p| p % state == 0),
                "X resampling interval must be a multiple of the first positive state ({state})"
            );
        }
        r.input += 1;
        let mut reason = "kept";
        if index < self.drop_rows || matches!(r.burnin,Burnin::States(threshold) if state<threshold)
        {
            r.burned += 1;
            reason = "burnin";
        } else {
            let n = index - r.burned;
            let first = *self.first_candidate.get_or_insert(state);
            let origin = self.opt.anchor.unwrap_or(if fx { 0 } else { first });
            r.origin.get_or_insert(origin);
            if fx
                && self.opt.interval.is_none()
                && across.fx_interval.is_none()
                && let Some(prev) = self.prior_candidate
            {
                let delta = state
                    .checked_sub(prev)
                    .context("state difference overflow")?;
                let step = if let Some(every) = self.opt.every {
                    let period = delta
                        .checked_mul(every as i128)
                        .context("FX interval overflow")?;
                    across.fx_period = Some(period);
                    period
                } else {
                    self.opt
                        .resample
                        .unwrap_or(kept_interval(delta, None, self.opt.r.thin)?)
                };
                across.fx_interval = Some(step);
            }
            self.prior_candidate = Some(state);
            let nth = if !fx {
                self.opt.every.unwrap_or(self.opt.r.thin)
            } else {
                self.opt.r.thin
            };
            let period = self.opt.resample.or(across.fx_period);
            let state_match =
                period.is_none_or(|period| state.rem_euclid(period) == origin.rem_euclid(period));
            if n < self.opt.thin_offset
                || !(n - self.opt.thin_offset).is_multiple_of(nth)
                || !state_match
                || self.opt.anchor.is_some_and(|v| state < v)
            {
                r.thinned += 1;
                reason = "thin";
            }
        }
        let mut emitted = None;
        if reason == "kept" {
            let original = self.opt.keep
                || self.opt.lossless
                || (self.opt.r.compat == Compat::Sophy
                    && self.opt.paths.len() == 1
                    && self.opt.interval.is_none());
            let output = if original {
                ensure!(
                    across.last.is_none_or(|last| state > last),
                    "preserved states overlap, choose --renumber"
                );
                state
            } else if let Some(last) = across.last {
                let delta = if let Some(v) = self.opt.interval {
                    v
                } else if fx {
                    across
                        .fx_interval
                        .or(self.opt.resample)
                        .or(across.observed_step)
                        .context("FX cannot infer a sample interval; use --renumber")?
                } else if let Some(prev) = self.prior_kept {
                    state
                        .checked_sub(prev)
                        .context("state difference overflow")?
                } else if x && self.opt.every.unwrap_or(self.opt.r.thin) == 1 {
                    self.opt
                        .resample
                        .or(across.x_step)
                        .context("X cannot infer a sample interval; use --renumber")?
                } else if let Some(raw) = across.observed_step {
                    kept_interval(
                        raw,
                        self.opt.resample,
                        self.opt.every.unwrap_or(self.opt.r.thin),
                    )?
                } else {
                    self.opt
                        .resample
                        .context("single-sample chains require --renumber")?
                };
                last.checked_add(delta).context("output state overflow")?
            } else {
                0
            };
            across.total += 1;
            across.last = Some(output);
            self.prior_kept = Some(state);
            r.retained += 1;
            r.first_state.get_or_insert(state);
            r.last_state = Some(state);
            r.first_output.get_or_insert(output);
            r.last_output = Some(output);
            emitted = Some(output);
        }
        if let Some(map) = self.mapping.as_mut()
            && (emitted.is_some() || self.opt.r.opt("audit").is_some())
        {
            match emitted {
                Some(out) => write!(
                    map,
                    "{}\t{}\t{index}\t{state}\t{out}",
                    across.total - 1,
                    r.chain
                )?,
                None => write!(map, "\t{}\t{index}\t{state}\t", r.chain)?,
            }
            writeln!(map, "\t{segment}\t{offset}\t{reason}")?;
        }
        Ok(emitted)
    }
}
