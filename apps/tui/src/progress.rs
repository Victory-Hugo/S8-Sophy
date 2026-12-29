//! Presentation-only stage clock, shared by both terminal clients.
use sophy_model::Progress;
use std::time::{Duration, Instant};
pub fn unit(stage: &str) -> &'static str {
    match stage {
        "bootstrap" => "iterations",
        "External clade frequencies" => "clades",
        "External tree scores" | "External clade index" => "trees",
        "demography bins" => "bins",
        "plot layers" => "layers",
        "pair posterior trees" => "trees",
        "chain diagnostics" | "parameter summaries" => "parameters",
        "Sort exact node samples" => "nodes",
        "Exact rooted RF pairs" => "pairs",
        "Count exact clades"
        | "Score candidate trees"
        | "Index rooted splits"
        | "Collect target clade attributes" => "trees",
        "read rows" | "index trace rows" => "rows",
        "trace columns" => "columns",
        "Read selected tree" => "trees",
        "index records" | "combine records" => "records",
        "complete" => "task",
        "reading" | "read traces" | "indexing" | "combining" | "Index tree records" => "files",
        "monitor" => "frames",
        "staging" => "bytes",
        _ => "items",
    }
}
pub fn clock(duration: Duration) -> String {
    let s = duration.as_secs();
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}
pub struct Meter {
    pub event: Progress,
    started: Instant,
    stage_at: Instant,
    pub last: Instant,
}
impl Default for Meter {
    fn default() -> Self {
        let now = Instant::now();
        Self {
            event: Progress {
                stage: "starting".into(),
                done: 0,
                total: None,
            },
            started: now,
            stage_at: now,
            last: now,
        }
    }
}
impl Meter {
    pub fn set(&mut self, p: Progress) {
        if p.stage != self.event.stage || p.done < self.event.done {
            self.stage_at = if self.event.stage == "starting" {
                self.started
            } else {
                Instant::now()
            }
        }
        self.event = p
    }
    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }
    pub fn ratio(&self) -> Option<f64> {
        self.event
            .total
            .filter(|&n| n > 0)
            .map(|n| (self.event.done as f64 / n as f64).min(1.))
    }
    pub fn label(&self, width: usize) -> String {
        let p = &self.event;
        let mut info = match (p.total, self.ratio()) {
            (Some(n), Some(f)) => format!(
                "{:>3}%  {}/{} {}",
                (f * 100.).floor() as u32,
                p.done,
                n,
                unit(&p.stage)
            ),
            _ => format!("{} {}", p.done, unit(&p.stage)),
        };
        let duration = self.stage_at.elapsed().as_secs_f64();
        if width >= 64 && p.done > 0 && duration >= 0.1 {
            let rate = p.done as f64 / duration;
            info.push_str(&format!("  {rate:.1}/s"));
            if let Some(total) = p.total
                && total > p.done
                && width >= 86
                && let Ok(eta) = Duration::try_from_secs_f64((total - p.done) as f64 / rate)
            {
                info.push_str(&format!("  ETA {}", clock(eta)))
            }
        }
        format!("{info}  {}", clock(self.elapsed()))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unknown_and_empty() {
        let mut m = Meter::default();
        assert!(m.ratio().is_none());
        m.set(Progress {
            stage: "read rows".into(),
            done: 0,
            total: Some(0),
        });
        assert!(!m.label(100).contains("ETA"));
        m.set(Progress {
            stage: "combine records".into(),
            done: 2,
            total: Some(4),
        });
        assert_eq!(m.ratio(), Some(0.5));
        assert!(m.label(70).contains("2/4 records"));
    }
}
