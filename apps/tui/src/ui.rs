//! Terminal rendering uses the same tool names and figure ink as the
//! desktop. Hit regions are emitted with the cells that own them.
mod charts;
#[cfg(test)]
mod tests;
mod workspace;
use super::{App, Hit, K, TOOLS, Tab, View, form, inspect, session};
#[cfg(test)]
use charts::series_color;
use charts::{chain_color, draw_chart};
use ratatui::{
    prelude::*,
    widgets::{Block, BorderType, Paragraph, Wrap},
};
use sophy_model::Action;
use std::path::Path;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

const BG: Color = Color::Rgb(9, 28, 35);
const NAVY: Color = Color::Rgb(15, 40, 49);
const PANEL: Color = Color::Rgb(18, 46, 54);
const SELECTED: Color = Color::Rgb(24, 75, 81);
const RULE: Color = Color::Rgb(55, 90, 99);
const TEAL: Color = Color::Rgb(117, 222, 216);
const BLUE: Color = Color::Rgb(110, 194, 242);
const VIOLET: Color = Color::Rgb(175, 188, 246);
const INK: Color = Color::Rgb(228, 243, 245);
const MUTED: Color = Color::Rgb(158, 188, 197);
const GOLD: Color = Color::Rgb(242, 190, 95);
pub(super) const HELP: &str = "WORKSPACE
1–7 / ← →   Change tool        0        Home
Insert      Choose files       F6 / I   Files ↔ results
i / d       Paste / remove     v        Choose parameters
Tab         Settings           Enter    Run / edit
c           Compatibility      r        Refresh
B           Burn-in            b        0% / 10%
Esc         Cancel / back      q        Quit
M           Mouse on / off     L        Light / dark

PARAMETERS
↑ ↓         Move one row       PgUp/Dn  Move one page
/           Find in results or settings
Ctrl-U      Clear input        Esc      Discard edit
Ctrl-A/E    Start / end        Ctrl-W   Erase word
Paste a JSON list or one path per line into an empty input.
Use F6, ↑ ↓, B to change burn-in for a single file.

TRACER
F1–F4       Estimates / Marginal Density / Joint-Marginal / Trace
Space       Mark column        m        Apply marked columns
Shift+↑ ↓   Extend selection   Ctrl-A   Select visible page
Mouse       Drag a range       Ctrl/Shift-click add / extend
s / l       Sort / low ESS     a        Open focused trace
C           Pool / separate    D        Detail
g           Chart style / matrix chain / show burn-in
G           Next page of box plots or intervals
, .         Plot page          + -      Zoom into latest
[ ]         Data page          Shift+← →  Pan text
n           Live parameter     p        Pause / resume view
g           Live Trace / ESS / R-hat (set curve-every)
C / G       Live table chain / next group of chains

EXPORT
t           Raw result         !        Equivalent POSIX command
e           Save replay        o        Output destination
x           Export request     X        Export current SVG or PDF
?           Toggle help        M        Allow terminal text selection

Sophy v0.0.1  ·  Summaries of Phylogenies
Tracer 1.7.2  ·  BEAST X 10.6.0  ·  BEAST.base and BEAST.app 2.7.8";

fn light(c: Color) -> Color {
    match c {
        BG => Color::Rgb(235, 244, 244),
        NAVY => Color::Rgb(222, 237, 238),
        PANEL => Color::Rgb(248, 253, 253),
        SELECTED => Color::Rgb(185, 226, 224),
        RULE => Color::Rgb(145, 180, 183),
        INK => Color::Rgb(19, 47, 58),
        TEAL => Color::Rgb(0, 94, 91),
        MUTED => Color::Rgb(58, 91, 99),
        BLUE => Color::Rgb(16, 92, 149),
        VIOLET => Color::Rgb(78, 65, 151),
        GOLD => Color::Rgb(145, 78, 10),
        Color::LightRed => Color::Rgb(162, 6, 67),
        x => x,
    }
}
fn row(a: Rect, y: usize) -> Rect {
    let offset = (y.min(a.height as usize)) as u16;
    Rect::new(a.x, a.y + offset, a.width, u16::from(offset < a.height))
}
fn inset(a: Rect, x: usize, w: usize) -> Rect {
    let dx = x.min(a.width as usize) as u16;
    Rect::new(
        a.x + dx,
        a.y,
        w.min((a.width - dx) as usize) as u16,
        a.height,
    )
}
fn fit(s: &str, w: usize) -> String {
    let norm = s.replace(char::is_control, " ");
    let s = norm.as_str();
    if s.width() <= w {
        return s.into();
    }
    if w < 2 {
        return "…".repeat(w);
    }
    let mut head = String::new();
    let mut tail = String::new();
    let last = w.saturating_sub(1).div_ceil(3);
    for g in s.graphemes(true).rev() {
        if tail.width() + g.width() > last {
            break;
        }
        tail.insert_str(0, g)
    }
    for g in s.graphemes(true) {
        if head.width() + g.width() + tail.width() + 1 > w {
            break;
        }
        head.push_str(g)
    }
    format!("{head}…{tail}")
}
fn panel(f: &mut Frame, a: Rect, title: &str, active: bool) -> Rect {
    if a.height <= 2 || a.width < 5 {
        return a;
    }
    let block = Block::bordered()
        .border_type(BorderType::Rounded)
        .bg(PANEL)
        .border_style(if active { TEAL } else { RULE })
        .title(Span::styled(
            format!(" {title} "),
            Style::new().fg(if active { TEAL } else { INK }).bold(),
        ));
    let inside = block.inner(a);
    f.render_widget(block, a);
    inside
}
fn item(f: &mut Frame, a: Rect, app: &App, title: &str, active: bool, hit: Hit) {
    if a.is_empty() {
        return;
    }
    let style = if active {
        Style::new().bg(SELECTED).fg(TEAL).bold()
    } else {
        Style::new().fg(MUTED)
    };
    f.render_widget(Paragraph::new(title).style(style), a);
    app.hit(a, hit);
}
fn side(f: &mut Frame, area: Rect, app: &App) {
    f.render_widget(Block::default().bg(NAVY), area);
    let step = if area.height >= 25 { 2 } else { 1 };
    let part = |y| row(area, y);
    item(
        f,
        part(0),
        app,
        "  0   Home",
        app.tab == Tab::Home,
        Hit::Key(K::Char('0')),
    );
    for (i, &(action, title, _)) in TOOLS.iter().enumerate() {
        let live =
            action == Action::Monitor && (app.watching || app.saved.iter().any(|s| s.watching));
        let active = app.r.action == action && app.tab != Tab::Home;
        let label = format!(
            "{} {}  {title}{}",
            if active { "▎" } else { " " },
            i + 1,
            if live { " ●" } else { "" }
        );
        item(
            f,
            part((i + 1) * step),
            app,
            &label,
            active,
            Hit::Tool(action),
        );
    }
    let h = area.height as usize;
    for (offset, k, label, tab) in [
        (4, 't', "Raw output", Tab::Raw),
        (3, '!', "Command", Tab::Command),
        (2, '?', "Help", Tab::Help),
        (1, 'f', "Settings", Tab::Settings),
    ] {
        let key = if k == 'f' {
            "Tab".into()
        } else {
            format!(" {k} ")
        };
        item(
            f,
            part(h - offset),
            app,
            &format!(" {key} {label}"),
            app.tab == tab,
            Hit::Key(K::Char(k)),
        );
    }
}
fn header(f: &mut Frame, a: Rect, app: &App, rail: bool) {
    let burn = app
        .r
        .burnin
        .map(|v| v.to_string())
        .unwrap_or_else(|| "default".into());
    let n = app.r.inputs.len();
    let label = if app.tab == Tab::Home {
        "Home"
    } else {
        app.title()
    };
    let mut spans = vec![
        if rail {
            "  ◇  Sophy  0.0.1  "
        } else {
            " ◇ Sophy "
        }
        .bg(TEAL)
        .fg(BG)
        .bold(),
        format!("  {label}  ").fg(INK).bold(),
        app.r.compat.to_string().fg(GOLD),
        format!(
            "   burn {burn}   {n} input{}",
            if n == 1 { "" } else { "s" }
        )
        .fg(MUTED),
    ];
    if !app.r.chain_burnin.is_empty() {
        spans.push(format!("  · {} overrides", app.r.chain_burnin.len()).fg(BLUE));
    }
    if !app.scope.is_empty() {
        spans.push(format!("  · {} active", app.scope.len()).fg(TEAL));
    }
    f.render_widget(Paragraph::new(Line::from(spans)).bg(NAVY), a);
    app.hit(
        inset(a, 0, if rail { 18 } else { 9 }),
        Hit::Key(K::Char('0')),
    );
    if a.width >= 110 {
        let w = if app.r.chain_burnin.is_empty() && app.scope.is_empty() {
            42
        } else {
            26
        };
        let pos = a.width as usize - w;
        for (x, n, key, title) in [
            (0, 8, 'i', " + Add "),
            (8, 9, 'r', " Reload "),
            (17, 9, 'x', " Export "),
            (26, 8, 'L', if app.light { " Dark " } else { " Light " }),
            (34, 8, '?', " Help "),
        ] {
            if x + n <= w {
                item(
                    f,
                    inset(a, pos + x, n),
                    app,
                    title,
                    false,
                    Hit::Key(if key == 'i' { K::Insert } else { K::Char(key) }),
                );
            }
        }
    }
}
fn home(f: &mut Frame, a: Rect, app: &App) {
    let body = panel(f, a, "Sophy   /   Tools", false);
    let start = if body.height >= 12 {
        f.render_widget(
            Line::from(vec![
                "  Summaries of Phylogenies".fg(TEAL).bold(),
                "    Select a tool or press 1–7".fg(MUTED),
            ]),
            row(body, 0),
        );
        2
    } else {
        0
    };
    let first = app
        .scroll
        .saturating_sub((body.height as usize).saturating_sub(start + 1));
    for (i, &(action, title, description)) in TOOLS.iter().enumerate().skip(first) {
        let at = row(
            body,
            start + (i - first) * if body.height >= 18 { 2 } else { 1 },
        );
        let label = format!(
            " {}  {}  {title:16}  {description}",
            if app.scroll == i { "›" } else { " " },
            i + 1
        );
        item(f, at, app, &label, app.scroll == i, Hit::Tool(action));
    }
}
fn settings(f: &mut Frame, a: Rect, app: &App) {
    let all = app.fields();
    let [content, desc] = Layout::vertical([
        Constraint::Min(1),
        Constraint::Length(a.height.saturating_sub(6).min(4)),
    ])
    .areas(a);
    let inner = panel(
        f,
        content,
        &format!(
            "Parameters · {}/{}   / Find   Enter Edit  {}",
            (app.focus + 1).min(all.len()),
            all.len(),
            app.form_filter
        ),
        true,
    );
    let n = inner.height.max(1) as usize;
    app.field_window.set(n);
    let first = app
        .focus
        .saturating_sub(n / 2)
        .min(all.len().saturating_sub(n));
    let w = inner.width as usize;
    let key_width = (w / 3).clamp(10, 26);
    for (i, s) in all.iter().enumerate().skip(first).take(n) {
        let val = match s.name {
            "column" if app.r.columns.is_empty() => {
                if app.r.action == Action::Monitor {
                    "All numeric columns  ·  Enter to choose".into()
                } else {
                    "All columns  ·  Enter to choose".into()
                }
            }
            "column" => app.r.columns.join(", "),
            "inputs" => {
                let n = app.r.inputs.len();
                let name = app
                    .r
                    .inputs
                    .first()
                    .and_then(|p| p.file_name())
                    .and_then(|x| x.to_str())
                    .unwrap_or("");
                format!(
                    "{} file{}  ·  Enter to choose  ·  {}",
                    n,
                    if n == 1 { "" } else { "s" },
                    if n > 0 { name } else { "i to paste paths" }
                )
            }
            "memory-limit" | "temp-limit" => {
                let n = if s.name == "memory-limit" {
                    app.r.memory_limit
                } else {
                    app.r.temp_limit
                };
                if n.is_multiple_of(1 << 20) {
                    format!("{} MiB", n >> 20)
                } else {
                    format!("{n} bytes")
                }
            }
            _ => form::value(&app.r, s.name),
        };
        let mut value = if val.is_empty() {
            if s.value.is_empty() { "off" } else { "default" }
        } else {
            &val
        };
        if value == "true" {
            value = "on";
        }
        let active = i == app.focus;
        let at = row(inner, i - first);
        let style = if active {
            Style::new().fg(TEAL).bg(SELECTED).bold()
        } else {
            Style::new().fg(INK)
        };
        let typ = if w > 72 {
            format!("{:>14}  ", s.value)
        } else {
            String::new()
        };
        let field = format!(
            "{} {:key_width$}",
            if active { "›" } else { " " },
            fit(s.name, key_width)
        );
        let available = w.saturating_sub(field.width() + typ.width() + 2);
        let entry = Line::from(vec![
            Span::raw(field),
            typ.fg(MUTED),
            Span::styled(
                format!("  {}", fit(value, available)),
                if value == "default" || value == "off" {
                    Style::new().fg(MUTED)
                } else {
                    Style::new().fg(BLUE)
                },
            ),
        ]);
        f.render_widget(Paragraph::new(entry).style(style), at);
        app.hit(at, Hit::Field(i));
    }
    if let Some(s) = all.get(app.focus) {
        f.render_widget(
            Paragraph::new(format!(" {}  {}  {}", s.name, s.value, s.help))
                .wrap(Wrap { trim: false })
                .fg(MUTED),
            desc,
        );
    } else {
        f.render_widget(
            Paragraph::new(" No matching settings · Esc clears the filter").fg(GOLD),
            inner,
        );
    }
}
fn footer(f: &mut Frame, footer: Rect, hint: Rect, app: &App) {
    if app.edit_error.is_empty() && app.editing.as_ref().is_some_and(|e| e.key == "add") {
        f.render_widget(
            Line::from(" Paste one or more paths, one per line. Enter adds files · Esc cancels")
                .fg(TEAL),
            footer,
        );
    } else if app.show_progress() && app.edit_error.is_empty() {
        let m = &app.meter;
        let width = footer.width as usize;
        let label = m.label(width);
        let stage = &m.event.stage;
        let bars = width.saturating_sub(stage.len() + label.len() + 6).min(40);
        let active = m.ratio().map_or(0, |v| (v * bars as f64).floor() as usize);
        let mut line = vec![format!(" {stage}  ").fg(TEAL).bold()];
        if let Some(_fraction) = m.ratio() {
            line.push("━".repeat(active).fg(BLUE));
            line.push("━".repeat(bars - active).fg(Color::DarkGray));
        } else if bars > 0 {
            let i = (m.elapsed().as_millis() / 125) as usize % bars;
            line.extend([
                "━".repeat(i).fg(Color::DarkGray),
                "━".fg(BLUE),
                "━".repeat(bars - i - 1).fg(Color::DarkGray),
            ]);
        }
        line.push(format!("  {label}").fg(MUTED));
        f.render_widget(Line::from(line), footer);
    } else {
        let text = if app.edit_error.is_empty() {
            &app.status
        } else {
            &app.edit_error
        };
        let color = if text.starts_with("Error") {
            Color::LightRed
        } else if text.starts_with("Ready") || text.starts_with("Exported") {
            TEAL
        } else {
            GOLD
        };
        let age = app.view.received.map_or(0, |at| at.elapsed().as_secs());
        let suffix = if age >= 2 && app.watching && !app.paused && text.starts_with("Watching") {
            format!(" · last update {age}s ago")
        } else {
            String::new()
        };
        f.render_widget(
            Paragraph::new(format!(" {text}{suffix}"))
                .fg(color)
                .bg(NAVY),
            footer,
        );
    }
    if app.picker.is_some() && app.editing.is_none() {
        f.render_widget(
            Line::from(" Space  select   Enter  apply   /  find   Esc  cancel").fg(TEAL),
            hint,
        )
    } else if let Some(e) = &app.editing {
        let n = e.preceding_lines();
        let prefix = if n > 0 {
            format!(" {} +{n} › ", e.key)
        } else {
            format!(" {} › ", e.key)
        };
        let room = (hint.width as usize).saturating_sub(prefix.width());
        let (value, at) = e.visible(room);
        f.set_cursor_position((
            hint.x + (prefix.width() + at).min(hint.width as usize - 1) as u16,
            hint.y,
        ));
        f.render_widget(
            Paragraph::new(Line::from(vec![prefix.fg(TEAL).bold(), value.fg(INK)])).bg(SELECTED),
            hint,
        );
    } else {
        let items: &[(&str, &str)] = if hint.width < 68 {
            &[("Tab", "edit"), ("?", "help"), ("q", "quit")]
        } else if app.tab == Tab::Settings {
            &[
                ("↑↓", "move"),
                ("Enter", "edit"),
                ("/", "find"),
                ("Tab", "back"),
                ("e", "save"),
                ("!", "command"),
                ("?", "help"),
            ]
        } else if app.files {
            &[
                ("↑↓", "file"),
                ("B", "burn-in"),
                ("Ins", "files"),
                ("i", "paste"),
                ("d", "remove"),
                ("Enter", "select"),
                ("F6", "back"),
                ("?", "help"),
            ]
        } else if app.r.action == Action::Monitor && app.watching {
            &[
                ("p", "pause"),
                ("n", "next"),
                ("g", "chart"),
                ("v", "columns"),
                ("C", "chain"),
                ("Ins", "files"),
                ("B", "burn-in"),
                ("e", "replay"),
                ("x", "export"),
                ("?", "help"),
                ("q", "quit"),
            ]
        } else if app.index {
            &[
                ("F1–4", "view"),
                ("F6", "files"),
                ("/", "find"),
                ("l", "low ESS"),
                ("D", "detail"),
                ("g", "style"),
                ("X", "figure"),
                ("?", "help"),
                ("q", "quit"),
            ]
        } else {
            &[
                ("Enter", "run"),
                ("Tab", "fields"),
                ("Ins", "files"),
                ("i", "paste"),
                ("B", "burn-in"),
                ("t", "raw"),
                ("e", "save"),
                ("x", "export"),
                ("?", "help"),
                ("q", "quit"),
            ]
        };
        let spans = items
            .iter()
            .flat_map(|(k, t)| [format!(" {k} ").fg(TEAL).bold(), format!("{t} ").fg(MUTED)])
            .collect::<Vec<_>>();
        f.render_widget(Line::from(spans), hint);
    }
}
pub(super) fn draw(f: &mut Frame, app: &App) {
    app.targets.borrow_mut().clear();
    let a = f.area();
    if a.width < 24 || a.height < 6 {
        f.render_widget(Paragraph::new("Sophy · resize\nq quit"), a);
        return;
    }
    f.render_widget(Block::default().bg(BG).fg(INK), a);
    let rail = a.width >= 106 && a.height >= 19;
    let [title, nav, body, status, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(u16::from(!rail)),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(a);
    header(f, title, app, rail);
    let main = if rail {
        let [tools, main] =
            Layout::horizontal([Constraint::Length(18), Constraint::Min(1)]).areas(body);
        side(f, tools, app);
        main
    } else {
        if a.width >= 82 {
            let mut x = 0;
            for (i, &(action, label, _)) in TOOLS.iter().enumerate() {
                let text = format!(
                    " {} {} ",
                    i + 1,
                    if i == 2 {
                        "Trees"
                    } else if i == 4 {
                        "Live"
                    } else if i == 5 {
                        "History"
                    } else {
                        label
                    }
                );
                let w = text.width();
                item(
                    f,
                    inset(nav, x, w),
                    app,
                    &text,
                    action == app.r.action,
                    Hit::Tool(action),
                );
                x += w;
            }
        } else {
            f.render_widget(
                Line::from(" ← → task   Tab settings   ? keys").fg(MUTED),
                nav,
            );
        }
        body
    };
    if let Some(p) = &app.picker {
        app.targets.borrow_mut().clear();
        pick(f, main, app, p);
    } else {
        match app.tab {
            Tab::Home => home(f, main, app),
            Tab::Settings => settings(f, main, app),
            Tab::Results | Tab::Raw => workspace::draw(f, main, app),
            Tab::Help | Tab::Command => {
                let (text, title) = if app.tab == Tab::Help {
                    (HELP.to_owned(), "Keys")
                } else {
                    (app.command(), "Replay · POSIX shell")
                };
                let inside = panel(f, main, title, true);
                app.data_window.set(inside.height.max(1) as usize);
                let lines = text
                    .lines()
                    .map(|s| s.width().max(1).div_ceil(inside.width.max(1) as usize))
                    .sum::<usize>();
                let start = app.scroll.min(lines.saturating_sub(inside.height as usize));
                f.render_widget(
                    Paragraph::new(text)
                        .wrap(Wrap { trim: false })
                        .scroll((start.min(u16::MAX as usize) as u16, 0)),
                    inside,
                );
            }
        }
    }
    footer(f, status, hint, app);
    if app.light {
        for c in &mut f.buffer_mut().content {
            c.bg = light(c.bg);
            c.fg = light(c.fg);
        }
    }
}

fn pick(f: &mut Frame, a: Rect, app: &App, p: &crate::picker::Picker) {
    let files = p.field == "inputs";
    let title = if files {
        "Choose files"
    } else {
        "Choose parameters"
    };
    let selected = if p.selected.is_empty() && !files {
        "All columns".into()
    } else {
        format!("{} selected", p.selected.len())
    };
    let inner = panel(f, a, &format!("{title}   ·   {selected}"), true);
    let [label, find, body, foot] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(2),
    ])
    .areas(inner);
    let help = if files {
        "Space Select files    → Open folder    ← Parent    i Paste paths"
    } else {
        "Space Limit to selection    A All columns    Ctrl-A Select filtered"
    };
    f.render_widget(Line::from(format!(" {help}")).fg(TEAL), label);
    let title = if files {
        p.folder.display().to_string()
    } else {
        "Header".into()
    };
    f.render_widget(
        Line::from(format!(
            " / {}{}    {}",
            p.query,
            if p.typing { "▏" } else { "" },
            fit(&title, inner.width.saturating_sub(15) as usize)
        ))
        .fg(MUTED),
        find,
    );
    let visible = p.visible();
    let n = body.height as usize;
    let first = p
        .cursor
        .saturating_sub(n / 2)
        .min(visible.len().saturating_sub(n));
    let split = body.width >= 72 && !p.selected.is_empty();
    let available = if split {
        body.width as usize * 3 / 5
    } else {
        body.width as usize
    };
    if split {
        let review = inset(body, available, body.width as usize - available);
        let side = panel(f, review, "Selected · click to remove", false);
        for (i, name) in p
            .selected
            .iter()
            .enumerate()
            .skip(p.selected.len().saturating_sub(side.height as usize))
        {
            let width = side.width.saturating_sub(6) as usize;
            let text = if files && name.width() > width {
                let short = Path::new(name);
                let parent = short.parent().and_then(Path::file_name);
                let mut display = std::path::PathBuf::new();
                if let Some(dir) = parent {
                    display.push(dir)
                }
                display.push(short.file_name().unwrap_or_default());
                fit(&display.to_string_lossy(), width)
            } else {
                fit(name, width)
            };
            let y = i.saturating_sub(p.selected.len().saturating_sub(side.height as usize));
            f.render_widget(
                Line::from(format!(" {:>2}  {text}", i + 1)).fg(BLUE),
                row(side, y),
            );
            app.hit(row(side, y), Hit::Unpick(i));
        }
    }
    if p.waiting() {
        f.render_widget(Line::from(" Reading…").fg(MUTED), row(body, 0))
    } else if visible.is_empty() {
        f.render_widget(
            Line::from(" No matches · / Find · ← Parent").fg(GOLD),
            row(body, 0),
        )
    }
    for (pos, &i) in visible.iter().enumerate().skip(first).take(n) {
        let e = &p.entries[i];
        let symbol = if e.dir {
            "  ▸"
        } else if !files && p.selected.is_empty() {
            "[*]"
        } else if p.selected.contains(&e.value) {
            "[x]"
        } else {
            "[ ]"
        };
        let text = format!(
            "{} {symbol}  {}",
            if pos == p.cursor { "›" } else { " " },
            fit(&e.name, available.saturating_sub(8))
        );
        let at = inset(row(body, pos - first), 0, available);
        item(f, at, app, &text, pos == p.cursor, Hit::Pick(pos));
    }
    f.render_widget(Line::from(p.message.as_str()).fg(GOLD), row(foot, 0));
    f.render_widget(
        Line::from(" Enter Apply   s Save selection   / Find   c Clear   e Edit   Esc Cancel")
            .fg(TEAL),
        row(foot, 1),
    );
    app.hit(inset(row(foot, 1), 0, 12), Hit::Key(K::Char('s')));
}
