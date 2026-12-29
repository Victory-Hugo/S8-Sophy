use super::*;
use crossterm::event::{MouseButton, MouseEvent};
use ratatui::layout::Position;
use sophy_model::Action::*;

#[derive(Copy, Clone)]
pub enum Hit {
    Key(K),
    Pick(usize),
    Unpick(usize),
    Column(usize, u16, u16),
    File(usize),
    Chain(usize),
    Field(usize),
    Sort(&'static str),
    Tool(Action),
}
pub struct Drag {
    anchor: usize,
    base: Vec<String>,
    top: u16,
    bottom: u16,
    edge: isize,
    next: Instant,
}
impl App {
    pub fn fields(&self) -> Vec<Spec> {
        let mut v = form::fields(&self.r);
        if !self.form_filter.is_empty() {
            let q = self.form_filter.to_lowercase();
            v.retain(|s| s.name.contains(&q) || s.help.to_lowercase().contains(&q));
        }
        v
    }
    pub fn edit(&mut self, key: &'static str) {
        let initial = match key {
            "search" => self.search.clone(),
            "setting" => self.form_filter.clone(),
            "burn-in" => self.r.burn(self.file + 1).to_string(),
            "figure" | "add" => String::new(),
            _ => form::value(&self.r, key),
        };
        self.edit_error.clear();
        self.editing = Some(Editor::new(key, initial))
    }
    pub(super) fn commit(&mut self) -> Result<()> {
        let e = self.editing.as_mut().unwrap();
        let key = e.key;
        let text = e.submit()?;
        let mut refresh = false;
        let selected = self.selected_column();
        match key {
            "add" if self.picker.is_some() => self.picker.as_mut().unwrap().add_paths(&text)?,
            "search" => {
                self.search = text;
                self.scroll = 0;
                self.horizontal = 0;
                self.anchor = None;
                self.files = false;
                if self.columns() && self.tab == Tab::Results {
                    self.clear_selection();
                    self.change_plot()
                }
            }
            "setting" => {
                self.form_filter = text;
                self.focus = 0;
            }
            "figure" => self.export_plot(&text)?,
            "burn-in" => {
                let n = self.file + 1;
                ensure!(n <= self.r.inputs.len(), "Select a chain first");
                if text.is_empty() {
                    self.r.chain_burnin.remove(&n);
                } else {
                    self.r.chain_burnin.insert(n, text.parse()?);
                }
                refresh = self.index || self.watching;
                self.invalidate();
            }
            _ => {
                if key == "inputs" && text == form::value(&self.r, key) {
                    self.editing = None;
                    return Ok(());
                }
                let mut updated = self.r.clone();
                form::set(&mut updated, key, &text)?;
                if key == "chain-burnin"
                    && !updated.inputs.is_empty()
                    && !updated.flag("recursive")
                    && !updated.flag("discover")
                    && updated.opt("particle-dir").is_none()
                    && updated.compat != Compat::Beastx
                {
                    updated.validate_chain_count(updated.inputs.len())?;
                }
                if matches!(key, "inputs" | "add") {
                    self.file = updated.inputs.len().saturating_sub(1);
                    self.scope.clear();
                    self.file_anchor = None;
                    self.files &= !updated.inputs.is_empty();
                }
                self.r = updated;
                if key == "output" || form::AUX.contains(&key) {
                    self.status = "Destination updated · x to export".into();
                } else {
                    refresh = (self.index || self.watching)
                        && self.tab == Tab::Results
                        && matches!(key, "burnin" | "add");
                    self.invalidate();
                }
            }
        }
        self.editing = None;
        self.edit_error.clear();
        if refresh {
            self.start(false)?;
            self.reload = selected;
        }
        Ok(())
    }
    fn edit_field(&mut self) -> Result<()> {
        let all = self.fields();
        let Some(s) = all.get(self.focus) else {
            anyhow::bail!("No settings match · / to search")
        };
        if matches!(s.name, "inputs" | "column") {
            return self.browse(s.name);
        }
        if s.value.is_empty() {
            let val = if self.r.flag(s.name) { "false" } else { "true" };
            form::set(&mut self.r, s.name, val)?;
            self.invalidate()
        } else {
            self.edit(s.name)
        }
        Ok(())
    }
    fn file_select(&mut self, i: usize, ctrl: bool, shift: bool) -> Result<()> {
        self.files = true;
        let old = self.file;
        self.file = i.min(self.file_count().saturating_sub(1));
        if self.r.action != Trace || self.r.inputs.len() < 2 {
            return Ok(());
        }
        if i >= self.r.inputs.len() {
            self.scope.clear();
            self.file_anchor = None;
        } else if shift {
            let anchor = self.file_anchor.unwrap_or(old).min(self.r.inputs.len() - 1);
            if !ctrl {
                self.scope.clear()
            }
            self.scope.extend(anchor.min(i)..=anchor.max(i));
            self.file_anchor = Some(anchor);
        } else {
            if !ctrl {
                self.scope.clear();
            }
            if !self.scope.insert(i) {
                self.scope.remove(&i);
            }
            self.file_anchor = Some(i);
        }
        // Retain the column cursor if available in the newly selected set.
        self.clear_selection();
        self.start(false)
    }
    pub fn sync_live(&mut self) {
        if self.view.live.is_some()
            && let Some(i) = self.selected_row().and_then(|p| p["index"].as_u64())
        {
            self.view.parameter = i as usize;
            self.view.live_series();
        }
    }
    fn live_chain(&mut self, chain: usize) {
        let selected = self.selected_column();
        self.view.live_chain = chain;
        self.view.live_table();
        self.sort_rows();
        self.scroll = selected
            .and_then(|name| {
                self.visible_rows()
                    .iter()
                    .position(|&i| self.view.rows[i]["column"] == name)
            })
            .unwrap_or(0);
        self.sync_live();
    }
    fn change_plot(&mut self) {
        self.sync_live();
        self.inspector.offset = 0;
        self.zoom = 1;
        self.schedule_plot();
    }
    fn focus_by(&mut self, delta: isize, shift: bool) {
        let moved =
            |i: usize, len: usize| i.saturating_add_signed(delta).min(len.saturating_sub(1));
        match self.tab {
            Tab::Settings => {
                let n = self.fields().len();
                if n > 0 {
                    self.focus = moved(self.focus, n);
                }
            }
            Tab::Results if self.files => self.file = moved(self.file, self.file_count()),
            Tab::Results if self.columns() => {
                let old = self.scroll;
                let new = moved(old, self.visible_rows().len());
                if shift {
                    self.active
                        .range(self.active.anchor.unwrap_or(old), new, &[]);
                } else {
                    self.scroll = new;
                    if self.anchor.is_some() {
                        self.clear_selection()
                    }
                }
                self.change_plot()
            }
            Tab::Home => {
                self.scroll = moved(self.scroll, TOOLS.len());
            }
            _ => {
                let n = match self.tab {
                    Tab::Help => ui::HELP.lines().count() * 3,
                    Tab::Command => self.command().len(),
                    _ => self.lines().len(),
                };
                self.scroll = moved(self.scroll, n)
            }
        }
    }
    fn sort_by(&mut self, key: &'static str) {
        let desc = match self.sort {
            Some((k, last)) if k == key => !last,
            _ => key == "max_difference",
        };
        self.sort = Some((key, desc));
        self.sort_rows();
        self.status = format!(
            "Sorted by {key} · {}",
            if desc { "descending" } else { "ascending" }
        );
        self.schedule_plot();
    }
    fn plot_tab(&mut self, i: usize) -> Result<()> {
        ensure!(self.r.action == Trace, "Open Tracer with 2");
        self.go(Tab::Results);
        self.files = false;
        self.inspector.tab = i;
        if !self.index {
            ensure!(!self.r.inputs.is_empty(), "Open a log with i");
            // Explicit --panel requests still have their own exact mode.
            // F1–F4 temporarily open the inspector over the same inputs.
            let mut task = self.request();
            task.format = Format::Json;
            task.output = None;
            task.options.retain(|k, _| {
                matches!(
                    k.as_str(),
                    "recursive"
                        | "types"
                        | "filter"
                        | "missing"
                        | "until-state"
                        | "common-prefix"
                        | "column-batch"
                )
            });
            task.options.insert("workspace-index".into(), "true".into());
            sophy_service::validate(&task)?;
            self.cancel_task();
            self.index = true;
            self.inspector.clear();
            self.meter = Default::default();
            self.job = Some(Job::Preview);
            self.worker.start(task, false);
            self.status = "Computing parameter summaries".into();
        } else {
            self.change_plot();
        }
        Ok(())
    }
    fn open_trace(&mut self) -> Result<()> {
        let name = self
            .selected_column()
            .ok_or_else(|| anyhow::anyhow!("Select a parameter first"))?;
        if self.r.action == Analyse {
            let task = self.derived(Trace);
            self.switch(Trace)?;
            if self.r.inputs != task.inputs
                || self.r.burnin != task.burnin
                || self.r.chain_burnin != task.chain_burnin
                || self.r.thin != task.thin
                || self.r.compat != task.compat
            {
                // Keep the existing Tracer workspace intact on a conflicting drill-down.
                self.switch(Analyse)?;
                anyhow::bail!("Tracer has a different selection · press 2 to open it")
            }
        }
        self.go(Tab::Results);
        self.clear_selection();
        self.search.clear();
        self.low_ess = false;
        if let Some(pos) = self
            .visible_rows()
            .iter()
            .position(|&n| self.view.rows[n]["column"] == name)
        {
            self.scroll = pos;
        }
        self.plot_tab(3)?;
        if self.job == Some(Job::Preview) {
            self.reload = Some(name)
        }
        Ok(())
    }
    fn page(&mut self, next: bool) -> Result<()> {
        let at = if next {
            self.view.page_index + 1
        } else {
            self.view.page_index.saturating_sub(1)
        };
        let old = self.view.page_index;
        self.view.page(at)?;
        if old != self.view.page_index {
            if self.sort.is_some() {
                self.sort_rows();
            }
            self.scroll = 0;
            self.anchor = None;
            self.change_plot();
        }
        Ok(())
    }
    pub fn input(&mut self, key: KeyEvent) -> Result<bool> {
        if key.kind == KeyEventKind::Release {
            return Ok(false);
        }
        let ctrl = key.modifiers.intersects(Mod::CONTROL | Mod::SUPER);
        let shift = key.modifiers.contains(Mod::SHIFT);
        if ctrl && key.code == K::Char('c') || self.editing.is_none() && key.code == K::Char('q') {
            return Ok(true);
        }
        if self.editing.is_some() {
            self.edit_error.clear();
            match key.code {
                K::Esc => self.editing = None,
                K::Enter => self.commit()?,
                _ => self.editing.as_mut().unwrap().apply(key)?,
            }
            return Ok(false);
        }
        if self.job == Some(Job::Export) && key.code != K::Esc {
            anyhow::bail!("Export in progress · Esc cancels")
        }
        let params = self.tab == Tab::Results && self.columns() && !self.files;
        let chart = self.tab == Tab::Results && self.index;
        match key.code {
            K::Esc
                if self.job == Some(Job::Export)
                    || self.tab == Tab::Results
                        && (self.job == Some(Job::Preview)
                            || self.watching
                                && !self.files
                                && self.search.is_empty()
                                && !self.low_ess
                                && self.marked.is_empty()
                                && self.drag.is_none()) =>
            {
                self.cancel_task();
                self.stop_watch();
                self.status = "Cancelled".into();
            }
            K::Esc if self.tab == Tab::Settings && !self.form_filter.is_empty() => {
                self.form_filter.clear();
                self.focus = 0
            }
            K::Esc if self.tab != Tab::Results => self.go(Tab::Results),
            K::Esc if self.files => self.files = false,
            K::Esc => {
                self.drag = None;
                self.search.clear();
                self.low_ess = false;
                self.clear_selection();
                self.scroll = 0;
                self.horizontal = 0;
                self.change_plot();
            }
            K::Char('a') if ctrl && params => {
                let n = self.visible_rows().len();
                if n > 0 {
                    self.active.range(0, n - 1, &[]);
                    self.scroll = 0;
                    self.anchor = Some(0);
                }
                self.status = format!("{} marked on this page · m to apply", self.marked.len());
                self.change_plot()
            }
            K::Char('f') if ctrl => self.search_input(),
            K::Char('M') => {
                self.mouse = !self.mouse;
                self.drag = None;
                self.status = if self.mouse {
                    "Mouse enabled · M for terminal selection"
                } else {
                    "Mouse off · select text normally · M to restore"
                }
                .into();
            }
            K::Char('L') => self.light = !self.light,
            K::Char('0' | 'h') => {
                self.toggle(Tab::Home);
                if self.tab == Tab::Home {
                    self.scroll = session::tool(self.r.action);
                }
            }
            K::Char(c @ '1'..='7') => self.switch(TOOLS[c as usize - '1' as usize].0)?,
            K::Char('c') => {
                self.r.compat = match self.r.compat {
                    Compat::Sophy => Compat::Beastx,
                    Compat::Beastx => Compat::Beast2,
                    Compat::Beast2
                        if matches!(self.r.action, Analyse | Trace | Demography | Monitor) =>
                    {
                        Compat::Tracer
                    }
                    _ => Compat::Sophy,
                };
                self.invalidate()
            }
            K::Char('b') => {
                self.r.burnin = Some(Burnin::Percent(
                    if self.r.burnin.unwrap_or(Burnin::Percent(10)) == Burnin::Percent(0) {
                        10
                    } else {
                        0
                    },
                ));
                self.invalidate();
                if !self.r.chain_burnin.is_empty() {
                    self.status = "Changed · individual overrides remain · Enter to run".into();
                }
            }
            K::Char('B')
                if self.tab == Tab::Results && self.files && self.file < self.r.inputs.len() =>
            {
                self.edit("burn-in")
            }
            K::Char('B') => self.edit("burnin"),
            K::Char('o') if ctrl => self.browse("inputs")?,
            K::Insert => self.browse("inputs")?,
            K::Char('i') => self.edit("add"),
            K::Char('o') => self.edit("output"),
            K::Char('X') if chart => self.edit("figure"),
            K::Char('d') => {
                let at = if self.files {
                    self.file
                } else {
                    self.r.inputs.len().saturating_sub(1)
                };
                ensure!(at < self.r.inputs.len(), "Select a file to remove");
                self.remove_file(at);
                self.invalidate();
            }
            K::Char('v') => self.browse("column")?,
            K::Char('/') => self.search_input(),
            K::Char('p') if self.r.action == Monitor => {
                ensure!(self.watching, "Press r to start observation");
                self.paused = !self.paused;
                self.status = if self.paused && self.view.live.is_none() {
                    "Pausing after the first snapshot"
                } else if self.paused {
                    "View paused · observation continues"
                } else {
                    "Watching"
                }
                .into();
            }
            K::Char('n') if self.view.live.is_some() => {
                if self.columns() && self.tab == Tab::Results {
                    self.scroll = (self.scroll + 1) % self.visible_rows().len().max(1);
                    self.sync_live();
                } else {
                    self.view.next_parameter();
                }
                self.status = format!("Chart · {}", self.view.label);
            }
            K::Char('C') if self.view.live.is_some() && params => {
                let n = self.view.live.as_ref().unwrap().chains.len();
                if n > 1 {
                    self.live_chain((self.view.live_chain + 1) % (n + 1));
                }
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
            K::Char('a') if params && self.r.action != Monitor => self.open_trace()?,
            K::Char('e') => self.export_config()?,
            K::Char('x') => self.start(true)?,
            K::Char('r') => self.start(false)?,
            K::Tab | K::BackTab | K::Char('f') => self.toggle(Tab::Settings),
            K::Char('?') => self.toggle(Tab::Help),
            K::Char('!') => self.toggle(Tab::Command),
            K::Char('t') => {
                self.toggle(Tab::Raw);
                if self.tab == Tab::Raw && self.view.live.is_some() {
                    self.view.raw = serde_json::to_string_pretty(&self.view.live)?;
                }
            }
            K::Char('+') => self.zoom = (self.zoom * 2).min(1024),
            K::Char('-') => self.zoom = (self.zoom / 2).max(1),
            K::Char('[' | ']') => self.page(key.code == K::Char(']'))?,
            K::Right if shift => self.horizontal = self.horizontal.saturating_add(8),
            K::Left if shift => self.horizontal = self.horizontal.saturating_sub(8),
            K::Right => self.cycle(1)?,
            K::Left => self.cycle(-1)?,
            K::Down | K::Char('j') => self.focus_by(1, shift),
            K::Up | K::Char('k') => self.focus_by(-1, shift),
            K::PageDown | K::PageUp => {
                let n = if self.tab == Tab::Settings {
                    self.field_window.get()
                } else {
                    self.data_window.get()
                };
                self.focus_by(
                    if key.code == K::PageUp {
                        -(n as isize)
                    } else {
                        n as isize
                    },
                    shift,
                )
            }
            K::Home | K::End => {
                self.horizontal = 0;
                self.focus_by(
                    if key.code == K::Home {
                        isize::MIN
                    } else {
                        isize::MAX
                    },
                    shift,
                )
            }
            K::Char('s') if self.tab == Tab::Results && !self.view.rows.is_empty() => {
                self.sort_by(match self.r.action {
                    Annotate => "support",
                    Treetrace => "max_difference",
                    _ => "ess",
                });
            }
            K::Char('l') if params => {
                self.low_ess = !self.low_ess;
                self.scroll = 0;
                self.clear_selection();
                self.change_plot()
            }
            K::Char(' ') if params => {
                if let Some(name) = self.selected_column() {
                    self.mark(name);
                    self.anchor = None;
                    self.status = format!("{} columns marked · m to apply", self.marked.len());
                    self.change_plot()
                }
            }
            K::Char('A') if matches!(self.r.action, Trace | Analyse | Monitor) => {
                self.r.columns.clear();
                self.invalidate();
                if !self.r.inputs.is_empty() {
                    self.start(false)?;
                }
            }
            K::Char('m') if params => {
                ensure!(
                    !self.marked.is_empty(),
                    "Mark parameters with Space or Shift+↓ first"
                );
                self.r.columns = self.selected();
                self.invalidate();
                if self.r.action == Monitor {
                    self.start(false)?;
                }
            }
            K::F(1..=4) if self.r.action == Trace => {
                if let K::F(i) = key.code {
                    self.plot_tab(usize::from(i) - 1)?;
                }
            }
            K::F(6) | K::Char('I') if !self.r.inputs.is_empty() => {
                self.go(Tab::Results);
                self.files = !self.files;
                self.file = self.file.min(self.file_count().saturating_sub(1));
            }
            K::Char('D') if chart => self.inspector.detail = !self.inspector.detail,
            K::Char('g') if chart && self.inspector.tab == 1 => {
                self.inspector.style = (self.inspector.style + 1) % inspect::STYLES.len();
                self.change_plot();
            }
            K::Char('g') if chart && self.inspector.tab == 3 => {
                self.inspector.hide_burnin = !self.inspector.hide_burnin;
                self.change_plot();
            }
            K::Char('g') if chart && self.inspector.tab == 2 => {
                self.inspector.layer = self.inspector.layer.wrapping_add(1);
            }
            K::Char('G') if self.tab == Tab::Results => {
                self.inspector.layer = self.inspector.layer.wrapping_add(1);
            }
            K::Char('C') if chart => {
                self.inspector.separate = !self.inspector.separate;
                self.change_plot();
            }
            K::Char(',' | '.') if chart => {
                let size = self.inspector.page_size();
                self.inspector.offset = if key.code == K::Char(',') {
                    self.inspector.offset.saturating_sub(size)
                } else if self.inspector.offset + size < self.selected().len() {
                    self.inspector.offset + size
                } else {
                    self.inspector.offset
                };
                self.schedule_plot();
            }
            K::Enter if self.tab == Tab::Settings => self.edit_field()?,
            K::Enter if self.tab == Tab::Home => self.switch(TOOLS[self.scroll.min(6)].0)?,
            K::Enter | K::Char(' ')
                if self.tab == Tab::Results && self.files && self.r.action == Trace =>
            {
                self.file_select(self.file, ctrl, shift)?;
                self.files = false;
            }
            K::Enter => self.start(false)?,
            _ => {}
        }
        if self.index
            && self.tab == Tab::Results
            && self.job.is_none()
            && self.inspector.needs_plot()
            && self.inspector.message.is_empty()
        {
            self.schedule_plot()
        }
        Ok(false)
    }
    fn search_input(&mut self) {
        if self.tab == Tab::Settings {
            self.edit("setting")
        } else {
            if self.tab != Tab::Raw {
                self.go(Tab::Results);
            }
            self.edit("search")
        }
    }
}
impl App {
    pub fn at(&self, x: u16, y: u16) -> Option<Hit> {
        self.targets
            .borrow()
            .iter()
            .rev()
            .find(|(rect, _)| rect.contains(Position::new(x, y)))
            .map(|x| x.1)
    }
    fn drag_to(&mut self, y: u16, hit: Option<Hit>) {
        let Some(drag) = &mut self.drag else { return };
        drag.edge = if y <= drag.top {
            -1
        } else if y >= drag.bottom {
            1
        } else {
            0
        };
        if let Some(Hit::Column(row, ..)) = hit {
            self.active.range(drag.anchor, row, &drag.base);
        }
    }
    pub fn drag_scroll(&mut self) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        if drag.edge == 0 || Instant::now() < drag.next {
            return false;
        }
        drag.next = Instant::now() + Duration::from_millis(54);
        let old = self.active.scroll;
        self.active.range(
            drag.anchor,
            old.saturating_add_signed(drag.edge),
            &drag.base,
        );
        old != self.active.scroll
    }
    pub fn mouse_input(&mut self, event: MouseEvent) -> Result<()> {
        use MouseEventKind::*;
        let hit = self.at(event.column, event.row);
        let ctrl = event.modifiers.intersects(Mod::CONTROL | Mod::SUPER);
        let shift = event.modifiers.contains(Mod::SHIFT);
        if self.job == Some(Job::Export) {
            return Ok(());
        }
        match event.kind {
            Up(MouseButton::Left) => {
                if self.drag.take().is_some() {
                    self.change_plot();
                }
            }
            Drag(MouseButton::Left) => self.drag_to(event.row, hit),
            ScrollUp | ScrollDown => {
                match hit {
                    Some(Hit::File(_)) => self.files = true,
                    Some(Hit::Column(..)) => self.files = false,
                    _ => {}
                }
                self.focus_by(if event.kind == ScrollUp { -3 } else { 3 }, shift);
            }
            Down(MouseButton::Left) => match hit {
                Some(Hit::Key(k)) => {
                    self.input(KeyEvent::new(k, Mod::empty()))?;
                }
                Some(Hit::Tool(action)) => self.switch(action)?,
                Some(Hit::Field(i)) => {
                    if self.focus == i {
                        self.edit_field()?
                    } else {
                        self.focus = i
                    }
                }
                Some(Hit::File(i)) => self.file_select(i, ctrl, shift)?,
                Some(Hit::Chain(i)) => {
                    self.files = false;
                    self.live_chain(if self.view.live_chain == i { 0 } else { i });
                }
                Some(Hit::Sort(k)) => self.sort_by(k),
                Some(Hit::Pick(_) | Hit::Unpick(_)) => {}
                Some(Hit::Column(row, top, bottom)) => {
                    self.files = false;
                    if self.job == Some(Job::Plot) {
                        self.cancel_task();
                    }
                    self.inspector.due = None;
                    let base = if ctrl && !self.marked.is_empty() {
                        self.selected()
                    } else {
                        vec![]
                    };
                    let anchor = if shift {
                        self.anchor.unwrap_or(self.scroll)
                    } else {
                        row
                    };
                    let old = self.selected_column();
                    self.scroll = row;
                    if shift {
                        self.active.range(anchor, row, &base);
                    } else if ctrl {
                        if self.marked.is_empty()
                            && let Some(v) = old
                        {
                            self.mark(v)
                        }
                        if let Some(name) = self.selected_column() {
                            self.mark(name)
                        }
                    } else {
                        self.clear_selection();
                    }
                    self.anchor = Some(anchor);
                    self.drag = Some(self::Drag {
                        anchor,
                        base,
                        top,
                        bottom,
                        edge: 0,
                        next: Instant::now(),
                    });
                }
                None => {}
            },
            _ => {}
        }
        Ok(())
    }
}
