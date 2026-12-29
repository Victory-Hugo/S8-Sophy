//! File and parameter pickers share selection semantics. Scans never block
//! terminal input. Cancelled scans cannot publish to a replacement picker.
use super::*;
use anyhow::Context as _;
use crossterm::event::MouseButton;
use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver},
    },
    thread,
};

static SCANS: AtomicUsize = AtomicUsize::new(0);
struct Permit;
impl Drop for Permit {
    fn drop(&mut self) {
        SCANS.fetch_sub(1, Ordering::AcqRel);
    }
}
pub struct Entry {
    pub name: String,
    pub value: String,
    pub dir: bool,
}
struct Scan {
    cancel: Arc<AtomicBool>,
    reply: Receiver<Result<Vec<Entry>>>,
}
impl Drop for Scan {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
pub struct Picker {
    pub field: &'static str,
    pub folder: PathBuf,
    pub entries: Vec<Entry>,
    pub selected: Vec<String>,
    pub cursor: usize,
    pub query: String,
    pub typing: bool,
    pub message: String,
    scan: Option<Scan>,
}
impl Picker {
    pub fn add_paths(&mut self, text: &str) -> Result<()> {
        let paths = form::paths(text)?;
        ensure!(!paths.is_empty(), "Choose at least one file");
        for path in paths {
            let s = path.to_string_lossy().into_owned();
            if !self.selected.contains(&s) {
                self.selected.push(s)
            }
        }
        self.message = "Paths added · Enter to apply".into();
        Ok(())
    }
    pub fn waiting(&self) -> bool {
        self.scan.is_some()
    }
    pub fn visible(&self) -> Vec<usize> {
        let q = self.query.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, x)| q.is_empty() || x.name.to_lowercase().contains(&q))
            .map(|(i, _)| i)
            .collect()
    }
    fn load(&mut self, r: Request) -> Result<()> {
        self.scan = None;
        self.cursor = 0;
        self.entries.clear();
        self.message.clear();
        self.query.clear();
        self.typing = false;
        let before = SCANS.fetch_add(1, Ordering::AcqRel);
        let permit = Permit;
        ensure!(before < 2, "Previous folder scan is stopping · retry");
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let (tx, rx) = mpsc::sync_channel(1);
        let folder = self.folder.clone();
        let existing = self.selected.clone();
        let names = self.field == "column";
        thread::Builder::new()
            .name("sophy-header".into())
            .spawn(move || {
                let _guard = permit;
                let result = (|| -> Result<Vec<Entry>> {
                    if names {
                        return Ok(sophy_service::session::parameter_names(&r)?
                            .into_iter()
                            .map(|name| Entry {
                                value: name.clone(),
                                name,
                                dir: false,
                            })
                            .collect());
                    }
                    // Keep spelling from the request when revisiting a relative
                    // input through its absolute folder. This also preserves
                    // per-file overrides in the request.
                    let here = std::env::current_dir()?;
                    let selected: std::collections::HashMap<_, _> =
                        existing.iter().map(|s| (here.join(s), s)).collect();
                    let mut list = vec![];
                    let mut bytes = 0u64;
                    for entry in fs::read_dir(&folder).context("Cannot read folder")? {
                        if stop.load(Ordering::Acquire) {
                            return Ok(vec![]);
                        }
                        let item = entry?;
                        let Some(name) = item.file_name().to_str().map(str::to_owned) else {
                            continue;
                        };
                        if name.starts_with('.') || name.chars().any(char::is_control) {
                            continue;
                        }
                        let kind = item.file_type()?;
                        let path = item.path();
                        let dir = kind.is_dir() || kind.is_symlink() && path.is_dir();
                        if !dir && !(kind.is_file() || kind.is_symlink() && path.is_file()) {
                            continue;
                        }
                        let value = selected
                            .get(&here.join(&path))
                            .map(|s| (*s).clone())
                            .unwrap_or_else(|| {
                                path.strip_prefix(".")
                                    .unwrap_or(&path)
                                    .to_string_lossy()
                                    .into_owned()
                            });
                        bytes += 128 + value.len() as u64 + name.len() as u64;
                        ensure!(
                            bytes < r.memory_limit.min(64 << 20),
                            "Directory exceeds the selection budget · paste exact paths with i"
                        );
                        list.push(Entry { name, value, dir });
                    }
                    list.sort_by(|a, b| b.dir.cmp(&a.dir).then_with(|| a.name.cmp(&b.name)));
                    Ok(list)
                })();
                let _ = tx.send(result);
            })?;
        self.scan = Some(Scan { cancel, reply: rx });
        Ok(())
    }
    pub fn poll(&mut self) -> bool {
        let Some(scan) = &self.scan else { return false };
        let result = match scan.reply.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return false,
            Err(_) => Err(anyhow::anyhow!("Folder reader closed")),
            Ok(v) => v,
        };
        self.scan = None;
        match result {
            Ok(entries) => {
                self.entries = entries;
                self.cursor = self
                    .entries
                    .iter()
                    .position(|e| !e.dir && self.selected.contains(&e.value))
                    .or_else(|| self.entries.iter().position(|e| !e.dir))
                    .unwrap_or(0);
            }
            Err(e) => self.message = format!("{e:#}"),
        }
        true
    }
    fn toggle(&mut self, idx: usize) {
        let s = &self.entries[idx].value;
        if let Some(pos) = self.selected.iter().position(|x| x == s) {
            self.selected.remove(pos);
        } else {
            self.selected.push(s.clone());
        }
    }
}
impl App {
    pub fn browse(&mut self, field: &'static str) -> Result<()> {
        let r = self.request();
        if field == "column"
            && (r.inputs.is_empty()
                || matches!(r.action, Action::Annotate | Action::Treetrace)
                || r.flag("trees"))
        {
            self.edit("column");
            return Ok(());
        }
        let dir = self
            .r
            .inputs
            .last()
            .and_then(|p| p.parent())
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."))
            .to_owned();
        let selected = if field == "column" {
            self.r.columns.clone()
        } else {
            self.r
                .inputs
                .iter()
                .map(|x| x.to_string_lossy().into_owned())
                .collect()
        };
        let mut p = Picker {
            field,
            folder: dir,
            selected,
            entries: vec![],
            cursor: 0,
            query: String::new(),
            typing: false,
            scan: None,
            message: String::new(),
        };
        p.load(r)?;
        self.picker = Some(p);
        Ok(())
    }
    fn apply_picker(&mut self, all: bool) -> Result<()> {
        let p = self.picker.as_ref().unwrap();
        let mut updated = self.r.clone();
        let text = if all {
            "[]".to_owned()
        } else {
            serde_json::to_string(&p.selected)?
        };
        let field = p.field;
        if text == form::value(&self.r, field) {
            self.picker = None;
            return Ok(());
        }
        form::set(&mut updated, field, &text)?;
        self.picker = None;
        let run =
            (self.watching || self.index || self.tab == Tab::Results) && !updated.inputs.is_empty();
        self.invalidate();
        if field == "inputs" {
            self.file = 0;
            self.files = false;
            self.scope.clear();
            self.file_anchor = None;
        }
        self.r = updated;
        self.search.clear();
        self.low_ess = false;
        if run {
            self.start(false)?
        }
        Ok(())
    }
    pub fn picker_event(&mut self, event: Event) -> Result<bool> {
        let key = match event {
            Event::Key(e) if e.kind != KeyEventKind::Release => e,
            Event::Mouse(m) => match m.kind {
                MouseEventKind::ScrollUp => KeyEvent::new(K::Up, Mod::NONE),
                MouseEventKind::ScrollDown => KeyEvent::new(K::Down, Mod::NONE),
                MouseEventKind::Down(MouseButton::Left) => {
                    let hit = self.at(m.column, m.row);
                    match hit {
                        Some(Hit::Unpick(i)) => {
                            let p = self.picker.as_mut().unwrap();
                            if i < p.selected.len() {
                                p.selected.remove(i);
                            }
                            return Ok(false);
                        }
                        Some(Hit::Pick(pos)) => {
                            self.picker.as_mut().unwrap().cursor = pos;
                            KeyEvent::new(K::Char(' '), Mod::NONE)
                        }
                        Some(Hit::Key(code)) => KeyEvent::new(code, Mod::NONE),
                        _ => return Ok(false),
                    }
                }
                _ => return Ok(false),
            },
            Event::Paste(text) => {
                let p = self.picker.as_mut().unwrap();
                if p.typing {
                    p.query.push_str(text.trim());
                    p.cursor = 0;
                } else if p.field == "inputs" {
                    p.add_paths(&text)?;
                } else {
                    let mut r = Request::default();
                    form::set(&mut r, "column", text.trim())?;
                    p.selected = r.columns;
                }
                return Ok(false);
            }
            _ => return Ok(false),
        };
        let ctrl = key.modifiers.contains(Mod::CONTROL);
        if ctrl && key.code == K::Char('c') {
            return Ok(true);
        }
        let p = self.picker.as_mut().unwrap();
        if p.typing {
            match key.code {
                K::Esc => {
                    p.query.clear();
                    p.cursor = 0;
                    p.typing = false
                }
                K::Enter => p.typing = false,
                K::Backspace => {
                    p.query.pop();
                    p.cursor = 0;
                }
                K::Char(c) if !ctrl => {
                    p.query.push(c);
                    p.cursor = 0;
                }
                _ => {}
            }
            return Ok(false);
        }
        let ids = p.visible();
        let focused = ids.get(p.cursor).copied();
        let last = ids.len().saturating_sub(1);
        let files = p.field == "inputs";
        let request = &self.active.r;
        match key.code {
            K::Esc => self.picker = None,
            K::Char('/') => p.typing = true,
            K::Up | K::Char('k') => p.cursor = p.cursor.saturating_sub(1),
            K::Down | K::Char('j') => p.cursor = (p.cursor + 1).min(last),
            K::Home => p.cursor = 0,
            K::End => p.cursor = last,
            K::PageDown => p.cursor = (p.cursor + 10).min(last),
            K::PageUp => p.cursor = p.cursor.saturating_sub(10),
            K::Left | K::Backspace if files => {
                if p.folder == Path::new(".") || p.folder.file_name().is_none() {
                    p.folder = std::path::absolute(&p.folder)?;
                }
                if p.folder.ends_with("..") {
                    p.folder.push("..");
                } else {
                    p.folder.pop();
                }
                if p.folder.as_os_str().is_empty() {
                    p.folder.push(".");
                }
                p.load(request.clone())?;
            }
            K::Char('A') if !files => self.apply_picker(true)?,
            K::Char('c') | K::Char('u') if !ctrl || key.code == K::Char('u') => p.selected.clear(),
            K::Char('a') if ctrl => {
                for i in ids {
                    let e = &p.entries[i];
                    if !e.dir && !p.selected.contains(&e.value) {
                        p.selected.push(e.value.clone())
                    }
                }
            }
            K::Char('i') if files => {
                self.edit("add");
            }
            K::Delete => {
                p.selected.pop();
            }
            K::Char('e') => {
                let field = p.field;
                let text = serde_json::to_string(&p.selected)?;
                self.picker = None;
                self.edit(field);
                self.editing = Some(Editor::new(field, text))
            }
            K::Char(' ') | K::Right | K::Enter
                if focused.is_some_and(|i| p.entries[i].dir) && !ctrl =>
            {
                p.folder = PathBuf::from(&p.entries[focused.unwrap()].value);
                p.load(request.clone())?;
            }
            K::Char(' ') => {
                if let Some(i) = focused {
                    p.toggle(i);
                    p.cursor = (p.cursor + 1).min(last);
                }
            }
            K::Enter | K::Char('s') => {
                if files
                    && p.selected.is_empty()
                    && !ctrl
                    && key.code == K::Enter
                    && let Some(i) = focused
                    && !p.entries[i].dir
                {
                    p.toggle(i)
                }
                self.apply_picker(false)?;
            }
            _ => {}
        }
        Ok(false)
    }
}
