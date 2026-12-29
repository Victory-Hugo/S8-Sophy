//! Independent deterministic checks of selection, order statistics and
//! traditional autocorrelation. Each failure reports the original case index.
use anyhow::Result;
use serde_json::Value;
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{fmt::Write as _, fs::write};

struct Seed(u64);
impl Seed {
    fn pick(&mut self, n: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 as usize % n
    }
}

fn analyze(r: &Request) -> Result<Value> {
    let mut result = vec![];
    sophy_trace::run(r, &Context::default(), &mut result)?;
    Ok(serde_json::from_slice(&result)?)
}

#[test]
fn selection_and_column_projection_properties_1024() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("generated.log");
    let mut rng = Seed(20261229);
    for case in 0..1024 {
        let n = 16 + rng.pick(32);
        let step = 1 + rng.pick(1000);
        let start = rng.pick(5000);
        let burn = rng.pick(n / 2);
        let thin = 1 + rng.pick(4);
        let reverse = rng.pick(2) == 0;
        let mut lines = String::from(if reverse {
            "state\tlevel\tvalue\tbin\n"
        } else {
            "state\tvalue\tbin\tlevel\n"
        });
        let mut accepted = vec![];
        for i in 0..n {
            let v = if i == burn { 6 } else { rng.pick(13) };
            let label = if i == burn {
                "dark blue"
            } else {
                ["dark blue", "pink", "001"][rng.pick(3)]
            };
            let bin = rng.pick(4);
            let state = start + step * i;
            if reverse {
                writeln!(lines, "{state}\t{label}\t{v}.5\t{bin}")?;
            } else {
                writeln!(lines, "{state}\t{v}.5\t{bin}\t{label}")?;
            }
            if i >= burn
                && (i - burn).is_multiple_of(thin)
                && label != "pink"
                && (2..=10).contains(&v)
            {
                accepted.push((state, v as f64 + 0.5));
            }
        }
        write(&log, lines)?;
        let mut request = Request {
            action: Action::Trace,
            inputs: vec![log.clone()],
            columns: vec!["value".into(), "level".into(), "bin".into()],
            burnin: Some(if rng.pick(2) == 0 {
                Burnin::Samples(burn)
            } else {
                Burnin::States((start + step * burn) as i128)
            }),
            thin,
            threads: 1,
            ..Request::default()
        };
        request
            .options
            .insert("filter".into(), "value=2..11;level=dark blue|001".into());
        request
            .options
            .insert("types".into(), "level=categorical".into());
        request.options.insert("preview-width".into(), "32".into());
        request.options.insert("panel".into(), "estimates".into());
        let full = analyze(&request)?;
        assert_eq!(full[0]["count"], accepted.len(), "case {case}");
        assert_eq!(full[0]["first_state"], accepted[0].0, "case {case}");
        assert_eq!(
            full[0]["last_state"],
            accepted.last().unwrap().0,
            "case {case}"
        );
        let mean = accepted.iter().map(|x| x.1).sum::<f64>() / accepted.len() as f64;
        assert!(
            (full[0]["mean"].as_f64().unwrap() - mean).abs() < 1e-12,
            "case {case}"
        );
        request
            .options
            .insert("column-batch".into(), (1 + rng.pick(2)).to_string());
        if case % 16 == 0 {
            request.threads = 2;
        }
        assert_eq!(analyze(&request)?, full, "case {case}");
    }
    Ok(())
}

#[test]
fn intervals_and_positive_pairs_properties_1024() -> Result<()> {
    let mut rng = Seed(0x2026_1229);
    for case in 0..1024 {
        let n = 5 + rng.pick(45);
        let mut x: Vec<_> = (0..n).map(|_| rng.pick(16) as f64).collect();
        x[0] = 0.;
        x[1] = 21.;
        let mut sorted = x.clone();
        sorted.sort_by(f64::total_cmp);
        let avg = x.iter().sum::<f64>() / n as f64;
        let covariance = |k: usize| {
            let mut total = 0.;
            for i in 0..n - k {
                total += (x[i] - avg) * (x[i + k] - avg);
            }
            total / (n - k) as f64
        };
        let mut integral = covariance(0);
        let mut cutoff = None;
        for lag in (2..n).step_by(2) {
            let pair = covariance(lag - 1) + covariance(lag);
            if pair <= 0. {
                cutoff = Some(lag);
                break;
            }
            integral += 2. * pair;
        }
        let step = (1 + rng.pick(10000)) as f64;
        let result = sophy_trace::summarize(&x, step, Compat::Sophy)?;
        assert_eq!(result.cutoff, cutoff, "case {case}");
        assert!(
            (result.mcse.unwrap() - (integral / n as f64).sqrt()).abs() < 1e-12,
            "case {case}"
        );
        assert!(
            (result.act.unwrap() / step - integral / covariance(0)).abs() < 1e-11,
            "case {case}"
        );
        assert!(
            (result.ess.unwrap() - n as f64 * covariance(0) / integral).abs() < 1e-10,
            "case {case}"
        );
        for (required, actual) in [
            (n.div_ceil(2), result.hpd50),
            ((95 * n).div_ceil(100), result.hpd95),
        ] {
            let mut reference = [sorted[0], sorted[n - 1]];
            let mut width = f64::INFINITY;
            for i in 0..n {
                for j in i..n {
                    if j + 1 - i >= required && sorted[j] - sorted[i] < width {
                        width = sorted[j] - sorted[i];
                        reference = [sorted[i], sorted[j]];
                    }
                }
            }
            assert_eq!(actual, reference, "case {case}");
        }
        x.reverse();
        let reversed = sophy_trace::summarize(&x, step, Compat::Sophy)?;
        assert_eq!(reversed.hpd50, result.hpd50);
        assert_eq!(reversed.hpd95, result.hpd95);
        assert_eq!(reversed.median, result.median);
    }
    Ok(())
}
