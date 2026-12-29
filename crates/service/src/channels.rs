//! Bounded independent jobs for an interactive client. The default channel
//! remains the v1 foreground session. Additional channels own separate workers
//! and job IDs, so reading a table never replaces a running monitor.
use crate::session::{REQUEST_BYTES, Session};
use anyhow::{Context as _, Result, ensure};
use serde_json::Value;

const EXTRA: usize = 4;
pub struct Channels {
    foreground: Session,
    cache: sophy_trace::PreviewCache,
    others: [Option<Session>; EXTRA],
}

impl Channels {
    pub fn new() -> Result<Self> {
        let cache = sophy_trace::PreviewCache::default();
        Ok(Self {
            foreground: Session::with_cache(cache.clone())?,
            cache,
            others: Default::default(),
        })
    }
    pub fn call(&mut self, mut request: Value) -> Result<Value> {
        let Some(value) = request.as_object_mut().and_then(|m| m.remove("channel")) else {
            return self.foreground.call(request);
        };
        let channel = value
            .as_u64()
            .filter(|n| (1..=EXTRA as u64).contains(n))
            .context("expected a channel between 1 and 4")? as usize;
        ensure!(
            serde_json::to_vec(&request)?.len() <= REQUEST_BYTES,
            "request too large"
        );
        let op = request["op"].as_str().unwrap_or_default();
        // One parameter index, two independent file followers, one metadata scan.
        // File publication on followers is limited to a displayed generation.
        let allowed = match channel {
            1 => {
                matches!(op, "page" | "poll" | "cancel")
                    || (op == "start"
                        && request["mode"] == "preview"
                        && request["task"]["action"] == "trace"
                        && request["task"]["options"]["workspace-index"] == "true")
            }
            2 | 3 => {
                matches!(op, "page" | "poll" | "cancel" | "snapshot")
                    || (op == "start"
                        && request["mode"] == "watch"
                        && request["task"]["action"] == "monitor")
            }
            4 => matches!(op, "inspect_start" | "columns_poll" | "columns_cancel"),
            _ => unreachable!(),
        };
        ensure!(allowed, "operation unavailable on this channel");
        let slot = &mut self.others[channel - 1];
        if slot.is_none() {
            ensure!(
                matches!(op, "start" | "inspect_start"),
                "inactive job channel"
            );
            *slot = Some(Session::with_cache(self.cache.clone())?);
        }
        slot.as_mut().expect("initialized").call(request)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::{fs, thread, time::Duration};
    #[test]
    fn watchers_can_pause_reads_and_cancel_independently() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let log = dir.path().join("input.log");
        fs::write(&log, "state\tx\n0\t1\n10\t2\n")?;
        let mut c = Channels::new()?;
        let mut jobs = Vec::new();
        for channel in [2, 3] {
            let v = c.call(json!({"channel":channel,"op":"start","mode":"watch",
                "task":{"action":"monitor","inputs":[log],"options":{"interval-ms":"20"}}}))?;
            jobs.push(v["id"].clone());
        }
        for _ in 0..200 {
            if c.call(json!({"channel":3,"op":"poll","id":jobs[1]}))?["status"] == "watching" {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(
            c.call(json!({"channel":3,"op":"page","index":0,"id":jobs[1]}))?["data"]["generation"],
            1
        );
        c.call(json!({"channel":2,"op":"cancel","id":jobs[0]}))?;
        assert_eq!(
            c.call(json!({"channel":3,"op":"poll","id":jobs[1]}))?["status"],
            "watching"
        );
        assert_eq!(
            c.call(json!({"channel":2,"op":"poll","id":jobs[0]}))?["status"],
            "cancelled"
        );
        for n in [0, 1, 2, 3, 4, 5] {
            assert!(
                c.call(json!({"channel":n,"op":"start","mode":"export","task":{}}))
                    .is_err()
            );
        }
        assert_eq!(c.call(json!({"op":"catalog"}))?["protocol"], 1);
        Ok(())
    }
}
