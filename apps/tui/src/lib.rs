//! The terminal keeps a small workspace per tool. A single latest-query
//! worker owns static analysis. Live observation has its own bounded mailbox.
mod controls;
mod editor;
mod form;
mod inspect;
mod picker;
pub mod progress;
mod result;
mod session;
mod ui;

use anyhow::{Result, ensure};
use controls::{Drag, Hit};
use crossterm::{
    event::{
        self, Event, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as Mod, MouseEventKind,
    },
    execute,
    terminal::*,
};
use editor::Editor;
use ratatui::{Terminal, backend::CrosstermBackend, layout::Rect};
use result::View;
use session::{Session, TOOLS};
use sophy_model::*;
use sophy_service::jobs::{Product, Worker};
use std::{
    cell::RefCell,
    ops::{Deref, DerefMut},
    path::Path,
    time::{Duration, Instant},
};

struct Screen;
impl Drop for Screen {
    fn drop(&mut self) {
        let _ = execute!(
            std::io::stdout(),
            event::DisableMouseCapture,
            event::DisableBracketedPaste,
            LeaveAlternateScreen,
            crossterm::cursor::Show
        );
        let _ = disable_raw_mode();
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Tab {
    Results,
    Settings,
    Raw,
    Command,
    Help,
    Home,
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Job {
    Preview,
    Plot,
    Export,
}
struct App {
    active: Session,
    saved: Vec<Session>,
    meter: progress::Meter,
    save: String,
    worker: Worker,
    monitor: Worker,
    job: Option<Job>,
    editing: Option<Editor>,
    picker: Option<picker::Picker>,
    edit_error: String,
    width: u16,
    height: u16,
    drag: Option<Drag>,
    targets: RefCell<Vec<(Rect, Hit)>>,
    mouse: bool,
    light: bool,
    reload: Option<String>,
}
impl Deref for App {
    type Target = Session;
    fn deref(&self) -> &Session {
        &self.active
    }
}
impl DerefMut for App {
    fn deref_mut(&mut self) -> &mut Session {
        &mut self.active
    }
}
impl App {
    fn new(r: Request, save: Option<&str>) -> Result<Self> {
        Ok(Self {
            active: Session::new(r),
            saved: vec![],
            meter: Default::default(),
            save: save.unwrap_or("sophy.json").into(),
            worker: Worker::interactive()?,
            monitor: Worker::spawn()?,
            job: None,
            editing: None,
            picker: None,
            edit_error: String::new(),
            width: 100,
            height: 30,
            drag: None,
            targets: RefCell::default(),
            mouse: true,
            light: false,
            reload: None,
        })
    }
    fn hit(&self, area: Rect, target: Hit) {
        if !area.is_empty() {
            self.targets.borrow_mut().push((area, target));
        }
    }
    fn cancel_task(&mut self) {
        if let Some(job) = self.job.take() {
            self.worker.cancel();
            if job != Job::Plot {
                self.status = "Cancelled".into();
            }
        }
        self.reload = None;
        self.inspector.due = None;
    }
    fn stop_watch(&mut self) {
        if self.watching {
            self.monitor.cancel();
            self.watching = false;
            self.paused = false;
        }
    }
    fn invalidate(&mut self) {
        self.cancel_task();
        self.stop_watch();
        self.reset_view();
    }
    fn start(&mut self, export: bool) -> Result<()> {
        ensure!(
            self.job != Some(Job::Export),
            "An export is already running"
        );
        let mut task = self.request();
        let mut index = false;
        if export {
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
        } else {
            task.output = None;
            for k in form::AUX {
                task.options.remove(*k);
            }
            if task.action == Action::Combine {
                task.format = Format::Json;
                task.options.insert("preview".into(), "true".into());
            }
            index = inspect::use_index(&task);
            if index {
                task.options.insert("workspace-index".into(), "true".into());
                task.options
                    .entry("column-batch".into())
                    .or_insert_with(|| "128".into());
            }
            if task.format == Format::Json
                && (task.action == Action::Demography || task.opt("panel").is_some())
                && sophy_service::specs(task.action)
                    .iter()
                    .any(|f| f.name == "preview-width")
            {
                task.options
                    .entry("preview-width".into())
                    .or_insert_with(|| (4 * self.width.clamp(8, 400)).to_string());
            }
            if task.action == Action::Monitor
                && task.opt("cutoffs").is_none()
                && task.opt("snapshots").is_none()
                && task.opt("elapsed-seconds").is_none()
            {
                task.options.insert("follow".into(), "true".into());
            }
        }
        sophy_service::validate(&task)?;
        ensure!(
            !task.inputs.iter().any(|p| p.as_os_str() == "-"),
            "TUI uses stdin for keys. Choose a file or pipe to the CLI"
        );
        self.cancel_task();
        self.go(Tab::Results);
        self.meter = Default::default();
        let id = if export {
            self.paused = self.watching;
            self.job = Some(Job::Export);
            if task.action == Action::Trace
                && let Some(page) = &self.active.view.pages
            {
                self.worker.linked_trace(task, page, true)?
            } else {
                self.worker.export(task)
            }
        } else {
            self.stop_watch();
            self.paused = false;
            self.reload = self.selected_column();
            self.inspector.clear();
            if task.action == Action::Monitor {
                self.watching = true;
                self.monitor.start(task, true)
            } else {
                self.job = Some(Job::Preview);
                self.index = index;
                self.worker.start(task, false)
            }
        };
        self.status = format!("Computing · request {id}");
        Ok(())
    }
    fn updated(&mut self, mut view: View) -> Result<()> {
        let old = self.view.page_index;
        if (self.index || self.r.action == Action::Analyse)
            && let Some(pages) = &mut view.pages
        {
            pages.group_small_table();
        }
        let count = view.pages.as_ref().map_or(0, |p| p.page_count());
        if count > 0 {
            view.page(old.min(count - 1))?;
        }
        let previous = self.reload.take();
        self.view = view;
        if self.sort.is_some() {
            self.sort_rows();
        }
        if self.tab == Tab::Results {
            self.scroll = previous
                .and_then(|name| {
                    self.visible_rows()
                        .iter()
                        .position(|&i| self.view.rows[i]["column"] == name)
                })
                .unwrap_or(0);
        }
        if self.index {
            self.schedule_plot();
        }
        Ok(())
    }
    fn receive(&mut self) -> Result<bool> {
        if self.picker.as_mut().is_some_and(|p| p.poll()) {
            return Ok(true);
        }
        if self.drag_scroll() {
            return Ok(true);
        }
        if self
            .inspector
            .due
            .is_some_and(|time| time <= Instant::now())
        {
            if let Err(e) = self.plot_now() {
                self.inspector.message = format!("{e:#}");
            }
            return Ok(true);
        }
        // Burn-in edits start a fresh observation asynchronously. A pause
        // arriving before its first frame must freeze that frame, never
        // discard the key or stop the mailbox before any data is visible.
        let live =
            self.watching && (!self.paused || self.view.live.is_none()) && self.job.is_none();
        let worker = if live { &self.monitor } else { &self.worker };
        if let Some(update) = worker.take() {
            let job = self.job.take();
            let time = update.elapsed.as_secs_f64() * 1000.;
            if job == Some(Job::Plot) {
                let result = match update.result {
                    Ok(Product::Result(p)) => self.inspector.take_result(p),
                    Ok(_) => Err(anyhow::anyhow!("Unexpected plot reply")),
                    Err(e) => Err(e),
                };
                if let Err(e) = result {
                    self.inspector.message = format!("{e:#}");
                }
                return Ok(true);
            }
            if live && update.result.is_err() {
                self.watching = false;
                self.paused = false;
            }
            match update.result? {
                Product::Result(p) => {
                    self.status = format!("Ready · {} bytes · {time:.1} ms", p.len_bytes());
                    self.updated(View {
                        pages: Some(p),
                        ..Default::default()
                    })?;
                }
                Product::Vector(_) => {
                    anyhow::bail!("Unexpected vector preview in terminal session")
                }
                Product::Written => {
                    self.status = format!(
                        "Exported · {time:.1} ms{}",
                        if self.watching {
                            " · view paused · p resumes"
                        } else {
                            ""
                        }
                    );
                    if self.index && self.inspector.needs_plot() {
                        self.schedule_plot();
                    }
                }
                Product::Live(f) => {
                    self.watching = self.r.opt("cutoffs").is_none()
                        && self.r.opt("elapsed-seconds").is_none()
                        && self.r.opt("snapshots").and_then(|s| s.parse().ok())
                            != Some(f.generation);
                    self.paused &= self.watching;
                    self.status = format!(
                        "{} · frame {} · {time:.1} ms",
                        if self.paused {
                            "View paused"
                        } else if self.watching {
                            "Watching"
                        } else {
                            "Snapshot"
                        },
                        f.generation
                    );
                    let selected = self.selected_column();
                    self.view.frame(f)?;
                    self.meter.last = Instant::now();
                    if self.tab == Tab::Raw {
                        self.view.raw = serde_json::to_string_pretty(&self.view.live)?;
                    }
                    if self.sort.is_some() {
                        self.sort_rows();
                    }
                    if let Some(s) = selected
                        && let Some(i) = self
                            .visible_rows()
                            .iter()
                            .position(|&j| self.view.rows[j]["column"] == s)
                    {
                        self.scroll = i;
                    }
                    self.sync_live();
                }
            }
            return Ok(true);
        }
        if (live || self.job.is_some())
            && let Some(p) = worker.progress()
        {
            self.meter.set(p);
        }
        if self.show_progress() && self.meter.last.elapsed() >= Duration::from_millis(125)
            || live
                && self.view.received.is_some()
                && self.meter.last.elapsed() >= Duration::from_secs(1)
        {
            self.meter.last = Instant::now();
            return Ok(true);
        }
        Ok(false)
    }
    fn show_progress(&self) -> bool {
        matches!(self.job, Some(Job::Preview | Job::Export))
            || self.watching && self.view.live.is_none() && !self.paused
    }
    fn export_config(&mut self) -> Result<()> {
        let mut request = self.request();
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
    fn error(&mut self, e: anyhow::Error) {
        if self.editing.is_some() {
            self.edit_error = format!("Error · {e:#}")
        } else {
            self.status = format!("Error · {e:#}")
        }
    }
    fn dispatch(&mut self, event: Event) -> Result<bool> {
        if self.picker.is_some() && self.editing.is_none() && !matches!(event, Event::Resize(..)) {
            return self.picker_event(event);
        }
        match event {
            Event::Key(key)
                if key.kind != KeyEventKind::Release
                    && (key.code == K::Enter
                        || key.code == K::Char('j') && key.modifiers.contains(Mod::CONTROL))
                    && self.editing.as_ref().is_some_and(Editor::paths) =>
            {
                let editor = self.editing.as_mut().unwrap();
                if key.modifiers.contains(Mod::CONTROL) {
                    editor.path_newline()
                } else {
                    editor.path_enter()
                }
            }
            Event::Key(key) => return self.input(key),
            Event::Paste(text) => {
                if let Some(e) = &mut self.editing {
                    e.paste(&text)?;
                    self.edit_error.clear()
                }
            }
            Event::Resize(w, h) => {
                let changed = self.width != w;
                self.width = w;
                self.height = h;
                self.drag = None;
                if changed {
                    self.schedule_plot();
                }
            }
            Event::Mouse(m) if self.mouse && self.editing.is_none() => self.mouse_input(m)?,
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
        event::EnableBracketedPaste,
        event::EnableMouseCapture
    )?;
    // Make the explicit --color selection authoritative even when the
    // launching shell exported NO_COLOR. Automatic mode honors the variable.
    crossterm::style::force_color_output(colors);
    let mut terminal = Terminal::new(CrosstermBackend::new(std::io::stdout()))?;
    (app.width, app.height) = size()?;
    if (!app.r.inputs.is_empty() || app.r.flag("services"))
        && let Err(e) = app.start(false)
    {
        app.error(e)
    }
    let mut dirty = true;
    let mut drawn = Instant::now();
    loop {
        match app.receive() {
            Ok(update) => dirty |= update,
            Err(e) => {
                app.error(e);
                dirty = true
            }
        }
        // In a terminal without bracketed paste hundreds of individual
        // characters can arrive together. Bound painting, never drop input.
        let burst = app.editing.as_ref().is_some_and(Editor::paths)
            && drawn.elapsed() < Duration::from_millis(16)
            && event::poll(Duration::ZERO)?;
        if dirty && !burst {
            terminal.draw(|f| {
                ui::draw(f, &app);
                if !colors {
                    for cell in &mut f.buffer_mut().content {
                        cell.fg = ratatui::style::Color::Reset;
                        cell.bg = ratatui::style::Color::Reset;
                    }
                }
            })?;
            drawn = Instant::now();
            dirty = false;
        }
        let busy = app.picker.as_ref().is_some_and(|p| p.waiting())
            || app.job.is_some()
            || app.watching && (!app.paused || app.view.live.is_none())
            || app.inspector.due.is_some()
            || app.drag.is_some();
        let pending = app.editing.as_ref().and_then(Editor::remaining);
        let interval = Duration::from_millis(if busy { 16 } else { 150 });
        let wait = pending.map_or(interval, |remaining| remaining.min(interval));
        if event::poll(wait)? {
            let e = event::read()?;
            if matches!(&e,Event::Mouse(m) if m.kind==MouseEventKind::Moved) {
                continue;
            }
            let captured = app.mouse;
            dirty = true;
            match app.dispatch(e) {
                Ok(true) => break,
                Ok(false) => {}
                Err(error) => app.error(error),
            }
            if app.mouse != captured {
                if app.mouse {
                    execute!(std::io::stdout(), event::EnableMouseCapture)?;
                } else {
                    execute!(std::io::stdout(), event::DisableMouseCapture)?;
                }
            }
        } else if app.editing.as_ref().and_then(Editor::remaining) == Some(Duration::ZERO) {
            // Commit a path list only after all queued lines are consumed.
            // This keeps pasted filenames out of the command dispatcher.
            if let Err(error) = app.commit() {
                app.error(error)
            }
            dirty = true;
        }
    }
    Ok(())
}
