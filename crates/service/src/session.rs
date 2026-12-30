//! Transport-independent v1 queries for a local window or a remote worker.
//! Analysis and metadata use independent workers. No command can run shell text,
//! and no public operation returns an input file or an unbounded result set.
mod inspection;
mod metadata;
use crate::{
    AUX_OUTPUTS,
    jobs::{Product, Worker},
    specs, validate,
};
use anyhow::{Context as _, Result, bail, ensure};
use metadata::{Metadata, Scan};
use serde::Deserialize;
use serde_json::{Value, json};
use sophy_model::{Action, Format, Progress, Request};
use std::{io::BufRead, path::PathBuf, time::Instant};

pub const REQUEST_BYTES: usize = 4 << 20;
pub const RESPONSE_BYTES: usize = 8 << 20;
pub const PROTOCOL: u32 = 1;
const LIVE_PAGE: usize = 12;

pub fn catalog() -> Value {
    let mut actions = serde_json::Map::new();
    for name in Action::names() {
        let action = name.parse().expect("enumerated action");
        let fields: Vec<_> = specs(action)
            .iter()
            .map(|f| json!({"name":f.name, "value":f.value, "help":f.help}))
            .collect();
        actions.insert(name, Value::Array(fields));
    }
    json!({"version":env!("CARGO_PKG_VERSION"),"protocol":PROTOCOL,
        "defaults":Request::default(),"actions":actions,"outputs":AUX_OUTPUTS})
}

#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
enum Mode {
    Preview,
    Render,
    Watch,
    Export,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Query {
    Catalog,
    Columns {
        task: Value,
        #[serde(default)]
        offset: usize,
        limit: Option<usize>,
        #[serde(default)]
        search: String,
    },
    ColumnsStart {
        task: Value,
        #[serde(default)]
        offset: usize,
        limit: Option<usize>,
        #[serde(default)]
        search: String,
        timeout_ms: Option<u64>,
    },
    ColumnsPoll {
        id: u64,
    },
    ColumnsCancel {
        id: u64,
    },
    InspectStart {
        task: Value,
        #[serde(default)]
        offset: usize,
        limit: Option<usize>,
        timeout_ms: Option<u64>,
    },
    Start {
        task: Value,
        mode: Mode,
    },
    Render {
        task: Value,
    },
    Poll {
        id: u64,
    },
    Recall {
        id: u64,
    },
    Page {
        id: u64,
        index: usize,
    },
    Publish {
        id: u64,
        format: Format,
        output: Option<PathBuf>,
        #[serde(default)]
        extras: std::collections::BTreeMap<String, String>,
    },
    Snapshot {
        id: u64,
        generation: Option<u64>,
        output: PathBuf,
    },
    Cancel {
        id: u64,
    },
}

fn decode_task(mut task: Value) -> Result<Request> {
    // A browser may pass exact decimal strings for state anchors above 2^53.
    let convert = |burn: &mut Value| -> Result<()> {
        if let Some(v) = burn.get("states").and_then(Value::as_str) {
            burn["states"] = json!(v.parse::<i128>().context("invalid state anchor")?);
        }
        Ok(())
    };
    if let Some(burn) = task.get_mut("burnin") {
        convert(burn)?;
    }
    if let Some(items) = task.get_mut("chain_burnin").and_then(Value::as_object_mut) {
        for burn in items.values_mut() {
            convert(burn)?;
        }
    }
    Request::decode_config(task)
}

fn column_limit(limit: Option<usize>) -> Result<usize> {
    let limit = limit.unwrap_or(100);
    ensure!(
        (1..=1000).contains(&limit),
        "column page limit must be 1..=1000"
    );
    Ok(limit)
}

/// Read only the first log header using the computation decoder, including
/// multi-member gzip and quoted column names. Never stream a log to a client.
fn header(r: &Request, scan: &Scan) -> Result<sophy_io::LogDecoder> {
    ensure!(r.version == 1, "unknown task version");
    scan.update("discover logs", 0, None)?;
    let mut steps = 0u64;
    let visit = || {
        steps += 1;
        if steps.is_multiple_of(64) {
            scan.update("discover logs", steps, None)
        } else {
            scan.check()
        }
    };
    // A directory can be empty while a later one has logs. The expansion
    // checks all inputs using the analysis order without retaining every path.
    let path = match r.inputs.first().context("choose a log first")? {
        _ if r.action == Action::Combine => {
            ensure!(!r.flag("trees"), "tree inputs have no log header");
            sophy_io::first_combine_input(r, visit)?
        }
        first if first.is_dir() => sophy_trace::first_input_path(r, visit)?,
        first => first.clone(),
    };
    scan.update("read log header", 0, None)?;
    ensure!(path.is_file(), "choose a regular log file");
    let mut input = sophy_model::reader(&path)?;
    let bound = r.memory_limit.min(4 << 20);
    let mut decoder = sophy_io::LogDecoder::with_limit(bound);
    while decoder.names().is_empty() {
        scan.check()?;
        let block = input.fill_buf()?;
        ensure!(!block.is_empty(), "no complete log header");
        let n = block
            .iter()
            .position(|b| *b == b'\n')
            .map_or(block.len(), |n| n + 1);
        ensure!(
            decoder.offset() + decoder.pending_bytes() as u64 + n as u64 <= bound,
            "log header exceeds the bounded metadata query"
        );
        decoder.push(&block[..n], |_, _| Ok(()))?;
        input.consume(n);
        let bytes = decoder.offset() + decoder.pending_bytes() as u64;
        if bytes / 65536 != (bytes - n as u64) / 65536 {
            scan.update("read log header", bytes, None)?;
        }
    }
    Ok(decoder)
}

/// The same bounded header scan used by local and remote column queries.
/// Run on a background I/O thread. No observations are deserialized.
pub fn parameter_names(r: &Request) -> Result<Vec<String>> {
    let decoder = header(r, &Scan::default())?;
    Ok(decoder.names().iter().skip(1).cloned().collect())
}

fn columns(r: &Request, offset: usize, limit: usize, search: &str, scan: &Scan) -> Result<Value> {
    let decoder = header(r, scan)?;
    let count = decoder.names().len().saturating_sub(1) as u64;
    let pattern = search.to_lowercase();
    let mut names = Vec::new();
    let mut indexes = Vec::new();
    let mut total = 0;
    for (i, name) in decoder.names().iter().skip(1).enumerate() {
        if i.is_multiple_of(256) {
            scan.update("filter columns", i as u64, Some(count))?;
        }
        if pattern.is_empty() || name.to_lowercase().contains(&pattern) {
            if total >= offset && names.len() < limit {
                names.push(name);
                indexes.push(i);
            }
            total += 1;
        }
    }
    scan.update("filter columns", count, Some(count))?;
    let mut page = json!({"names":names,"indexes":indexes,"total":total,"offset":offset,"delphy":decoder.is_delphy()});
    if offset == 0 && pattern.is_empty() && matches!(r.action, Action::Trace | Action::Demography) {
        // Use the whole header even if the requested page ends mid-series.
        let parameters = decoder.names().get(1..).unwrap_or_default();
        page["skygrid"] = json!(sophy_trace::skygrid_hints(parameters));
    }
    Ok(page)
}

struct Saved {
    id: u64,
    task: Request,
    product: Product,
    elapsed_ms: f64,
    bytes: u64,
}
pub struct Session {
    metadata: Metadata,
    worker: Worker,
    id: u64,
    task: Request,
    started: Instant,
    elapsed_ms: f64,
    status: &'static str,
    error: Option<String>,
    progress: Option<Progress>,
    product: Option<Product>,
    // Poll can get ahead of the client. Only pin a generation delivered by page().
    displayed: Option<(u64, Request)>,
    saved: std::collections::VecDeque<Saved>,
}

impl Session {
    pub fn new() -> Result<Self> {
        Self::with_cache(Default::default())
    }
    pub(super) fn with_cache(cache: sophy_trace::PreviewCache) -> Result<Self> {
        Ok(Self {
            metadata: Metadata::default(),
            worker: Worker::with_cache(Some(cache))?,
            id: 0,
            task: Request::default(),
            started: Instant::now(),
            elapsed_ms: 0.,
            status: "idle",
            error: None,
            progress: None,
            product: None,
            displayed: None,
            saved: Default::default(),
        })
    }
    // Only keep small, read-only, completed results. A hidden workspace can
    // still page or publish its exact version without running another job.
    // Ordinary page/poll/cancel never silently select an older job.
    fn park(&mut self, limit: u64) {
        let limit = (limit / 32).min(32 << 20);
        if self.status == "ready"
            && self.task.action != Action::Monitor
            && !self.task.flag("workspace-index")
            && let Some(product @ Product::Result(_)) = self.product.take()
        {
            let size = match &product {
                Product::Result(p) => p.len_bytes(),
                _ => unreachable!(),
            };
            let bytes = 2 * size
                + 8192
                + serde_json::to_vec(&self.task).map_or(limit, |v| v.len() as u64 * 2);
            if bytes <= limit && size <= (self.task.memory_limit / 16).min(4 << 20) {
                self.saved.push_back(Saved {
                    id: self.id,
                    task: self.task.clone(),
                    elapsed_ms: self.elapsed_ms,
                    product,
                    bytes,
                });
            }
        }
        while self.saved.len() > 128 || self.saved.iter().map(|v| v.bytes).sum::<u64>() > limit {
            self.saved.pop_front();
        }
    }
    fn recall(&mut self, id: u64) -> Result<Value> {
        if self.id != id {
            let at = self
                .saved
                .iter()
                .position(|v| v.id == id)
                .context("Snapshot expired. Reload before paging or exporting.")?;
            let saved = self.saved.remove(at).unwrap();
            self.park(saved.task.memory_limit);
            self.worker.cancel();
            self.displayed = None;
            self.status = "ready";
            self.id = saved.id;
            self.task = saved.task;
            self.product = Some(saved.product);
            self.elapsed_ms = saved.elapsed_ms;
            self.progress = None;
            self.error = None;
        }
        ensure!(
            self.status == "ready" && matches!(self.product, Some(Product::Result(_))),
            "no completed snapshot to recall"
        );
        Ok(json!({"id":id}))
    }
    fn start(&mut self, mut task: Request, mode: Mode) -> Result<Value> {
        ensure!(
            !task.inputs.iter().any(|p| p.as_os_str() == "-"),
            "desktop and remote jobs require file paths"
        );
        let render = matches!(mode, Mode::Render);
        ensure!(
            !render
                || matches!(
                    task.action,
                    Action::Analyse | Action::Trace | Action::Demography
                ),
            "vector rendering requires a trace or demographic panel"
        );
        let watch = matches!(mode, Mode::Watch);
        let export = matches!(mode, Mode::Export);
        if !export {
            // A restored project can include export destinations. Previews must
            // always be read-only, even on an explicit UI refresh.
            task.output = None;
            for key in AUX_OUTPUTS {
                task.options.remove(*key);
            }
            task.format = Format::Json;
            if task.action == Action::Combine {
                task.options.insert("preview".into(), "true".into());
            }
            if render || task.action == Action::Demography || task.opt("panel").is_some() {
                task.options
                    .entry("preview-width".into())
                    .or_insert_with(|| "1200".into());
            }
        } else {
            ensure!(
                task.output.is_some() || AUX_OUTPUTS.iter().any(|k| task.opt(k).is_some()),
                "choose an output first"
            );
            ensure!(
                task.action != Action::Monitor
                    || !task.flag("follow")
                    || task.opt("snapshots").is_some(),
                "choose a finite number of snapshots to export"
            );
        }
        if watch {
            ensure!(task.action == Action::Monitor, "watch requires monitor");
            if !task.options.contains_key("cutoffs") {
                task.options.insert("follow".into(), "true".into());
            }
        } else if !export && task.action == Action::Monitor {
            task.options.remove("follow");
            task.options.remove("snapshots");
        }
        validate(&task)?;
        self.park(task.memory_limit);
        self.started = Instant::now();
        self.task = task;
        self.displayed = None;
        self.id = if render {
            self.worker.render(self.task.clone())
        } else if export {
            self.worker.export(self.task.clone())
        } else {
            self.worker.start(self.task.clone(), watch)
        };
        self.status = "running";
        self.error = None;
        self.elapsed_ms = 0.;
        self.progress = None;
        self.product = None;
        Ok(json!({"id":self.id}))
    }
    fn check(&self, id: u64) -> Result<()> {
        ensure!(id != 0 && id == self.id, "stale job ID");
        Ok(())
    }
    fn pages(&self) -> usize {
        match self.product.as_ref() {
            Some(Product::Vector(_)) => 1,
            Some(Product::Result(p)) => p.page_count(),
            Some(Product::Live(f)) => f.parameters.len().div_ceil(LIVE_PAGE).max(1),
            _ => 0,
        }
    }
    fn poll(&mut self, id: u64) -> Result<Value> {
        self.check(id)?;
        if let Some(event) = self.worker.progress() {
            self.progress = Some(event);
        }
        if let Some(update) = self.worker.take() {
            self.elapsed_ms = update.elapsed.as_secs_f64() * 1000.;
            match update.result {
                Ok(product) => {
                    self.status = match product {
                        Product::Written => "written",
                        Product::Result(_) | Product::Vector(_) => "ready",
                        Product::Live(ref f)
                            if self.task.opt("cutoffs").is_some()
                                || self.task.opt("snapshots").and_then(|v| v.parse().ok())
                                    == Some(f.generation) =>
                        {
                            "ready"
                        }
                        Product::Live(_) => "watching",
                    };
                    self.product = Some(product);
                }
                Err(e) => {
                    self.error = Some(format!("{e:#}"));
                    self.product = None;
                    self.status = "failed";
                }
            }
        }
        let mut generation = 0;
        let mut bytes = 0;
        match self.product.as_ref() {
            Some(Product::Vector(s)) => bytes = s.len() as u64,
            Some(Product::Result(p)) => bytes = p.len_bytes(),
            Some(Product::Live(f)) => generation = f.generation,
            _ => {}
        }
        let ms = if self.status == "running" {
            self.started.elapsed().as_secs_f64() * 1000.
        } else {
            self.elapsed_ms
        };
        Ok(
            json!({"id":id,"status":self.status,"progress":self.progress,
            "elapsed_ms":ms,"generation":generation,"bytes":bytes,"pages":self.pages(),"error":self.error}),
        )
    }
    fn page(&mut self, id: u64, index: usize) -> Result<Value> {
        self.check(id)?;
        let count = self.pages();
        ensure!(index < count, "page out of range");
        let mut slices = vec![];
        let (offset, data, text) = match self.product.as_mut() {
            Some(Product::Result(p)) => {
                slices = p.slices(index);
                let (offset, raw) = p.page(index)?;
                match serde_json::from_slice::<Value>(&raw) {
                    Ok(v) => (offset, v, Value::Null),
                    Err(_) => (
                        offset,
                        Value::Null,
                        Value::String(String::from_utf8_lossy(&raw).into_owned()),
                    ),
                }
            }
            Some(Product::Vector(svg)) => (0, json!({"svg":svg}), Value::Null),
            Some(Product::Live(f)) => {
                let start = index * LIVE_PAGE;
                let end = f.parameters.len().min(start + LIVE_PAGE);
                let v = json!({"generation":f.generation,"observed_seconds":f.observed_seconds,
                    "parameters":&f.parameters[start..end],"chains":f.chains,
                    "cutoffs":f.cutoffs,"total_parameters":f.parameters.len()});
                (start as u64, v, Value::Null)
            }
            _ => bail!("job has no result page"),
        };
        Ok(json!({"data":data,"text":text,"offset":offset,"pages":count,"slices":slices}))
    }
    pub fn cancel(&mut self) {
        self.worker.cancel();
        self.displayed = None;
        self.status = "cancelled";
        self.elapsed_ms = self.started.elapsed().as_secs_f64() * 1000.;
        self.product = None;
        self.error = None;
        self.progress = None;
    }
    pub fn call(&mut self, request: Value) -> Result<Value> {
        ensure!(
            serde_json::to_vec(&request)?.len() <= REQUEST_BYTES,
            "request too large"
        );
        let mut reading_page = false;
        let mut value = match serde_json::from_value(request).context("invalid worker request")? {
            Query::Catalog => catalog(),
            Query::Columns {
                task,
                offset,
                limit,
                search,
            } => columns(
                &decode_task(task)?,
                offset,
                column_limit(limit)?,
                &search,
                &Scan::default(),
            )?,
            Query::ColumnsStart {
                task,
                offset,
                limit,
                search,
                timeout_ms,
            } => {
                let task = decode_task(task)?;
                let limit = column_limit(limit)?;
                self.metadata.start(timeout_ms, move |scan| {
                    columns(&task, offset, limit, &search, scan)
                })?
            }
            Query::ColumnsPoll { id } => self.metadata.poll(id)?,
            Query::ColumnsCancel { id } => self.metadata.cancel(id)?,
            Query::InspectStart {
                task,
                offset,
                limit,
                timeout_ms,
            } => {
                let task = decode_task(task)?;
                let limit = limit.unwrap_or(inspection::PAGE);
                ensure!(
                    (1..=inspection::PAGE).contains(&limit),
                    "inspection page limit must be 1..=256"
                );
                ensure!(!task.inputs.is_empty(), "choose inputs to inspect");
                self.metadata.start(timeout_ms, move |scan| {
                    inspection::inspect(&task, offset, limit, scan)
                })?
            }
            Query::Render { task } => self.start(decode_task(task)?, Mode::Render)?,
            Query::Start { task, mode } => self.start(decode_task(task)?, mode)?,
            Query::Poll { id } => self.poll(id)?,
            Query::Recall { id } => self.recall(id)?,
            Query::Page { id, index } => {
                reading_page = true;
                self.page(id, index)?
            }
            Query::Cancel { id } => {
                self.check(id)?;
                self.cancel();
                json!({"cancelled":true})
            }
            Query::Publish {
                id,
                format,
                output,
                extras,
            } => {
                self.check(id)?;
                ensure!(
                    self.task.action == Action::Trace
                        && self.task.flag("workspace")
                        && matches!(self.product, Some(Product::Result(_))),
                    "display a trace snapshot before export"
                );
                ensure!(
                    output.is_some()
                        || extras.keys().any(|key| AUX_OUTPUTS.contains(&key.as_str())),
                    "choose an output first"
                );
                let mut task = self.task.clone();
                task.format = format;
                // Workspace is a JSON presentation. Re-render ordinary trace
                // tables through Pages::publish with the same pinned sources.
                if format != Format::Json || (!extras.is_empty() && task.columns.len() > 1) {
                    task.options.remove("workspace");
                    task.options.remove("workspace-columns");
                    task.options.remove("workspace-range");
                }
                task.output = output;
                // A trace snapshot pins all inputs and statistical options.
                // The current lane arrangement and zoom are presentation
                // settings and can change without invalidating the snapshot.
                let figure = extras.contains_key("svg") || extras.contains_key("pdf");
                for (key, value) in extras {
                    ensure!(
                        AUX_OUTPUTS.contains(&key.as_str())
                            || (figure && matches!(key.as_str(), "plot-layout" | "x-range")),
                        "only output paths and trace figure layout can change during export"
                    );
                    task.options.insert(key, value);
                }
                validate(&task)?;
                let Some(Product::Result(pages)) = self.product.take() else {
                    unreachable!()
                };
                self.started = Instant::now();
                self.id = self.worker.publish(task, pages);
                self.status = "running";
                self.elapsed_ms = 0.;
                self.error = None;
                self.progress = None;
                json!({"id":self.id})
            }
            Query::Snapshot {
                id,
                output,
                generation,
            } => {
                self.check(id)?;
                let (shown, mut replay) = self
                    .displayed
                    .clone()
                    .context("display a valid snapshot before export")?;
                ensure!(
                    generation.is_none_or(|g| g == shown),
                    "snapshot changed, select the displayed generation again"
                );
                replay.output = Some(output);
                self.start(replay, Mode::Export)?
            }
        };
        preserve_integers(&mut value);
        let payload_bytes = serde_json::to_vec(&value)?.len();
        ensure!(
            payload_bytes <= RESPONSE_BYTES - 64,
            "page exceeds transfer limit, select fewer parameters or export to a file"
        );
        // A rejected, over-limit response never reached the client. Preserve
        // the previously displayed generation until a page passes all checks.
        if reading_page && let Some(Product::Live(frame)) = &self.product {
            // Size of this serialized page before the transport envelope and
            // this short accounting field. Keep the number out of exports.
            value["payload_bytes"] = Value::from(payload_bytes);
            self.displayed = frame.replay(&self.task).ok().map(|r| (frame.generation, r));
        }
        Ok(value)
    }
}

// WebView JSON numbers have 53 bits of integer precision. State numbers can
// be larger, so return the original decimal digits in a string in that case.
fn preserve_integers(value: &mut Value) {
    match value {
        Value::Number(n)
            if n.as_i128().is_some_and(|v| v.unsigned_abs() >= 1 << 53)
                || n.as_u128().is_some_and(|v| v >= 1 << 53) =>
        {
            *value = Value::String(n.to_string())
        }
        Value::Array(v) => v.iter_mut().for_each(preserve_integers),
        Value::Object(v) => v.values_mut().for_each(preserve_integers),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::monitor::Frame;

    #[test]
    fn rejected_monitor_page_does_not_pin_an_unseen_snapshot() -> Result<()> {
        let mut session = Session::new()?;
        session.id = 1;
        session.product = Some(Product::Live(Frame {
            generation: 1,
            observed_seconds: 0.0,
            parameters: vec![json!({"column":"x"}); LIVE_PAGE + 1],
            chains: Vec::new(),
            cutoffs: Vec::new(),
        }));
        let page = json!({"op":"page","id":1,"index":1});
        let shown = session.call(page.clone())?;
        assert_eq!(shown["offset"], LIVE_PAGE);
        assert_eq!(shown["pages"], 2);
        assert_eq!(shown["data"]["parameters"].as_array().unwrap().len(), 1);
        let Some(Product::Live(frame)) = session.product.as_mut() else {
            unreachable!()
        };
        frame.generation = 2;
        // Escaping each control character takes six bytes on the wire.
        frame.parameters[LIVE_PAGE] = Value::String("\u{1}".repeat(RESPONSE_BYTES / 6 + 1));
        let rejected = session.call(page).unwrap_err();
        assert!(rejected.to_string().contains("transfer limit"));
        assert_eq!(session.displayed.as_ref().unwrap().0, 1);
        session.call(json!({"op":"page","id":1,"index":0}))?;
        assert_eq!(session.displayed.as_ref().unwrap().0, 2);
        Ok(())
    }
}
