use super::{App, Tab, form};
use ratatui::{
    prelude::*,
    symbols::Marker,
    widgets::{Axis, Block, Chart, Dataset, GraphType, Paragraph, Wrap},
};
use sophy_model::Action;
const BLUE: Color = Color::Rgb(40, 165, 253);
const VIOLET: Color = Color::Rgb(189, 167, 255);
const TEAL: Color = Color::Rgb(68, 218, 193);
const MUTED: Color = Color::Rgb(142, 163, 187);
const GOLD: Color = Color::Rgb(250, 190, 96);
const NAVY: Color = Color::Rgb(25, 41, 58);
const HELP: &str = "WORKSPACE\n← →    Change task          i / d   Append / remove last input\nTab    Edit parameters       Enter   Run a read-only preview\nr      Refresh analysis      Esc     Cancel or return\nc      Compatibility         v       Column selection\nb      0 or 10 percent       B       Exact burn-in unit and value\n\nPARAMETERS\n↑ ↓    Move between fields   Enter   Edit or toggle\nCtrl-U Clear input           Esc     Discard edit\nUse a JSON array in inputs to reorder, remove or replace specific chains.\n\nRESULTS\nt      Exact output          [ ]     Previous / next 128 KiB\n/      Find in results       s       Sort ESS, support or difference\nSpace  Mark column           m       Apply marked columns\n+ −    Zoom into latest      p       Freeze / resume monitor view\n↑ ↓    Move one row          PgUp/Dn Move ten rows\nShift-← → Scroll horizontally\n\nEXPORT\no      Output destination    x       Execute including file exports\ne      Save replay request   !       Show equivalent command\n?      Toggle this help      q       Quit";
fn box_title(name: &str) -> Block<'_> {
    Block::bordered()
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(Color::Rgb(64, 93, 117)))
        .title(Span::styled(
            format!(" {name} "),
            Style::new().fg(TEAL).bold(),
        ))
}
fn draw_chart(f: &mut Frame, area: Rect, app: &App) {
    let p = &app.view.points;
    let subset = &p[p.len().saturating_sub((p.len() / app.zoom).max(2))..];
    if subset.is_empty() {
        return;
    }
    let mut lo = (f64::INFINITY, f64::INFINITY);
    let mut hi = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for &(x, y) in subset {
        lo = (lo.0.min(x), lo.1.min(y));
        hi = (hi.0.max(x), hi.1.max(y))
    }
    if hi.0 <= lo.0 {
        hi.0 += 1.
    }
    if hi.1 <= lo.1 {
        hi.1 += 1.
    }
    let axis = |min: f64, max: f64| {
        Axis::default()
            .bounds([min, max])
            .labels([format!("{min:.3}"), format!("{max:.3}")])
            .style(Style::new().fg(MUTED))
    };
    f.render_widget(
        Chart::new(vec![
            Dataset::default()
                .data(subset)
                .marker(Marker::Braille)
                .graph_type(GraphType::Line)
                .style(Style::new().fg(TEAL)),
        ])
        .block(box_title(&format!("{} · {}×", app.view.label, app.zoom)))
        .x_axis(axis(lo.0, hi.0))
        .y_axis(axis(lo.1, hi.1)),
        area,
    );
}
pub(super) fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    if area.width < 24 || area.height < 6 {
        f.render_widget(Paragraph::new("Sophy · resize\nq quit"), area);
        return;
    }
    let wide = area.width >= 85;
    f.render_widget(
        Block::default().style(
            Style::new()
                .bg(Color::Rgb(13, 23, 36))
                .fg(Color::Rgb(220, 230, 245)),
        ),
        area,
    );
    let [title, nav, main, footer, hint] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(area);
    let r = &app.r;
    let burn = r
        .burnin
        .map(|v| v.to_string())
        .unwrap_or_else(|| "default".into());
    f.render_widget(
        Paragraph::new(Line::from(vec![
            " ╭─┬ Sophy ".fg(NAVY).bg(TEAL).bold(),
            format!("  {}   ", r.action).fg(VIOLET).bold(),
            r.compat.to_string().fg(GOLD),
            format!("   burn {burn}   {} inputs", r.inputs.len()).fg(MUTED),
        ]))
        .bg(NAVY),
        title,
    );
    let tabs: Vec<_> = Action::names()
        .into_iter()
        .map(|s| {
            let active = s == r.action.to_string();
            let t = format!(" {s} ");
            if active {
                t.fg(TEAL).bold().underlined()
            } else {
                t.fg(MUTED)
            }
        })
        .collect();
    f.render_widget(
        if wide {
            Line::from(tabs)
        } else {
            Line::from(" ← → task   Tab settings").fg(MUTED)
        },
        nav,
    );
    match app.tab {
        Tab::Help => f.render_widget(
            Paragraph::new(HELP)
                .block(box_title("Keys"))
                .wrap(Wrap { trim: false })
                .scroll((app.scroll as u16, 0)),
            main,
        ),
        Tab::Command => f.render_widget(
            Paragraph::new(form::command(r))
                .wrap(Wrap { trim: false })
                .block(box_title("Replay · POSIX shell"))
                .scroll((app.scroll as u16, 0)),
            main,
        ),
        Tab::Settings => {
            let all = form::fields(r);
            let [content, desc] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(main.height.min(4))])
                    .areas(main);
            let n = content.height.saturating_sub(2).max(1) as usize;
            let first = app
                .focus
                .saturating_sub(n / 2)
                .min(all.len().saturating_sub(n));
            let mut list = vec![];
            for (i, s) in all.iter().enumerate().skip(first).take(n) {
                let v = form::value(r, s.name);
                let text = if v.is_empty() {
                    if s.value.is_empty() { "off" } else { "default" }
                } else {
                    &v
                };
                let style = if i == app.focus {
                    Style::new().fg(TEAL).bg(NAVY).bold()
                } else {
                    Style::new().fg(MUTED)
                };
                list.push(Line::styled(
                    format!(
                        "{} {:20}  {}",
                        if i == app.focus { "›" } else { " " },
                        s.name,
                        text
                    ),
                    style,
                ));
            }
            f.render_widget(
                Paragraph::new(list).block(box_title(&format!(
                    "Parameters · {}/{} · Enter edit",
                    app.focus + 1,
                    all.len()
                ))),
                content,
            );
            let s = app.field();
            f.render_widget(
                Paragraph::new(format!(" {}  {}", s.value, s.help))
                    .wrap(Wrap { trim: true })
                    .fg(MUTED),
                desc,
            );
        }
        Tab::Raw | Tab::Results => {
            let show = app.tab == Tab::Results && !app.view.points.is_empty() && main.height >= 16;
            let [table, chart] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(if show { main.height * 2 / 5 } else { 0 }),
            ])
            .areas(main);
            let lines = app.lines();
            let title = if app.tab == Tab::Raw {
                format!("Output · byte {} · row {}", app.view.offset, app.scroll + 1)
            } else {
                format!("Results · row {} / {}", app.scroll + 1, lines.len())
            };
            let n = table.height.saturating_sub(2) as usize;
            let start = app
                .scroll
                .saturating_sub(n / 2)
                .min(lines.len().saturating_sub(n));
            let mut body = vec![];
            for (i, line) in lines.into_iter().enumerate().skip(start).take(n) {
                let style = if i == app.scroll {
                    Style::new().bold().bg(NAVY).fg(TEAL)
                } else if app.tab == Tab::Raw {
                    Style::new()
                } else if i == 0 {
                    Style::new().fg(VIOLET).bold()
                } else if line.contains("restarted") || line.contains("failed") {
                    Style::new().fg(Color::LightRed)
                } else if line.contains("ESS") || line.contains("waiting") {
                    Style::new().fg(GOLD)
                } else if i % 2 == 1 {
                    Style::new().fg(Color::Rgb(165, 210, 244))
                } else {
                    Style::new()
                };
                body.push(Line::styled(
                    line.replace('\t', "  ")
                        .chars()
                        .skip(app.horizontal)
                        .take(table.width as usize)
                        .collect::<String>(),
                    style,
                ));
            }
            if body.is_empty() && app.view.text.is_empty() {
                body.push("".into());
                if wide && n >= 13 && r.inputs.is_empty() {
                    body.extend([
                        Line::from(vec![
                            "      ╭───●  ".fg(BLUE),
                            "Summaries of Phylogenies".fg(TEAL).bold(),
                        ]),
                        Line::from(vec![
                            "   ───┤    ".fg(BLUE),
                            "  Posterior analysis  /  v0.0.1".fg(MUTED),
                        ]),
                        Line::from(vec!["      ╰─┬─●".fg(VIOLET)]),
                        Line::from(vec![
                            "        ╰─●".fg(VIOLET),
                            "  ← →  Choose a task     Tab  Configure it".fg(GOLD),
                        ]),
                        Line::from(""),
                    ]);
                }

                body.push(
                    "  Open a chain with i or edit inputs in Tab."
                        .fg(TEAL)
                        .into(),
                );
                body.push(
                    "  Enter previews results. Set o and press x to export."
                        .fg(MUTED)
                        .into(),
                );
                for (i, p) in r.inputs.iter().enumerate().take(n.saturating_sub(3)) {
                    body.push(format!("  {:>3}  {}", i + 1, p.display()).into())
                }
            }
            f.render_widget(Paragraph::new(body).block(box_title(&title)), table);
            if show {
                draw_chart(f, chart, app)
            }
        }
    }
    let color = if app.status.starts_with("Error") {
        Color::LightRed
    } else {
        GOLD
    };
    if app.running && app.view.live.is_none() && !app.paused {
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
        f.render_widget(Paragraph::new(format!(" {}", app.status)).fg(color), footer);
    }
    if let Some((k, s)) = &app.editing {
        let prefix = format!(" {k} › ");
        let room = hint.width.saturating_sub(prefix.len() as u16 + 1) as usize;
        let value: String = s
            .chars()
            .skip(s.chars().count().saturating_sub(room))
            .collect();
        let line = Line::from(format!("{prefix}{value}"));
        f.set_cursor_position((line.width().min(hint.width as usize - 1) as u16, hint.y));
        f.render_widget(line.bg(NAVY), hint);
    } else {
        let items = if wide {
            vec![
                ("Enter", "run"),
                ("Tab", "fields"),
                ("c", "compat"),
                ("b", "burn"),
                ("t", "raw"),
                ("e", "save"),
                ("x", "export"),
                ("?", "help"),
                ("q", "quit"),
            ]
        } else {
            vec![("Tab", "edit"), ("?", "help"), ("q", "quit")]
        };
        let spans = items
            .into_iter()
            .flat_map(|(key, label)| {
                [
                    format!(" {key} ").fg(TEAL).bold(),
                    format!("{label} ").fg(MUTED),
                ]
            })
            .collect::<Vec<_>>();
        f.render_widget(Paragraph::new(Line::from(spans)).bg(NAVY), hint);
    }
}
