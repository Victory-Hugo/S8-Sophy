//! A latest-request worker for terminal and future desktop clients.
use super::{
    monitor::{Frame, Monitor},
    run,
};
use anyhow::{Result, ensure};
use sophy_model::{Action, Context, Progress, Request};
use std::{
    io::{self, Read, Seek, SeekFrom, Write},
    panic::AssertUnwindSafe,
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, SyncSender},
    },
    thread,
    time::{Duration, Instant},
};
use tempfile::SpooledTempFile;

pub struct Pages {
    file: SpooledTempFile,
    bytes: u64,
    memory: u64,
    limit: u64,
}
impl Pages {
    fn new(r: &Request) -> Self {
        let memory = (r.memory_limit / 16).min(4 << 20);
        Self {
            file: tempfile::spooled_tempfile_in(memory as usize, &r.temp_dir),
            bytes: 0,
            memory,
            limit: r.temp_limit,
        }
    }
    pub fn len_bytes(&self) -> u64 {
        self.bytes
    }
    pub fn read_range(&mut self, offset: u64, count: usize) -> Result<Vec<u8>> {
        ensure!(offset <= self.bytes, "result offset out of range");
        self.file.seek(SeekFrom::Start(offset))?;
        let mut v = vec![0; count.min((self.bytes - offset) as usize)];
        self.file.read_exact(&mut v)?;
        Ok(v)
    }
    pub fn export(&mut self, path: &std::path::Path) -> Result<()> {
        self.file.rewind()?;
        sophy_model::atomic(path, |w| {
            io::copy(&mut self.file, w)?;
            Ok(())
        })
    }
}
impl Write for Pages {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        if self.bytes.saturating_add(b.len() as u64) > self.memory.max(self.limit) {
            return Err(io::Error::other(
                "preview exceeds temporary space limit; specify a file output",
            ));
        }
        let n = self.file.write(b)?;
        self.bytes += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}
pub enum Product {
    Result(Pages),
    Live(Frame),
    Written,
}
pub struct Update {
    pub id: u64,
    pub result: Result<Product>,
    pub elapsed: Duration,
}
struct Work {
    id: u64,
    r: Request,
    c: Context,
    watch: bool,
}
type Slot<T> = Arc<Mutex<Option<T>>>;
pub struct Worker {
    next: Slot<Work>,
    done: Slot<Update>,
    wake: Option<SyncSender<()>>,
    active: Context,
    events: Option<Receiver<Progress>>,
    thread: Option<thread::JoinHandle<()>>,
    id: u64,
}
impl Worker {
    pub fn spawn() -> Result<Self> {
        let next: Slot<Work> = Arc::default();
        let done: Slot<Update> = Arc::default();
        let (jobs, results) = (next.clone(), done.clone());
        let (wake, rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("sophy-worker".into())
            .spawn(move || {
                while rx.recv().is_ok() {
                    let Some(Work { id, r, c, watch }) = jobs.lock().unwrap().take() else {
                        continue;
                    };
                    let started = Instant::now();
                    let publish = |result: Result<Product>, elapsed: Duration| {
                        if c.check().is_ok() {
                            *results.lock().unwrap() = Some(Update {
                                id,
                                result,
                                elapsed,
                            });
                        }
                    };
                    let status =
                        std::panic::catch_unwind(AssertUnwindSafe(|| -> Result<()> {
                            if r.action == Action::Monitor && watch {
                                let mut mon = Monitor::new(&r)?;
                                loop {
                                    let tick = Instant::now();
                                    if let Some(frame) = mon.poll(&c)? {
                                        let end = mon.frames == Some(frame.generation);
                                        publish(Ok(Product::Live(frame)), tick.elapsed());
                                        if end {
                                            break;
                                        }
                                    }
                                    let deadline = Instant::now() + mon.interval;
                                    while Instant::now() < deadline {
                                        c.check()?;
                                        thread::sleep(Duration::from_millis(15).min(
                                            deadline.saturating_duration_since(Instant::now()),
                                        ))
                                    }
                                }
                            } else {
                                let mut pages = Pages::new(&r);
                                run(&r, &c, &mut pages)?;
                                publish(
                                    Ok(if r.output.is_some() {
                                        Product::Written
                                    } else {
                                        Product::Result(pages)
                                    }),
                                    started.elapsed(),
                                );
                            }
                            Ok(())
                        }));
                    match status {
                        Ok(Ok(())) => {}
                        Ok(Err(e)) => publish(Err(e), started.elapsed()),
                        Err(_) => publish(
                            Err(anyhow::anyhow!("computation panicked")),
                            started.elapsed(),
                        ),
                    }
                }
            })?;
        Ok(Self {
            next,
            done,
            wake: Some(wake),
            active: Context::default(),
            events: None,
            thread: Some(thread),
            id: 0,
        })
    }
    pub fn cancel(&mut self) {
        self.active.cancel();
        self.events = None;
        self.next.lock().unwrap().take();
        self.done.lock().unwrap().take();
        self.id += 1;
    }
    pub fn start(&mut self, r: Request, watch: bool) -> u64 {
        self.cancel();
        let (tx, rx) = mpsc::sync_channel(8);
        self.events = Some(rx);
        self.active = Context {
            progress: Some(tx),
            ..Default::default()
        };
        *self.next.lock().unwrap() = Some(Work {
            id: self.id,
            r,
            c: self.active.clone(),
            watch,
        });
        let _ = self.wake.as_ref().unwrap().try_send(());
        self.id
    }
    pub fn take(&self) -> Option<Update> {
        self.done.lock().unwrap().take().filter(|u| u.id == self.id)
    }
    pub fn progress(&self) -> Option<Progress> {
        self.events.as_ref()?.try_iter().last()
    }
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
        self.wake.take();
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn paging_and_replacement() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let p = temp.path().join("test.log");
        std::fs::write(&p, b"state\tx\n0\t1\n1\t2\n2\t3\n3\t4\n")?;
        let mut r = Request {
            inputs: vec![p],
            temp_dir: temp.path().to_owned(),
            memory_limit: 1 << 20,
            ..Default::default()
        };
        let mut page = Pages::new(&r);
        page.write_all(&vec![7; 66000])?;
        assert!(page.file.is_rolled());
        assert_eq!(page.read_range(65998, 100)?, [7, 7]);
        let mut worker = Worker::spawn()?;
        r.action = Action::Monitor;
        r.options.insert("follow".into(), "true".into());
        for _ in 0..100 {
            worker.start(r.clone(), true);
        }
        r.options.clear();
        r.action = Action::Analyse;
        let expected = worker.start(r, false);
        let start = Instant::now();
        loop {
            if let Some(update) = worker.take() {
                assert_eq!(update.id, expected);
                assert!(matches!(update.result?, Product::Result(_)));
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
}
