//! Keyboard workspace. Analysis and file observation happen on the service worker.
mod form;
pub mod progress;
mod result;
mod ui;
use anyhow::{Result, ensure};
use crossterm::{
    event::{self, Event, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as Mod},
    execute,
    terminal::*,
};
use ratatui::{Terminal, backend::CrosstermBackend};
use result::View;
use sophy_model::*;
use sophy_service::jobs::{Product, Worker};
use std::{path::Path, time::Duration};

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            std::io::stdout(),
            event::DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = disable_raw_mode();
    }
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Results,
    Settings,
    Raw,
    Command,
    Help,
}
struct App {
    meter: progress::Meter,
    r: Request,
    save: String,
    worker: Worker,
    view: View,
    tab: Tab,
    status: String,
    editing: Option<(&'static str, String)>,
    focus: usize,
    scroll: usize,
    horizontal: usize,
    search: String,
    zoom: usize,
    paused: bool,
    running: bool,
    marked: std::collections::BTreeSet<String>,
}
impl App {
    fn new(r: Request, save: Option<&str>) -> Result<Self> {
        Ok(Self {
            meter: Default::default(),
            r,
            save: save.unwrap_or("sophy.json").into(),
            worker: Worker::spawn()?,
            view: View::default(),
            tab: Tab::Results,
            status: "Ready".into(),
            editing: None,
            focus: 0,
            scroll: 0,
            horizontal: 0,
            search: String::new(),
            zoom: 1,
            paused: false,
            running: false,
            marked: Default::default(),
        })
    }
    fn invalidate(&mut self) {
        self.worker.cancel();
        self.running = false;
        self.paused = false;
        self.view = View::default();
        self.scroll = 0;
        self.horizontal = 0;
        self.marked.clear();
        self.status = "Changed · Enter to run".into();
    }
    fn start(&mut self, export: bool) -> Result<()> {
        let mut task = self.r.clone();
        if !export {
            task.output = None;
            for k in form::AUX {
                task.options.remove(*k);
            }
            // Ask the core for a selection plan instead of spooling a copy of
            // a potentially terabyte-sized log just to populate the preview.
            if task.action == Action::Combine {
                task.format = Format::Json;
                task.options.insert("preview".into(), "true".into());
            }
            if task.format == Format::Json
                && (task.action == Action::Demography || task.opt("panel").is_some())
                && sophy_service::specs(task.action)
                    .iter()
                    .any(|f| f.name == "preview-width")
            {
                let width = crossterm::terminal::size()
                    .map_or(80, |s| s.0)
                    .clamp(8, 400);
                task.options
                    .entry("preview-width".into())
                    .or_insert_with(|| (4 * width).to_string());
            }
            if task.action == Action::Monitor
                && !task.options.contains_key("cutoffs")
                && !task.options.contains_key("snapshots")
            {
                task.options.insert("follow".into(), "true".into());
            }
        } else {
            if let Some(frame) = &self.view.live {
                task = frame.export_request(&task)?;
            }
            ensure!(
                task.output.is_some() || form::AUX.iter().any(|k| task.opt(k).is_some()),
                "Set output with o or configure an export path first"
            );
            ensure!(
                task.action != Action::Monitor
                    || !task.flag("follow")
                    || task.opt("snapshots").is_some(),
                "Choose a finite number of snapshots for file export"
            );
        }
        sophy_service::validate(&task)?;
        self.invalidate();
        self.meter = Default::default();
        let id = if export {
            self.worker.export(task)
        } else {
            self.worker.start(task, true)
        };
        self.running = true;
        self.status = format!("Computing · request {id}");
        self.tab = Tab::Results;
        Ok(())
    }
    fn receive(&mut self) -> Result<bool> {
        if self.paused {
            return Ok(false);
        }
        if let Some(update) = self.worker.take() {
            self.running = false;
            let time = update.elapsed.as_secs_f64() * 1000.;
            match update.result? {
                Product::Result(p) => {
                    self.status = format!("Ready · {} bytes · {time:.1} ms", p.len_bytes());
                    self.view.pages = Some(p);
                    self.view.page(0)?;
                }
                Product::Vector(_) => {
                    anyhow::bail!("unexpected vector preview in terminal session")
                }
                Product::Written => self.status = format!("Exported · {time:.1} ms"),
                Product::Live(f) => {
                    self.running = !self.r.options.contains_key("cutoffs")
                        && self.r.opt("snapshots").and_then(|s| s.parse().ok())
                            != Some(f.generation);
                    self.status = format!(
                        "{} · frame {} · {time:.1} ms",
                        if self.running { "Watching" } else { "Snapshot" },
                        f.generation
                    );
                    self.view.frame(f)?;
                }
            }
            return Ok(true);
        }
        if self.running
            && let Some(p) = self.worker.progress()
        {
            self.meter.set(p);
        }
        if self.running
            && self.view.live.is_none()
            && self.meter.last.elapsed() >= Duration::from_millis(125)
        {
            self.meter.last = std::time::Instant::now();
            return Ok(true);
        }
        Ok(false)
    }
    fn field(&self) -> Spec {
        let v = form::fields(&self.r);
        v[self.focus.min(v.len() - 1)]
    }
    fn edit(&mut self, key: &'static str) {
        self.editing = Some((
            key,
            if key == "search" {
                self.search.clone()
            } else {
                form::value(&self.r, key)
            },
        ))
    }
    fn export_config(&mut self) -> Result<()> {
        let mut request = self.r.clone();
        if let Some(frame) = &self.view.live {
            request = frame.replay(&request)?
        }
        atomic(Path::new(&self.save), |w| {
            Ok(serde_json::to_writer_pretty(w, &request)?)
        })?;
        self.status = format!(
            "sophy {} --config {}",
            request.action,
            form::shell_path(&self.save)
        );
        Ok(())
    }
    fn cycle(&mut self, direction: isize) {
        let names = Action::names();
        let current = names
            .iter()
            .position(|k| *k == self.r.action.to_string())
            .unwrap();
        self.r.action = names
            [(current as isize + direction).rem_euclid(names.len() as isize) as usize]
            .parse()
            .unwrap();
        self.focus = 0;
        self.r.options.clear();
        self.invalidate();
    }
    fn focus_by(&mut self, delta: isize) {
        if self.tab == Tab::Settings {
            let n = form::fields(&self.r).len();
            self.focus = (self.focus as isize + delta).rem_euclid(n as isize) as usize;
        } else {
            let n = if matches!(self.tab, Tab::Help | Tab::Command) {
                100
            } else {
                self.lines().len()
            };
            self.scroll = self
                .scroll
                .saturating_add_signed(delta)
                .min(n.saturating_sub(1));
        }
    }
    fn lines(&self) -> Vec<&str> {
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
    fn selected_column(&self) -> Option<String> {
        let selected = self.lines().get(self.scroll).copied()?;
        let index = self
            .view
            .text
            .lines()
            .position(|line| line.as_ptr() == selected.as_ptr())?
            .saturating_sub(1);
        self.view
            .rows
            .get(index)?
            .get("column")?
            .as_str()
            .map(str::to_owned)
    }
    fn input(&mut self, key: KeyEvent) -> Result<bool> {
        if key.kind == KeyEventKind::Release {
            return Ok(false);
        }
        let ctrl = key.modifiers.contains(Mod::CONTROL);
        if ctrl && key.code == K::Char('c') {
            return Ok(true);
        }
        if let Some((field, s)) = &mut self.editing {
            match key.code {
                K::Esc => self.editing = None,
                K::Enter => {
                    if *field == "search" {
                        self.search = s.clone();
                        self.scroll = 0
                    } else {
                        form::set(&mut self.r, field, s)?;
                        if *field == "output" || form::AUX.contains(field) {
                            self.status = "Destination updated · x to export".into();
                        } else {
                            self.invalidate()
                        }
                    }
                    self.editing = None;
                }
                K::Char('u') if ctrl => s.clear(),
                K::Char(c) => s.push(c),
                K::Backspace => {
                    s.pop();
                }
                _ => {}
            }
            return Ok(false);
        }
        match key.code {
            K::Char('q') => return Ok(true),
            K::Esc if self.running => {
                self.worker.cancel();
                self.running = false;
                self.paused = false;
                self.status = "Cancelled".into();
            }
            K::Esc => {
                self.tab = Tab::Results;
                self.search.clear();
                self.scroll = 0;
            }
            K::Char('c') => {
                self.r.compat = match self.r.compat {
                    Compat::Sophy => Compat::Beastx,
                    Compat::Beastx => Compat::Beast2,
                    Compat::Beast2
                        if matches!(
                            self.r.action,
                            Action::Analyse | Action::Trace | Action::Demography | Action::Monitor
                        ) =>
                    {
                        Compat::Tracer
                    }
                    _ => Compat::Sophy,
                };
                self.invalidate();
            }
            K::Char('b') => {
                self.r.burnin = Some(Burnin::Percent(if self.r.burn(1) == Burnin::Percent(0) {
                    10
                } else {
                    0
                }));
                self.invalidate()
            }
            K::Char('B') => self.edit("burnin"),
            K::Char('i') => self.edit("add"),
            K::Char('o') => self.edit("output"),
            K::Char('d') => {
                let n = self.r.inputs.len();
                if n > 0 {
                    self.r.inputs.pop();
                    self.r.chain_burnin.remove(&n);
                    self.invalidate();
                }
            }
            K::Char('v') => self.edit("column"),
            K::Char('/') => self.edit("search"),
            K::Char('p') if self.r.action == Action::Monitor => {
                self.paused = !self.paused;
                self.status = if self.paused {
                    "View paused · observation continues"
                } else {
                    "Watching"
                }
                .into();
            }
            K::Char('n') if self.view.live.is_some() => {
                self.view.next_parameter();
                self.status = format!("Chart · {}", self.view.label);
            }
            K::Char('g') if self.view.live.is_some() => {
                self.view.cycle_metric();
                self.status = if self.view.series.is_empty() {
                    format!(
                        "{} unavailable · set curve-every and supply enough samples",
                        self.view.label
                    )
                } else {
                    format!("Chart · {}", self.view.label)
                };
            }
            K::Char('a')
                if self.tab == Tab::Results
                    && matches!(self.r.action, Action::Trace | Action::Analyse) =>
            {
                let name = self
                    .selected_column()
                    .ok_or_else(|| anyhow::anyhow!("Select a parameter in the summary first"))?;
                self.r.action = Action::Trace;
                self.r.columns = vec![name];
                self.r.options.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "recursive" | "types" | "missing" | "common-prefix"
                    )
                });
                self.r.options.insert("panel".into(), "trace".into());
                self.r.format = Format::Json;
                self.r.output = None;
                self.start(false)?;
            }
            K::Char('e') => self.export_config()?,
            K::Char('x') => self.start(true)?,
            K::Char('r') => self.start(false)?,
            K::Tab | K::Char('f') => {
                self.tab = if self.tab == Tab::Settings {
                    Tab::Results
                } else {
                    Tab::Settings
                };
                self.scroll = 0;
            }
            K::Char('?') => {
                self.scroll = 0;
                self.tab = if self.tab == Tab::Help {
                    Tab::Results
                } else {
                    Tab::Help
                }
            }
            K::Char('!') => {
                self.scroll = 0;
                self.tab = if self.tab == Tab::Command {
                    Tab::Results
                } else {
                    Tab::Command
                }
            }
            K::Char('t') => {
                self.tab = if self.tab == Tab::Raw {
                    Tab::Results
                } else {
                    Tab::Raw
                };
                self.scroll = 0;
            }
            K::Char('+') => self.zoom = (self.zoom * 2).min(1024),
            K::Char('-') => self.zoom = (self.zoom / 2).max(1),
            K::Char('[') | K::Char(']') => {
                let at = if key.code == K::Char('[') {
                    self.view.page_index.saturating_sub(1)
                } else {
                    self.view.page_index + 1
                };
                self.view.page(at)?;
                self.scroll = 0;
            }
            K::Right if key.modifiers.contains(Mod::SHIFT) => self.horizontal += 8,
            K::Left if key.modifiers.contains(Mod::SHIFT) => {
                self.horizontal = self.horizontal.saturating_sub(8)
            }
            K::Right => self.cycle(1),
            K::Left => self.cycle(-1),
            K::Down | K::Char('j') => self.focus_by(1),
            K::Up | K::Char('k') => self.focus_by(-1),
            K::PageDown => self.focus_by(10),
            K::PageUp => self.focus_by(-10),
            K::Home => {
                self.scroll = 0;
                self.focus = 0;
                self.horizontal = 0
            }
            K::Char('s') => {
                let field = if self.r.action == Action::Annotate {
                    "support"
                } else if self.r.action == Action::Treetrace {
                    "max_difference"
                } else {
                    "ess"
                };
                self.view.rows.sort_by(|a, b| {
                    a[field]
                        .as_f64()
                        .unwrap_or(f64::INFINITY)
                        .total_cmp(&b[field].as_f64().unwrap_or(f64::INFINITY))
                });
                if field == "max_difference" {
                    self.view.rows.reverse()
                }
                self.view.table();
                self.scroll = 0;
            }
            K::Char(' ') if self.tab == Tab::Results => {
                if let Some(name) = self.selected_column() {
                    if !self.marked.remove(&name) {
                        self.marked.insert(name);
                    }
                    self.status = format!("{} columns marked · m to apply", self.marked.len());
                }
            }
            K::Char('m') => {
                self.r.columns = self.marked.iter().cloned().collect();
                self.invalidate()
            }
            K::Enter if self.tab == Tab::Settings => {
                let s = self.field();
                if s.value.is_empty() {
                    let val = if self.r.flag(s.name) { "false" } else { "true" };
                    form::set(&mut self.r, s.name, val)?;
                    self.invalidate()
                } else {
                    self.edit(s.name)
                }
            }
            K::Enter => self.start(false)?,
            _ => {}
        }
        Ok(false)
    }
}
pub fn run(r: Request, save: Option<&str>) -> Result<()> {
    run_colored(
        r,
        save,
        std::env::var_os("NO_COLOR").is_none_or(|v| v.is_empty()),
    )
}
pub fn run_colored(r: Request, save: Option<&str>, colors: bool) -> Result<()> {
    use std::io::IsTerminal;
    ensure!(
        std::io::stdin().is_terminal() && std::io::stdout().is_terminal(),
        "tui requires a terminal on stdin and stdout"
    );
    let mut app = App::new(r, save)?;
    enable_raw_mode()?;
    let _guard = Screen;
    execute!(
        std::io::stdout(),
        EnterAlternateScreen,
        event::EnableBracketedPaste
    )?;
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;
    if (!app.r.inputs.is_empty() || app.r.flag("services"))
        && let Err(e) = app.start(false)
    {
        app.status = format!("Error · {e:#}")
    }
    let mut dirty = true;
    loop {
        match app.receive() {
            Ok(update) => dirty |= update,
            Err(e) => {
                app.status = format!("Error · {e:#}");
                dirty = true
            }
        }
        if dirty {
            terminal.draw(|f| {
                ui::draw(f, &app);
                if !colors {
                    for cell in &mut f.buffer_mut().content {
                        cell.fg = ratatui::style::Color::Reset;
                        cell.bg = ratatui::style::Color::Reset;
                    }
                }
            })?;
            dirty = false;
        }
        if event::poll(Duration::from_millis(if app.running { 16 } else { 150 }))? {
            dirty = true;
            match event::read()? {
                Event::Key(key) => match app.input(key) {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(e) => app.status = format!("Error · {e:#}"),
                },
                Event::Paste(text) => {
                    if let Some((_, s)) = &mut app.editing {
                        s.push_str(text.trim_end())
                    }
                }
                _ => {}
            }
        }
    }
    Ok(())
}
