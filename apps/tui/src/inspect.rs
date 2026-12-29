//! Tracer's plot is a dependent, read-only job. Moving a cursor, marking a
//! range or changing tabs never changes the batch request behind x, e and !.
use super::{
    App, Job, Session, Tab, form,
    result::{Series, View, points},
};
use anyhow::{Result, ensure};
use sophy_model::*;
use sophy_service::jobs::Pages;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

pub const PANELS: [&str; 4] = ["Estimates", "Marginal Density", "Joint-Marginal", "Trace"];
pub const STYLES: [&str; 4] = ["density", "histogram", "violin", "box"];
#[derive(Default)]
pub struct Inspector {
    pub tab: usize,
    pub style: usize,
    pub offset: usize,
    pub detail: bool,
    pub separate: bool,
    pub hide_burnin: bool,
    pub layer: usize,
    pub plot: Option<Box<View>>,
    pub message: String,
    pub due: Option<Instant>,
    pending: Option<String>,
    key: Option<String>,
    previous: VecDeque<(String, Box<View>)>,
}
impl Inspector {
    pub fn clear(&mut self) {
        self.plot = None;
        self.message.clear();
        self.due = None;
        self.key = None;
        self.pending = None;
        self.previous.clear();
        self.layer = 0;
        self.offset = 0;
    }
    pub fn needs_plot(&self) -> bool {
        self.plot.is_none() && self.due.is_none()
    }
    fn retire(&mut self, limit: u64) {
        if let (Some(v), Some(key)) = (self.plot.take(), self.key.take()) {
            let cap = limit.min(6 << 20) as usize;
            // Only keep compact plot geometry. Never retain the page spool,
            // pretty JSON or result rows in the per-tool drawing cache.
            let cost = |view: &View| {
                view.series
                    .iter()
                    .map(|s| {
                        s.points.capacity() * 16
                            + s.label.capacity()
                            + 256
                            + s.axes
                                .iter()
                                .flatten()
                                .map(|x| x.capacity() + 24)
                                .sum::<usize>()
                    })
                    .sum::<usize>()
            };
            if v.matrix.is_empty() && cost(&v) + key.len() <= cap {
                self.previous.push_front((key, v));
            }
            while self.previous.len() > 6
                || self
                    .previous
                    .iter()
                    .map(|(k, x)| k.len() + cost(x))
                    .sum::<usize>()
                    > cap
            {
                self.previous.pop_back();
            }
        }
    }
    pub fn take_result(&mut self, pages: Pages) -> Result<()> {
        let Some(key) = self.pending.take() else {
            return Ok(());
        };
        let mut src = View {
            pages: Some(pages),
            ..Default::default()
        };
        src.page(0)?;
        if src.rows.first().is_some_and(|r| r["workspace"].is_object()) {
            let mut graph = Box::<View>::default();
            let slots: Vec<usize> = serde_json::from_str::<Request>(&key)
                .ok()
                .and_then(|r| {
                    r.opt("plot-slots")
                        .map(|v| v.split(',').filter_map(|s| s.parse().ok()).collect())
                })
                .unwrap_or_default();
            let mut origin = None;
            let mut gaps = 0;
            for i in 0..src.pages.as_ref().unwrap().page_count() {
                if i != 0 {
                    src.page(i)?
                }
                for row in &src.rows {
                    let work = &row["workspace"];
                    let name = row["column"].as_str().unwrap_or("");
                    let chain = row["chain"].as_u64().unwrap_or(1);
                    let label = format!("{chain} · {name}");
                    let slot = slots
                        .get(chain.saturating_sub(1) as usize)
                        .copied()
                        .unwrap_or(chain as usize);
                    if self.tab == 0 {
                        let coords = points(&work["density"]);
                        if !coords.is_empty() {
                            graph.series.push(Series {
                                label,
                                points: coords,
                                slot,
                                ..Default::default()
                            });
                        } else if let Some(reason) = work["density_reason"].as_str() {
                            self.message = format!("{label} · {reason}");
                        }
                        graph.label = "Posterior density".into();
                    } else {
                        let start = work["state_min"]
                            .as_str()
                            .and_then(|x| x.parse::<i128>().ok())
                            .unwrap_or(0);
                        let zero = *origin.get_or_insert(start);
                        gaps += work["gaps"].as_u64().unwrap_or(0)
                            + work["restarts"].as_u64().unwrap_or(0);
                        let mut first = true;
                        for (kind, burn) in [("segments", false), ("burnin_segments", true)] {
                            if burn && self.hide_burnin {
                                continue;
                            }
                            for segment in work[kind].as_array().into_iter().flatten() {
                                let data: Vec<_> = segment
                                    .as_array()
                                    .into_iter()
                                    .flatten()
                                    .filter_map(|p| {
                                        let x = p[0].as_str()?.parse::<i128>().ok()?;
                                        let delta = if x >= zero {
                                            x.abs_diff(zero) as f64
                                        } else {
                                            -(x.abs_diff(zero) as f64)
                                        };
                                        Some((delta, p[1].as_f64()?))
                                    })
                                    .collect();
                                if !data.is_empty() {
                                    graph.series.push(Series {
                                        label: if first { label.clone() } else { String::new() },
                                        points: data,
                                        slot,
                                        burn,
                                        ..Default::default()
                                    });
                                    first = false;
                                }
                            }
                        }
                        graph.label = if zero == 0 {
                            "State".into()
                        } else {
                            format!("State relative to {zero}")
                        };
                    }
                }
            }
            if gaps > 0 {
                graph.label.push_str(&format!(" · {gaps} breaks"))
            }
            self.plot = Some(graph);
        } else {
            src.raw = String::new();
            src.text = String::new();
            src.rows = Vec::new();
            src.pages = None;
            self.plot = Some(Box::new(src));
        }
        self.key = Some(key);
        Ok(())
    }
    pub fn page_size(&self) -> usize {
        if self.tab == 2 { 16 } else { 8 }
    }
}
pub fn use_index(task: &Request) -> bool {
    task.action == Action::Trace
        && task.format == Format::Json
        && task.options.keys().all(|s| {
            matches!(
                s.as_str(),
                "workspace-index"
                    | "thin"
                    | "filter"
                    | "recursive"
                    | "types"
                    | "missing"
                    | "until-state"
                    | "column-batch"
                    | "common-prefix"
            )
        })
}
fn clean_options(task: &mut Request) {
    task.format = Format::Json;
    task.output = None;
    task.options.retain(|k, _| {
        matches!(
            k.as_str(),
            "types"
                | "filter"
                | "missing"
                | "until-state"
                | "recursive"
                | "common-prefix"
                | "bandwidth"
                | "density-grid"
                | "bins"
                | "relative"
                | "legend"
                | "plot-font"
                | "title"
        )
    });
    if let Some(types) = task.opt("types") {
        let bindings = types
            .split(',')
            .filter(|s| {
                s.split_once('=')
                    .is_some_and(|(name, _)| task.columns.iter().any(|v| v == name))
            })
            .collect::<Vec<_>>()
            .join(",");
        if bindings.is_empty() {
            task.options.remove("types");
        } else {
            task.options.insert("types".into(), bindings);
        }
    }
}
impl Session {
    pub fn chart_request(&self, width: usize, export: bool) -> Result<Request> {
        let i = &self.inspector;
        let tab = i.tab;
        let names = self.selected();
        ensure!(!names.is_empty(), "Select a parameter in Traces");
        ensure!(
            tab != 2 || names.len() >= 2,
            "Select two or more parameters with Shift+↓ or Space"
        );
        let total = names.len();
        let mut r = self.request();
        let start = i
            .offset
            .min(total.saturating_sub(if tab == 2 { 2 } else { 1 }));
        r.columns = names.into_iter().skip(start).take(i.page_size()).collect();
        clean_options(&mut r);
        let n = r.columns.len();
        let m = r.inputs.len();
        let opt = &mut r.options;
        let panel = match tab {
            0 if n == 1 => "density",
            0 => "estimates",
            1 => STYLES[i.style],
            2 if n == 2 => "joint",
            2 => "correlation",
            _ => "trace",
        };
        opt.insert("panel".into(), panel.into());
        if tab == 0 && n == 1 {
            opt.insert("numeric-kde".into(), "true".into());
        }
        if tab == 3 && !i.hide_burnin {
            opt.insert("display-burnin".into(), "true".into());
        }
        let chain_color =
            tab >= 2 || (tab == 0 && n == 1) || (tab <= 1 && i.separate && (n == 1 || tab == 0));
        if chain_color
            && !r.flag("recursive")
            && self
                .view
                .rows
                .first()
                .and_then(|v| v["chains"].as_array())
                .is_none_or(|chains| chains.len() == m)
        {
            let slots = if self.scope.is_empty() {
                (1..=m).collect::<Vec<_>>()
            } else {
                self.scope.iter().map(|x| x + 1).collect()
            };
            r.options.insert(
                "plot-slots".into(),
                slots
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(","),
            );
        } else if tab == 1 {
            r.options
                .insert("plot-columns".into(), format!("{}/{total}", start + 1));
        }
        let opt = &mut r.options;
        if tab == 1 || tab == 0 && n > 1 {
            if !i.separate && m > 1 {
                opt.insert("pool-marginals".into(), "true".into());
            }
        } else if tab == 2 {
            if n == 2 {
                opt.insert("style".into(), "points".into());
            }
            opt.insert("independent".into(), "true".into());
            opt.remove("common-prefix");
        } else if !export {
            opt.insert("workspace".into(), "true".into());
            if n > 1 {
                opt.insert("workspace-columns".into(), "true".into());
            }
        }
        if !export {
            let pixels = if tab == 0 && n == 1 {
                4
            } else {
                width.clamp(4, 2048).min((45000 / (n * m).max(1)).max(4))
            };
            opt.insert("preview-width".into(), pixels.to_string());
        }
        Ok(r)
    }
}
impl App {
    pub fn schedule_plot(&mut self) {
        if !self.index
            || self.tab != Tab::Results
            || matches!(self.job, Some(Job::Export | Job::Preview))
        {
            return;
        }
        self.cancel_task();
        let limit = self.r.memory_limit / 32;
        self.inspector.retire(limit);
        self.inspector.message.clear();
        self.inspector.layer = 0;
        self.inspector.due = Some(Instant::now() + Duration::from_millis(55));
    }
    pub fn plot_now(&mut self) -> Result<()> {
        self.inspector.due = None;
        if self.tab != Tab::Results || !self.index || self.drag.is_some() {
            return Ok(());
        }
        let task = self.chart_request(usize::from(self.width) * 3, false)?;
        let key = serde_json::to_string(&task)?;
        if let Some(i) = self.inspector.previous.iter().position(|(k, _)| k == &key) {
            let (tag, plot) = self.inspector.previous.remove(i).unwrap();
            self.inspector.key = Some(tag);
            self.inspector.plot = Some(plot);
            return Ok(());
        }
        self.inspector.pending = Some(key);
        self.submit_linked(task, false)
    }
    pub fn export_plot(&mut self, path: &str) -> Result<()> {
        ensure!(
            self.index && self.tab == Tab::Results,
            "Open a Tracer parameter first"
        );
        let ext = path
            .rsplit_once('.')
            .map(|v| v.1.to_ascii_lowercase())
            .unwrap_or_default();
        ensure!(
            matches!(ext.as_str(), "pdf" | "svg"),
            "Choose a .pdf or .svg filename"
        );
        let mut task = self.chart_request(0, true)?;
        form::set(&mut task, &ext, path)?;
        self.submit_linked(task, true)
    }
    fn submit_linked(&mut self, task: Request, export: bool) -> Result<()> {
        ensure!(
            self.job != Some(Job::Export),
            "An export is already running"
        );
        let page = self
            .active
            .view
            .pages
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Run a preview first"))?;
        self.worker.linked_trace(task, page, export)?;
        self.job = Some(if export { Job::Export } else { Job::Plot });
        self.meter = Default::default();
        if export {
            self.status = "Exporting figure".into();
        }
        Ok(())
    }
}
