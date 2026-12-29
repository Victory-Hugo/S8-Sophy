//! Opt-in monotonic timestamps for calling applications and performance audits.
//! Durations use a common origin and never depend on terminal refresh latency.
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Clone, Debug)]
pub struct Timeline {
    origin: Instant,
    marks: Arc<Mutex<Vec<(&'static str, u64)>>>,
}
impl Default for Timeline {
    fn default() -> Self {
        Self {
            origin: Instant::now(),
            marks: Default::default(),
        }
    }
}
impl Timeline {
    pub fn mark(&self, event: &'static str) {
        let mut records = self.marks.lock().unwrap_or_else(|e| e.into_inner());
        if records.len() < 128 {
            records.push((
                event,
                self.origin.elapsed().as_nanos().min(u64::MAX as u128) as u64,
            ));
        }
    }
    pub fn events(&self) -> Vec<(&'static str, u64)> {
        self.marks.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}
