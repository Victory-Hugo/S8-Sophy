//! A latest-request worker for terminal, desktop and remote clients.
mod sections;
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

/// Approximate payload size for a result page. Never split a JSON object
/// between two structured pages, even when it crosses the nominal limit.
pub const PAGE_BYTES: u64 = 128 * 1024;
pub struct Pages {
    inputs: super::Inputs,
    sections: sections::Sections,
    windows: Vec<std::ops::Range<u64>>,
    file: SpooledTempFile,
    bytes: u64,
    memory: u64,
    row_limit: u64,
    limit: u64,
}
impl Pages {
    fn new(r: &Request) -> Self {
        let memory = (r.memory_limit / 16).min(4 << 20);
        // A bounded multi-chain plot stores its axes and display layers on
        // one JSON row. Pretty-printed coordinates can exceed 1 MiB even
        // though the compact IPC payload is much smaller. Keep these rows
        // structured within the spool's RAM allowance and half a reply frame.
        let ceiling = if r.action == Action::Trace && r.opt("panel").is_some() {
            super::session::RESPONSE_BYTES as u64 / 2
        } else {
            1 << 20
        };
        Self {
            inputs: vec![],
            sections: Default::default(),
            windows: Vec::new(),
            file: tempfile::spooled_tempfile_in(memory as usize, &r.temp_dir),
            bytes: 0,
            memory,
            row_limit: memory.clamp(PAGE_BYTES, ceiling),
            limit: r.temp_limit,
        }
    }
    /// Build an index in the background worker, never in the event loop.
    /// Unstructured results, unusually large individual values, or a dense
    /// index exceeding the budget fall back to bounded byte navigation.
    fn index_rows(&mut self, ctx: &Context) -> Result<()> {
        if self.bytes <= PAGE_BYTES {
            return Ok(());
        }
        let mut pages = Vec::new();
        let mut depth = 0usize;
        let mut string = false;
        let mut escape = false;
        let mut first = None;
        let mut row = 0;
        let mut last = 0;
        let mut started = false;
        let mut finished = false;
        let mut offset = 0;
        while offset < self.bytes {
            ctx.check()?;
            let bytes = self.read_range(offset, PAGE_BYTES as usize)?;
            for (i, b) in bytes.iter().copied().enumerate() {
                let pos = offset + i as u64;
                if string {
                    if escape {
                        escape = false;
                    } else if b == b'\\' {
                        escape = true;
                    } else if b == b'"' {
                        string = false;
                    }
                    continue;
                }
                if b.is_ascii_whitespace() {
                    continue;
                }
                if !started {
                    if b != b'[' {
                        return Ok(());
                    }
                    started = true;
                    continue;
                }
                if finished {
                    return Ok(());
                }
                if depth == 0 {
                    match b {
                        b'{' => {
                            row = pos;
                            first.get_or_insert(pos);
                            depth = 1;
                        }
                        b',' => {}
                        b']' => {
                            finished = true;
                        }
                        _ => return Ok(()),
                    }
                    continue;
                }
                match b {
                    b'"' => string = true,
                    b'[' | b'{' => depth += 1,
                    b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            let end = pos + 1;
                            if end - row > self.row_limit {
                                return Ok(());
                            }
                            // A short preceding row must not force the whole
                            // result into raw byte mode when both fit alone.
                            if end - first.unwrap() > self.row_limit {
                                pages.push(first.unwrap()..last);
                                first = Some(row);
                            }
                            last = end;
                            let start = first.unwrap();
                            if last - start >= PAGE_BYTES {
                                pages.push(start..last);
                                first = None;
                                if pages.len() as u64 * 32 > self.memory {
                                    return Ok(());
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            offset += bytes.len() as u64;
        }
        if finished && depth == 0 {
            if let Some(start) = first {
                pages.push(start..last)
            }
            self.windows = pages;
        }
        Ok(())
    }
    pub fn page_count(&self) -> usize {
        if self.sections.pages > 0 {
            self.sections.pages
        } else if self.windows.is_empty() {
            self.bytes.div_ceil(PAGE_BYTES) as usize
        } else {
            self.windows.len()
        }
    }
    /// A local table can search the entire set of summary rows when they fit
    /// in a bounded window. Never join raw byte pages or tree vector pages.
    /// The spool and its export contents stay unchanged.
    pub fn group_small_table(&mut self) {
        if self.bytes <= (self.memory / 2).min(2 << 20) && self.windows.len() > 1 {
            let end = self.windows.last().unwrap().end;
            self.windows.truncate(1);
            self.windows[0].end = end;
        }
    }
    /// Return a complete JSON row slice when available, with its original
    /// byte offset. Tree-vector windows return an item offset. Raw ranges
    /// and full exports remain byte-for-byte exact.
    pub fn page(&mut self, page: usize) -> Result<(u64, Vec<u8>)> {
        ensure!(page < self.page_count(), "result page out of range");
        if self.sections.pages > 0 {
            return self.object_page(page);
        }
        if let Some(range) = self.windows.get(page).cloned() {
            let mut data = self.read_range(range.start, (range.end - range.start) as usize)?;
            data.insert(0, b'[');
            data.push(b']');
            Ok((range.start, data))
        } else {
            let offset = page as u64 * PAGE_BYTES;
            Ok((offset, self.read_range(offset, PAGE_BYTES as usize)?))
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
    fn publish(&mut self, r: &Request, c: &Context) -> Result<()> {
        if let Some(path) = &r.output
            && r.format == sophy_model::Format::Json
            && !super::AUX_OUTPUTS.iter().any(|key| r.opt(key).is_some())
        {
            self.file.rewind()?;
            let batch = sophy_model::OutputBatch::default();
            let staged = Context {
                outputs: Some(batch.clone()),
                ..c.clone()
            };
            staged.atomic(path, |w| {
                let mut buf = [0; 65536];
                let mut done = 0;
                loop {
                    staged.update("exporting snapshot", done, Some(self.bytes))?;
                    let n = self.file.read(&mut buf)?;
                    if n == 0 {
                        break;
                    }
                    w.write_all(&buf[..n])?;
                    done += n as u64;
                }
                ensure!(done == self.bytes, "preview truncated before export");
                Ok(())
            })?;
            c.check()?;
            batch.publish()?;
        } else {
            ensure!(!self.inputs.is_empty(), "preview input stamps unavailable");
            super::run_checked(
                r,
                c,
                &mut io::empty(),
                &mut io::sink(),
                Some(&self.inputs),
                None,
                None,
            )?;
        }
        Ok(())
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
    Vector(String),
    Written,
}
pub struct Update {
    pub id: u64,
    pub result: Result<Product>,
    pub elapsed: Duration,
}
enum Kind {
    Preview,
    Watch,
    Export(Option<super::Inputs>),
    Project(super::Inputs),
    Publish(Box<Pages>),
    Render,
}
struct Work {
    id: u64,
    r: Request,
    c: Context,
    kind: Kind,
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
        Self::with_cache(None)
    }
    /// One interactive client, with a bounded input cache owned by this worker.
    /// File identity and selection settings are checked for each projection.
    pub fn interactive() -> Result<Self> {
        Self::with_cache(Some(sophy_trace::PreviewCache::default()))
    }
    pub(crate) fn with_cache(cache: Option<sophy_trace::PreviewCache>) -> Result<Self> {
        let next: Slot<Work> = Arc::default();
        let done: Slot<Update> = Arc::default();
        let (jobs, results) = (next.clone(), done.clone());
        let (wake, rx) = mpsc::sync_channel(1);
        let thread = thread::Builder::new()
            .name("sophy-worker".into())
            .spawn(move || {
                let _precision = sophy_model::precision::enter();
                while rx.recv().is_ok() {
                    let Some(Work { id, r, c, kind }) = jobs.lock().unwrap().take() else {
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
                    let status = std::panic::catch_unwind(AssertUnwindSafe(|| -> Result<()> {
                        if matches!(kind, Kind::Render) {
                            let (tx, rx) = mpsc::sync_channel(1);
                            let context = Context {
                                vector: Some(tx),
                                ..c.clone()
                            };
                            run(&r, &context, &mut io::sink())?;
                            let svg = rx.try_recv().map_err(|_| {
                                anyhow::anyhow!("no vector plot available for this request")
                            })?;
                            publish(Ok(Product::Vector(svg)), started.elapsed());
                        } else if let Kind::Publish(mut pages) = kind {
                            pages.publish(&r, &c)?;
                            publish(Ok(Product::Written), started.elapsed());
                        } else if let Kind::Export(expected) = kind {
                            ensure!(
                                r.output.is_some()
                                    || super::AUX_OUTPUTS.iter().any(|name| r.opt(name).is_some()),
                                "export needs a destination"
                            );
                            // Auxiliary-only exports don't need a second, unrequested
                            // local copy of all primary rows for the workspace.
                            if let Some(expected) = expected.as_ref() {
                                super::run_checked(
                                    &r,
                                    &c,
                                    &mut io::empty(),
                                    &mut io::sink(),
                                    Some(expected),
                                    None,
                                    None,
                                )?;
                            } else {
                                run(&r, &c, &mut io::sink())?;
                            }
                            publish(Ok(Product::Written), started.elapsed());
                        } else if r.action == Action::Monitor && matches!(kind, Kind::Watch) {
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
                                    thread::sleep(
                                        Duration::from_millis(15).min(
                                            deadline.saturating_duration_since(Instant::now()),
                                        ),
                                    )
                                }
                            }
                        } else {
                            let mut pages = Pages::new(&r);
                            if r.action == Action::Trace
                                && (r.flag("workspace")
                                    || cache.is_some()
                                    || matches!(kind, Kind::Project(_)))
                            {
                                let mut inputs = vec![];
                                super::run_checked(
                                    &r,
                                    &c,
                                    &mut io::empty(),
                                    &mut pages,
                                    if let Kind::Project(ref stamps) = kind {
                                        Some(stamps)
                                    } else {
                                        None
                                    },
                                    Some(&mut inputs),
                                    cache.as_ref(),
                                )?;
                                pages.inputs = inputs;
                            } else {
                                run(&r, &c, &mut pages)?;
                            }
                            if r.output.is_none()
                                && r.format == sophy_model::Format::Json
                                && r.action != Action::Combine
                            {
                                if r.action == Action::Treetrace {
                                    pages.index_vectors(&c)?;
                                } else {
                                    pages.index_rows(&c)?;
                                }
                            }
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
        self.schedule(r, if watch { Kind::Watch } else { Kind::Preview })
    }
    /// Run an explicit file export. The client can choose auxiliary outputs alone.
    pub fn export(&mut self, r: Request) -> u64 {
        self.schedule(r, Kind::Export(None))
    }
    /// Query another view of a completed Tracer result, or publish it. Keep
    /// the caller's result available for rendering and retries. Refuse a
    /// changed source before running the dependent analysis on the worker.
    pub fn linked_trace(&mut self, r: Request, source: &Pages, export: bool) -> Result<u64> {
        ensure!(
            r.action == Action::Trace && !source.inputs.is_empty(),
            "missing trace snapshot"
        );
        let stamps = source.inputs.clone();
        let kind = if export {
            Kind::Export(Some(stamps))
        } else {
            Kind::Project(stamps)
        };
        Ok(self.schedule(r, kind))
    }
    pub(crate) fn publish(&mut self, r: Request, pages: Pages) -> u64 {
        self.schedule(r, Kind::Publish(Box::new(pages)))
    }
    pub(crate) fn render(&mut self, r: Request) -> u64 {
        self.schedule(r, Kind::Render)
    }
    fn schedule(&mut self, r: Request, kind: Kind) -> u64 {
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
            kind,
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
    fn json_windows_preserve_every_record_and_quoted_delimiter() -> Result<()> {
        let request = Request::default();
        let mut pages = Pages::new(&request);
        let rows: Vec<_> = (0..6500)
            .map(|i| serde_json::json!({"n":i,"label":"a } ] \" , [ { λ","nested":[{},[1,2]]}))
            .collect();
        let raw = serde_json::to_vec_pretty(&rows)?;
        pages.write_all(&raw)?;
        pages.index_rows(&Context::default())?;
        assert!(pages.page_count() > 1);
        let mut got = vec![];
        for i in 0..pages.page_count() {
            let (_, v) = pages.page(i)?;
            got.extend(serde_json::from_slice::<Vec<serde_json::Value>>(&v)?);
        }
        assert_eq!(got, rows);
        pages.group_small_table();
        assert_eq!(pages.page_count(), 1);
        let (_, grouped) = pages.page(0)?;
        assert_eq!(
            serde_json::from_slice::<Vec<serde_json::Value>>(&grouped)?,
            rows
        );
        assert_eq!(pages.read_range(0, raw.len())?, raw);
        Ok(())
    }

    #[test]
    fn grouping_requires_room_for_the_entire_table() -> Result<()> {
        let mut pages = Pages::new(&Request {
            memory_limit: 2 << 20,
            ..Default::default()
        });
        let rows = vec![serde_json::json!({"column":"statistic","mean":12.5}); 9000];
        pages.write_all(&serde_json::to_vec(&rows)?)?;
        // A tight budget may intentionally fall back to raw byte ranges.
        pages.index_rows(&Context::default())?;
        let n = pages.page_count();
        assert!(n > 1);
        pages.group_small_table();
        assert_eq!(pages.page_count(), n);
        Ok(())
    }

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

#[cfg(test)]
mod pinned_tests {
    use super::*;
    use sophy_model::Format;

    #[test]
    fn displayed_json_is_immutable_and_other_formats_require_stable_inputs() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("in.log");
        let output = dir.path().join("out.json");
        let mut r = Request {
            action: Action::Trace,
            inputs: vec![file.clone()],
            format: Format::Json,
            output: Some(output.clone()),
            ..Default::default()
        };
        std::fs::write(&file, "state\tx\n0\t1\n")?;
        let mut pages = Pages::new(&r);
        pages.inputs = crate::track(&r)?;
        let bytes = br#"[{"first_state":9007199254740999,"count":1}]"#;
        pages.write_all(bytes)?;
        std::fs::write(&file, "state\tx\n0\t1\n1000\t2\n")?;
        pages.publish(&r, &Context::default())?;
        assert_eq!(std::fs::read(&output)?, bytes);
        assert!(pages.publish(&r, &Context::default()).is_err());
        r.output = Some(dir.path().join("out.tsv"));
        r.format = Format::Tsv;
        assert!(
            pages
                .publish(&r, &Context::default())
                .unwrap_err()
                .to_string()
                .contains("inputs changed")
        );
        assert!(!r.output.unwrap().exists());
        Ok(())
    }
}
