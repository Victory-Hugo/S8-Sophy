//! A tool owns its request, cursor, projected rows and completed pages. The
//! worker is shared. Parking a tool never clones a potentially large spool.
use super::{App, Job, Tab, inspect::Inspector, result::View};
use serde_json::Value;
use sophy_model::*;
use std::{cell::Cell, collections::BTreeSet};

pub const TOOLS: [(Action, &str, &str); 7] = [
    (
        Action::Combine,
        "LogCombiner",
        "Merge logs or posterior trees",
    ),
    (Action::Trace, "Tracer", "Explore posterior distributions"),
    (
        Action::Annotate,
        "TreeAnnotator",
        "Summarize a posterior tree set",
    ),
    (Action::Analyse, "LogAnalyzer", "Compare log statistics"),
    (Action::Monitor, "Live Monitor", "Follow running chains"),
    (
        Action::Demography,
        "Demography",
        "Reconstruct population history",
    ),
    (
        Action::Treetrace,
        "TreeTrace",
        "Inspect topology diagnostics",
    ),
];
pub fn tool(action: Action) -> usize {
    TOOLS.iter().position(|(a, _, _)| *a == action).unwrap()
}

#[derive(Default)]
struct Position {
    scroll: usize,
    horizontal: usize,
    search: String,
}
pub struct Session {
    pub r: Request,
    pub view: View,
    pub tab: Tab,
    pub status: String,
    pub focus: usize,
    pub scroll: usize,
    pub horizontal: usize,
    pub search: String,
    pub zoom: usize,
    pub paused: bool,
    pub watching: bool,
    pub marked: BTreeSet<String>,
    order: Vec<String>,
    pub anchor: Option<usize>,
    pub low_ess: bool,
    pub sort: Option<(&'static str, bool)>,
    pub files: bool,
    pub file: usize,
    pub scope: BTreeSet<usize>,
    pub file_anchor: Option<usize>,
    pub index: bool,
    pub inspector: Inspector,
    pub form_filter: String,
    pub field_window: Cell<usize>,
    pub first: Cell<usize>,
    pub data_window: Cell<usize>,
    positions: [Position; 6],
}
impl Session {
    pub fn new(r: Request) -> Self {
        Self {
            r,
            view: View::default(),
            tab: Tab::Results,
            status: "Ready".into(),
            focus: 0,
            scroll: 0,
            horizontal: 0,
            search: String::new(),
            zoom: 1,
            paused: false,
            watching: false,
            marked: Default::default(),
            order: vec![],
            anchor: None,
            low_ess: false,
            sort: None,
            files: false,
            file: 0,
            scope: Default::default(),
            file_anchor: None,
            index: false,
            inspector: Default::default(),
            form_filter: String::new(),
            field_window: Cell::new(10),
            first: Cell::new(0),
            data_window: Cell::new(10),
            positions: Default::default(),
        }
    }
    pub fn go(&mut self, tab: Tab) {
        if self.tab == tab {
            return;
        }
        let p = &mut self.positions[self.tab as usize];
        p.scroll = self.scroll;
        p.horizontal = self.horizontal;
        p.search = std::mem::take(&mut self.search);
        let p = &mut self.positions[tab as usize];
        self.scroll = p.scroll;
        self.horizontal = p.horizontal;
        self.search = std::mem::take(&mut p.search);
        self.tab = tab;
    }
    pub fn toggle(&mut self, tab: Tab) {
        self.go(if self.tab == tab { Tab::Results } else { tab });
    }
    pub fn title(&self) -> &'static str {
        TOOLS[tool(self.r.action)].1
    }
    pub fn columns(&self) -> bool {
        matches!(
            self.r.action,
            Action::Analyse | Action::Trace | Action::Monitor
        ) && self
            .view
            .rows
            .first()
            .is_some_and(|v| v["column"].is_string())
    }
    pub fn visible_rows(&self) -> Vec<usize> {
        let filter = self.search.to_lowercase();
        self.view
            .rows
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let name = r["column"].as_str()?;
                if !filter.is_empty() && !name.to_lowercase().contains(&filter) {
                    return None;
                }
                if self.low_ess && !r["ess"].as_f64().is_some_and(|x| x < 200.) {
                    return None;
                }
                Some(i)
            })
            .collect()
    }
    pub fn lines(&self) -> Vec<&str> {
        let s = if self.tab == Tab::Raw {
            &self.view.raw
        } else {
            &self.view.text
        };
        if self.search.is_empty() {
            s.lines().collect()
        } else {
            let q = self.search.to_lowercase();
            s.lines()
                .filter(|line| line.to_lowercase().contains(&q))
                .collect()
        }
    }
    pub fn selected_row(&self) -> Option<&Value> {
        if self.tab != Tab::Results || !self.columns() {
            return None;
        }
        let i = *self.visible_rows().get(self.scroll)?;
        self.view.rows.get(i)
    }
    pub fn selected_column(&self) -> Option<String> {
        self.selected_row()?["column"].as_str().map(str::to_owned)
    }
    pub fn selected(&self) -> Vec<String> {
        if self.marked.is_empty() {
            self.selected_column().into_iter().collect()
        } else {
            self.order.clone()
        }
    }
    pub fn clear_selection(&mut self) {
        self.marked.clear();
        self.order.clear();
        self.anchor = None;
    }
    pub fn mark(&mut self, name: String) {
        if self.marked.remove(&name) {
            self.order.retain(|s| *s != name)
        } else {
            self.marked.insert(name.clone());
            self.order.push(name)
        }
    }
    pub fn range(&mut self, anchor: usize, row: usize, base: &[String]) {
        let visible = self.visible_rows();
        if visible.is_empty() {
            return;
        }
        let end = row.min(visible.len() - 1);
        let start = anchor.min(visible.len() - 1);
        self.scroll = end;
        self.order = base.to_vec();
        self.marked = self.order.iter().cloned().collect();
        for &i in &visible[start.min(end)..=start.max(end)] {
            if let Some(name) = self.view.rows[i]["column"].as_str()
                && self.marked.insert(name.to_owned())
            {
                self.order.push(name.into());
            }
        }
        self.anchor = Some(start);
    }
    pub fn sort_rows(&mut self) {
        let Some((field, reverse)) = self.sort else {
            return;
        };
        let selected = self
            .selected_row()
            .map(|r| (r["column"].clone(), r["chain"].clone()));
        self.view.rows.sort_by(|a, b| {
            let a = &a[field];
            let b = &b[field];
            let ord = if a.is_string() && b.is_string() {
                a.as_str().cmp(&b.as_str())
            } else {
                match (a.as_f64(), b.as_f64()) {
                    (Some(x), Some(y)) => x.total_cmp(&y),
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    _ => std::cmp::Ordering::Equal,
                }
            };
            if reverse { ord.reverse() } else { ord }
        });
        if self.view.live.is_none() {
            self.view.table();
        }
        self.scroll = selected
            .and_then(|(name, chain)| {
                self.visible_rows().iter().position(|i| {
                    self.view.rows[*i]["column"] == name && self.view.rows[*i]["chain"] == chain
                })
            })
            .unwrap_or(0);
        self.anchor = None;
    }
    pub fn command(&self) -> String {
        let mut request = self.request();
        if let Some(frame) = &self.view.live {
            match frame.replay(&request) {
                Ok(captured) => request = captured,
                Err(e) => return format!("Replay unavailable · {e}"),
            }
        }
        super::form::command(&request)
    }
    pub fn derived(&self, action: Action) -> Request {
        let mut r = self.request();
        let trees = matches!(r.action, Action::Annotate | Action::Treetrace)
            || r.action == Action::Combine && r.flag("trees");
        r.action = action;
        r.columns.clear();
        r.output = None;
        r.format = Format::Json;
        r.options.clear();
        if trees && action == Action::Combine {
            r.options.insert("trees".into(), "true".into());
        } else if trees != matches!(action, Action::Annotate | Action::Treetrace) {
            r.inputs.clear();
            r.chain_burnin.clear();
        }
        if r.compat == Compat::Tracer
            && matches!(
                action,
                Action::Combine | Action::Annotate | Action::Treetrace
            )
        {
            r.compat = Compat::Sophy
        }
        r
    }
    pub fn request(&self) -> Request {
        let mut task = self.r.clone();
        if !self.scope.is_empty() {
            task.inputs.clear();
            task.chain_burnin.clear();
            for &i in &self.scope {
                if let Some(path) = self.r.inputs.get(i) {
                    task.inputs.push(path.clone());
                    if let Some(rule) = self.r.chain_burnin.get(&(i + 1)) {
                        task.chain_burnin.insert(task.inputs.len(), *rule);
                    }
                }
            }
        }
        task
    }
    pub fn file_count(&self) -> usize {
        let n = self.r.inputs.len();
        n + usize::from(n > 1 && self.r.action == Action::Trace)
    }
    pub fn remove_file(&mut self, at: usize) {
        if at >= self.r.inputs.len() {
            return;
        }
        self.r.inputs.remove(at);
        self.r.chain_burnin = std::mem::take(&mut self.r.chain_burnin)
            .into_iter()
            .filter_map(|(i, v)| {
                if i == at + 1 {
                    None
                } else {
                    Some((i - usize::from(i > at + 1), v))
                }
            })
            .collect();
        self.scope.clear();
        self.file_anchor = None;
        self.file = at.min(self.r.inputs.len().saturating_sub(1));
        self.files &= !self.r.inputs.is_empty();
    }
    pub fn reset_position(&mut self) {
        if matches!(self.tab, Tab::Results | Tab::Raw) {
            self.scroll = 0;
            self.horizontal = 0;
        }
        self.positions[Tab::Results as usize] = Default::default();
        self.positions[Tab::Raw as usize] = Default::default();
        self.anchor = None;
    }
    pub fn reset_view(&mut self) {
        self.view = View::default();
        self.index = false;
        self.reset_position();
        self.clear_selection();
        self.inspector.clear();
        self.paused = false;
        self.watching = false;
        self.status = "Changed · Enter to run".into();
    }
}
impl App {
    pub fn switch(&mut self, action: Action) -> anyhow::Result<()> {
        if self.r.action == action {
            self.go(Tab::Results);
            return Ok(());
        }
        anyhow::ensure!(
            self.job != Some(Job::Export),
            "Wait for export or press Esc to cancel"
        );
        self.cancel_task();
        self.drag = None;
        let next = if let Some(i) = self.saved.iter().position(|s| s.r.action == action) {
            self.saved.swap_remove(i)
        } else {
            Session::new(self.derived(action))
        };
        self.saved.push(std::mem::replace(&mut self.active, next));
        if self.index && self.inspector.needs_plot() {
            self.schedule_plot()
        }
        Ok(())
    }
    pub fn cycle(&mut self, direction: isize) -> anyhow::Result<()> {
        let i = (tool(self.r.action) as isize + direction).rem_euclid(TOOLS.len() as isize);
        self.switch(TOOLS[i as usize].0)
    }
}
