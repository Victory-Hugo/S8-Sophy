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
const HELP: &str = "WORKSPACE\n← →    Change task          i / d   Append / remove last input\nTab    Edit parameters       Enter   Run a read-only preview\nr      Refresh analysis      Esc     Cancel or return\nc      Compatibility         v       Column selection\nb      0 or 10 percent       B       Exact burn-in unit and value\n\nPARAMETERS\n↑ ↓    Move between fields   Enter   Edit or toggle\nCtrl-U Clear input           Esc     Discard edit\nUse a JSON array in inputs to reorder, remove or replace specific chains.\n\nRESULTS\nt      Exact output          [ ]     Previous / next page\n/      Find in results       s       Sort ESS, support or difference\nSpace  Mark column           m       Apply marked columns\n+ −    Zoom into latest      p       Freeze / resume monitor view\n↑ ↓    Move one row          PgUp/Dn Move ten rows\na      Open focused trace     n       Next live parameter\ng      Trace / ESS / R-hat    Set curve-every for diagnostic history\nShift-← → Scroll horizontally\n\nEXPORT\no      Output destination    x       Execute including file exports\ne      Save replay request   !       Show equivalent command\n?      Toggle this help      q       Quit\n\nABOUT\nSophy v0.0.1  ·  Summaries of Phylogenies\nTracer 1.7.2 · https://beast.community/tracer\nBEAST X 10.6.0  ·  BEAST.base and BEAST.app 2.7.8";
fn box_title(name: &str) -> Block<'static> {
    Block::bordered()
        .border_type(ratatui::widgets::BorderType::Rounded)
        .border_style(Style::new().fg(Color::Rgb(64, 93, 117)))
        .title(Span::styled(
            format!(" {name} "),
            Style::new().fg(TEAL).bold(),
        ))
}
/// tidyplots friendly and seaside. Further series use linear interpolation in sRGB.
fn series_color(index: usize, count: usize) -> Color {
    const COLORS: [u32; 11] = [
        0x0072b2, 0x56b4e9, 0x009e73, 0xf5c710, 0xe69f00, 0xd55e00, 0x8ecae6, 0x219ebc, 0x023047,
        0xffb703, 0xfb8500,
    ];
    let pos = if (2..6).contains(&count) {
        (index * 5 / (count - 1)) as f64
    } else if count <= COLORS.len() {
        index as f64
    } else {
        index as f64 * 10.0 / (count - 1) as f64
    };
    let lower = COLORS[pos.floor() as usize];
    let upper = COLORS[pos.ceil() as usize];
    let channel = |shift: u32| {
        let lo = ((lower >> shift) & 255) as f64;
        let hi = ((upper >> shift) & 255) as f64;
        (lo + (hi - lo) * pos.fract()).round() as u8
    };
    Color::Rgb(channel(16), channel(8), channel(0))
}
fn draw_chart(f: &mut Frame, area: Rect, app: &App) {
    let n = app.view.series.len();
    let mut lo = (f64::INFINITY, f64::INFINITY);
    let mut hi = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut data = Vec::with_capacity(n);
    let mut legend = Vec::with_capacity(n);
    for (i, s) in app.view.series.iter().enumerate() {
        let p = &s.points;
        let subset = &p[p.len().saturating_sub((p.len() / app.zoom).max(2))..];
        if subset.is_empty() {
            continue;
        }
        for &(x, y) in subset {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        let color = series_color(i, n);
        let marker = match i % 3 {
            1 if n > 11 => Marker::Dot,
            2 if n > 11 => Marker::HalfBlock,
            _ => Marker::Braille,
        };
        let kind = if app.view.scatter || subset.len() == 1 {
            GraphType::Scatter
        } else {
            GraphType::Line
        };
        data.push(
            Dataset::default()
                .data(subset)
                .marker(marker)
                .graph_type(kind)
                .style(Style::new().fg(color)),
        );
        legend.push(format!(" ● {} ", s.label).fg(color).bold());
    }
    if data.is_empty() {
        return;
    }
    let axis = |min: f64, max: f64| {
        let [a, b] = if max <= min {
            let pad = (min.abs() * 0.01).max(0.5);
            [min - pad, min + pad]
        } else {
            [min, max]
        };
        let fmt = |v: f64| {
            if v != 0. && !(1e-3..1e5).contains(&v.abs()) {
                format!("{v:.2e}")
            } else {
                format!("{v:.3}")
            }
        };
        Axis::default()
            .bounds([a, b])
            .labels([fmt(a), fmt(b)])
            .style(Style::new().fg(MUTED))
    };
    let [graph, key] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
    let mut title = format!("{} · {}×", app.view.label, app.zoom);
    if app.view.omitted > 0 {
        title.push_str(&format!(" · {} more in file", app.view.omitted));
    }
    if n > 11 {
        title.push_str(" · similar colors · filter or split series");
    }
    f.render_widget(
        Chart::new(data)
            .block(box_title(&title))
            .x_axis(axis(lo.0, hi.0))
            .y_axis(axis(lo.1, hi.1)),
        graph,
    );
    f.render_widget(Line::from(legend), key);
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
            let [content, desc] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(main.height.saturating_sub(5).min(4)),
            ])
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
                Paragraph::new(list).block(if content.height >= 3 {
                    box_title(&format!(
                        "Parameters · {}/{} · Enter edit",
                        app.focus + 1,
                        all.len()
                    ))
                } else {
                    Block::default()
                }),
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
            let show = app.tab == Tab::Results && !app.view.series.is_empty() && main.height >= 16;
            let [table, chart] = Layout::vertical([
                Constraint::Min(1),
                Constraint::Length(if show { main.height * 2 / 5 } else { 0 }),
            ])
            .areas(main);
            let lines = app.lines();
            let mut title = if app.tab == Tab::Raw {
                format!("Output · byte {} · row {}", app.view.offset, app.scroll + 1)
            } else {
                format!("Results · row {} / {}", app.scroll + 1, lines.len())
            };
            if let Some(pages) = &app.view.pages
                && pages.page_count() > 1
            {
                title.push_str(&format!(
                    " · page {}/{}  [ ]",
                    app.view.page_index + 1,
                    pages.page_count()
                ));
            }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{K, KeyEvent, Mod};
    use ratatui::{Terminal, backend::TestBackend};
    use serde_json::json;
    use sophy_model::Request;
    use sophy_service::monitor::Frame as LiveFrame;

    fn snapshot(app: &App, w: u16, h: u16) -> (String, Vec<Color>) {
        let mut terminal = Terminal::new(TestBackend::new(w, h)).unwrap();
        terminal.draw(|f| draw(f, app)).unwrap();
        let buffer = terminal.backend().buffer();
        let text = buffer
            .content
            .chunks(w as usize)
            .map(|row| {
                row.iter()
                    .map(|cell| cell.symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>()
            .join("\n");
        (text, buffer.content.iter().map(|cell| cell.fg).collect())
    }
    fn press(app: &mut App, key: K) {
        assert!(!app.input(KeyEvent::new(key, Mod::empty())).unwrap());
    }

    #[test]
    fn empty_and_error_snapshot_with_narrow_fallback() {
        let mut app = App::new(Request::default(), None).unwrap();
        let (wide, colors) = snapshot(&app, 108, 25);
        let top: Vec<_> = wide.lines().take(2).map(str::trim).collect();
        assert_eq!(
            top,
            [
                "╭─┬ Sophy   analyse   sophy   burn default   0 inputs",
                "analyse  trace  combine  annotate  treetrace  demography  monitor"
            ]
        );
        assert!(wide.contains("Summaries of Phylogenies"));
        assert!(colors.contains(&TEAL) && colors.contains(&VIOLET) && colors.contains(&BLUE));
        let (narrow, _) = snapshot(&app, 44, 12);
        assert!(narrow.contains("← → task   Tab settings"));
        assert!(!narrow.contains("Summaries of Phylogenies"));
        assert_eq!(snapshot(&app, 20, 3).0, "Sophy · resize\nq quit\n");
        app.status = "Error · input changed during processing".into();
        let (error, colors) = snapshot(&app, 72, 13);
        assert!(error.contains(&app.status));
        assert!(colors.contains(&Color::LightRed));
        press(&mut app, K::Tab);
        press(&mut app, K::Down);
        for (w, h) in [(50, 12), (120, 32), (42, 9), (35, 6)] {
            assert!(snapshot(&app, w, h).0.contains("› column"));
        }
    }
    #[test]
    fn selection_follows_search_and_sort_and_replay_survives_quoting() {
        let request = Request {
            inputs: vec!["a b'c.log".into()],
            ..Default::default()
        };
        let mut app = App::new(request, None).unwrap();
        app.view.rows = vec![
            json!({"column":"theta","chain":1,"ess":201}),
            json!({"column":"rate","chain":1,"ess":202}),
        ];
        app.view.table();
        app.search = "rate".to_string();
        press(&mut app, K::Char(' '));
        assert!(app.marked.contains("rate"));
        press(&mut app, K::Char('m'));
        assert_eq!(app.r.columns, ["rate"]);
        press(&mut app, K::Char('!'));
        let (command, _) = snapshot(&app, 120, 20);
        assert!(command.contains("sophy analyse") && command.contains("--column=rate"));
        assert!(command.contains("'a b'\"'\"'c.log'"));
        press(&mut app, K::Char('?'));
        assert!(snapshot(&app, 120, 30).0.contains("Open focused trace"));
    }
    #[test]
    fn live_diagnostics_and_chain_legend_have_distinct_colors() {
        let mut app = App::new(
            Request {
                action: Action::Monitor,
                ..Default::default()
            },
            None,
        )
        .unwrap();
        app.view
            .frame(LiveFrame {
                generation: 1,
                observed_seconds: 4.,
                cutoffs: vec![],
                chains: vec![json!({"chain":1,"latest":10,"status":"watching","log_updated":3601})],
                parameters: vec![json!({"column":"theta","chains":[
                {"chain":1,"preview":[[0,0],[10,2]]},{"chain":2,"preview":[[0,1],[10,3]]}],
                "history":[{"state":5,"ess":[4,3],"diagnostics":{"rhat":1.2}},
                    {"state":10,"ess":[6,7],"diagnostics":{"rhat":1.1}}]})],
            })
            .unwrap();
        let (chart, colors) = snapshot(&app, 120, 32);
        assert!(chart.contains("theta · trace") && chart.contains("01:00:01"));
        assert!(chart.contains("● chain 1") && chart.contains("● chain 2"));
        for i in 0..2 {
            assert!(colors.contains(&series_color(i, 2)))
        }
        press(&mut app, K::Char('g'));
        assert_eq!(app.view.label, "theta · ESS");
        assert_eq!(app.view.series[1].points, [(5., 3.), (10., 7.)]);
        press(&mut app, K::Char('g'));
        press(&mut app, K::Char('+'));
        assert_eq!(app.view.series[0].points, [(5., 1.2), (10., 1.1)]);
        assert!(snapshot(&app, 92, 24).0.contains("theta · R-hat · 2×"));
        assert_eq!(series_color(0, 12), series_color(0, 11));
        assert_eq!(series_color(11, 12), series_color(10, 11));
    }
}
