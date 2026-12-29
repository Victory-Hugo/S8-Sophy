mod diagnostic;
mod fft;
mod stats;
use anyhow::{Context as _, Result, ensure};
pub use diagnostic::{Diagnostics, diagnostics};
use sophy_model::*;
pub use stats::{Lag, Marginal, Summary, bootstrap_indices, marginal, summarize};
use std::io::Write;
pub const SPECS: &[Spec] = &[];
pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    let mut out = vec![];
    for (i, p) in r.inputs.iter().enumerate() {
        let t = sophy_io::load(p, c)?;
        for (j, name) in t.names.iter().enumerate().skip(1) {
            if !r.columns.is_empty() && !r.columns.contains(name) {
                continue;
            }
            let mut x = vec![];
            for row in &t.rows {
                if r.keep(i + 1, row.index, t.rows.len(), row.state) {
                    let v = row.values[j]
                        .parse::<f64>()
                        .with_context(|| format!("non-numeric column {name}"))?;
                    ensure!(v.is_finite(), "nonfinite");
                    x.push(v);
                }
            }
            let n = x.len();
            ensure!(n > 0, "empty selection");
            x.sort_unstable_by(f64::total_cmp);
            let fx = r.compat == Compat::Beast2;
            let median = x[if fx { n / 2 } else { (n - 1) / 2 }];
            let width = if fx {
                95 * (n - 1) / 100 + 1
            } else {
                (95 * n + 50) / 100
            };
            let window = x
                .windows(width)
                .min_by(|a, b| (a[width - 1] - a[0]).total_cmp(&(b[width - 1] - b[0])))
                .unwrap();
            let interval = [window[0], window[width - 1]];
            out.push(serde_json::json!({"chain":i+1,"column":name,"count":n,"median":median,"hpd95":interval}));
        }
    }
    ensure!(!out.is_empty(), "no matching parameters");
    serde_json::to_writer_pretty(w, &out)?;
    Ok(())
}
