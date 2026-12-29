//! Metadata jobs never hold the session lock during I/O. Keep only one pending
//! request and allow one replacement to run even if a cancelled OS read stalls.
use super::RESPONSE_BYTES;
use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_model::Progress;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

// Keep metadata identifiers separate from ordinary analysis IDs and exactly
// representable in a browser. Reject accidental reuse across local sessions.
static NEXT: AtomicU64 = AtomicU64::new(1 << 40);
const MAX_READERS: usize = 2;
type Task = Box<dyn FnOnce(&Scan) -> Result<Value> + Send + 'static>;

struct Job {
    id: u64,
    started: Instant,
    timeout: Duration,
    status: &'static str,
    elapsed: Option<Duration>,
    progress: Option<Progress>,
    result: Option<Value>,
    error: Option<String>,
}

impl Job {
    fn finish(&mut self, status: &'static str, result: Option<Value>, error: Option<String>) {
        self.elapsed.get_or_insert_with(|| self.started.elapsed());
        self.status = status;
        self.result = result;
        self.error = error;
    }

    fn running(&mut self) -> bool {
        if self.status == "running" && self.started.elapsed() >= self.timeout {
            self.finish("failed", None, Some("metadata scan timed out".into()));
        }
        self.status == "running"
    }
}

#[derive(Default)]
struct State {
    job: Option<Job>,
    pending: Option<(u64, Task)>,
    readers: usize,
}

impl State {
    fn current(&mut self, id: u64) -> Result<&mut Job> {
        self.job
            .as_mut()
            .filter(|job| job.id == id)
            .ok_or_else(|| anyhow::anyhow!("stale column job ID"))
    }
}

type Shared = Arc<Mutex<State>>;

#[derive(Default)]
pub(super) struct Scan(Option<(Shared, u64)>);

impl Scan {
    pub(super) fn check(&self) -> Result<()> {
        self.publish(None)
    }

    pub(super) fn update(&self, stage: &'static str, done: u64, total: Option<u64>) -> Result<()> {
        self.publish(Some((stage, done, total)))
    }

    fn publish(&self, progress: Option<(&'static str, u64, Option<u64>)>) -> Result<()> {
        // The original synchronous columns operation has no background job.
        let Some((shared, id)) = &self.0 else {
            return Ok(());
        };
        let mut state = shared.lock().unwrap();
        let job = state.current(*id)?;
        ensure!(job.running(), "metadata scan stopped");
        if let Some((stage, done, total)) = progress {
            job.progress = Some(Progress {
                stage: stage.into(),
                done,
                total,
            });
        }
        Ok(())
    }
}

#[derive(Default)]
pub(super) struct Metadata(Shared);

impl Metadata {
    pub(super) fn start(
        &mut self,
        timeout_ms: Option<u64>,
        task: impl FnOnce(&Scan) -> Result<Value> + Send + 'static,
    ) -> Result<Value> {
        let timeout_ms = timeout_ms.unwrap_or(30_000);
        ensure!(
            (1..=300_000).contains(&timeout_ms),
            "timeout_ms must be 1..=300000"
        );
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        ensure!(id < 1 << 53, "metadata job ID exhausted");
        let mut state = self.0.lock().unwrap();
        if state.readers < MAX_READERS {
            let shared = self.0.clone();
            thread::Builder::new()
                .name("sophy-metadata".into())
                .spawn(move || drain(shared))?;
            state.readers += 1;
        }
        state.pending = Some((id, Box::new(task)));
        state.job = Some(Job {
            id,
            started: Instant::now(),
            timeout: Duration::from_millis(timeout_ms),
            status: "running",
            elapsed: None,
            progress: None,
            result: None,
            error: None,
        });
        Ok(json!({"id":id}))
    }

    pub(super) fn poll(&self, id: u64) -> Result<Value> {
        let mut state = self.0.lock().unwrap();
        let job = state.current(id)?;
        job.running();
        let elapsed = job.elapsed.unwrap_or_else(|| job.started.elapsed());
        Ok(json!({
            "id":id, "status":job.status, "elapsed_ms":elapsed.as_secs_f64()*1000.,
            "progress":job.progress, "result":job.result, "error":job.error,
        }))
    }

    pub(super) fn cancel(&mut self, id: u64) -> Result<Value> {
        let mut state = self.0.lock().unwrap();
        state.current(id)?.finish("cancelled", None, None);
        state.pending = None;
        Ok(json!({"cancelled":true}))
    }
}

impl Drop for Metadata {
    fn drop(&mut self) {
        // Threads observe the invalid ID at their next checkpoint. Never join a
        // blocked filesystem call on disconnect, session replacement or EOF.
        let mut state = self.0.lock().unwrap();
        state.pending = None;
        state.job = None;
    }
}

fn drain(shared: Shared) {
    loop {
        let (id, task) = {
            let mut state = shared.lock().unwrap();
            let Some(work) = state.pending.take() else {
                state.readers -= 1;
                return;
            };
            work
        };
        let scan = Scan(Some((shared.clone(), id)));
        let outcome = catch_unwind(AssertUnwindSafe(|| -> Result<Value> {
            scan.check()?;
            let page = task(&scan)?;
            scan.check()?;
            ensure!(
                serde_json::to_vec(&page)?.len() <= RESPONSE_BYTES - 1024,
                "metadata page exceeds transfer limit, select fewer items"
            );
            Ok(page)
        }))
        .unwrap_or_else(|_| Err(anyhow::anyhow!("metadata scan failed unexpectedly")));
        let mut state = shared.lock().unwrap();
        if let Ok(job) = state.current(id)
            && job.running()
        {
            match outcome {
                Ok(page) => job.finish("ready", Some(page), None),
                Err(error) => job.finish(
                    "failed",
                    None,
                    Some(format!("{error:#}").chars().take(4096).collect()),
                ),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;

    #[test]
    fn stalled_read_does_not_prevent_timeout_replacement_cancel_or_drop() -> Result<()> {
        let mut jobs = Metadata::default();
        let (ready_tx, ready_rx) = channel();
        let (resume_tx, resume_rx) = channel();
        let (done_tx, done_rx) = channel();
        let id = jobs.start(None, move |scan| {
            scan.update("discover logs", 64, None)?;
            ready_tx.send(())?;
            resume_rx.recv_timeout(Duration::from_secs(5))?;
            done_tx.send(scan.check().is_err())?;
            Ok(json!({"obsolete":true}))
        })?["id"]
            .as_u64()
            .unwrap();
        ready_rx.recv_timeout(Duration::from_secs(2))?;
        let poll = jobs.poll(id)?;
        assert_eq!(poll["status"], "running");
        assert_eq!(poll["progress"]["done"], 64);
        // Simulate the deadline elapsing inside an OS read without depending
        // on the scheduler or a particular disk speed.
        jobs.0.lock().unwrap().current(id)?.timeout = Duration::ZERO;
        let timed = jobs.poll(id)?;
        assert_eq!(timed["status"], "failed");
        assert!(timed["error"].as_str().unwrap().contains("timed out"));

        let (new_tx, new_rx) = channel();
        let new_id = jobs.start(None, move |_| {
            new_tx.send(())?;
            Ok(json!({"fresh":true}))
        })?["id"]
            .as_u64()
            .unwrap();
        new_rx.recv_timeout(Duration::from_secs(2))?;
        assert!(jobs.poll(id).is_err());
        assert!(jobs.cancel(id).is_err());
        jobs.cancel(new_id)?;
        assert_eq!(jobs.poll(new_id)?["status"], "cancelled");
        drop(jobs);
        resume_tx.send(())?;
        assert!(done_rx.recv_timeout(Duration::from_secs(2))?);
        Ok(())
    }

    #[test]
    fn rapid_replacements_keep_only_two_readers_and_the_latest_pending_scan() -> Result<()> {
        let mut jobs = Metadata::default();
        let mut release = vec![];
        for _ in 0..MAX_READERS {
            let (tx, rx) = channel();
            let (started, ready) = channel();
            jobs.start(None, move |_| {
                started.send(())?;
                rx.recv_timeout(Duration::from_secs(5))?;
                Ok(Value::Null)
            })?;
            ready.recv_timeout(Duration::from_secs(2))?;
            release.push(tx);
        }
        let (tx, rx) = channel();
        for i in 0..100 {
            let tx = tx.clone();
            jobs.start(None, move |_| {
                tx.send(i)?;
                Ok(Value::Null)
            })?;
        }
        assert_eq!(jobs.0.lock().unwrap().readers, MAX_READERS);
        for resume in release {
            resume.send(())?;
        }
        assert_eq!(rx.recv_timeout(Duration::from_secs(2))?, 99);
        Ok(())
    }
}
