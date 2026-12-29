use super::*;
use crate::result::field;
use serde_json::Value;

pub(super) fn num(v: &Value, w: usize) -> String {
    let Some(x) = v.as_f64() else {
        return "—".into();
    };
    for d in (0..=5).rev() {
        let s = format!("{x:.d$}");
        if s.len() <= w && (x == 0. || x.abs() >= 1e-4) {
            return s
                .trim_end_matches(if d > 0 { '0' } else { '\0' })
                .trim_end_matches('.')
                .into();
        }
    }
    for digits in (0..=3).rev() {
        let s = format!("{x:.digits$e}");
        if s.len() <= w {
            return s;
        }
    }
    format!("{x:e}")
}
fn hpd(v: &Value) -> String {
    if !v.is_array() {
        return "—".into();
    }
    format!("{} – {}", num(&v[0], 11), num(&v[1], 11))
}
fn bar(f: &mut Frame, a: Rect, text: &str, active: bool) {
    f.render_widget(
        Paragraph::new(text).style(if active {
            Style::new().fg(TEAL).bg(SELECTED).bold()
        } else {
            Style::new().fg(MUTED)
        }),
        a,
    )
}
fn files(f: &mut Frame, a: Rect, app: &App) {
    if a.is_empty() {
        return;
    }
    let title = if app.r.action == Action::Trace {
        "Trace Files"
    } else {
        "Input Files"
    };
    let inner = panel(f, a, &format!("{title}   + Add   B Burn-in"), app.files);
    app.hit(inset(row(a, 0), title.width() + 4, 6), Hit::Key(K::Insert));
    let w = inner.width as usize;
    let state = if w >= 37 { 12 } else { 0 };
    let burn = if w >= 22 { 12 } else { 0 };
    let width = w.saturating_sub(state + burn);
    let header = row(inner, 0);
    f.render_widget(
        Line::from("   File name").fg(MUTED),
        inset(header, 0, width),
    );
    f.render_widget(
        Line::from("States ").right_aligned().fg(MUTED),
        inset(header, width, state),
    );
    f.render_widget(
        Line::from("Burn-in ").right_aligned().fg(MUTED),
        inset(header, width + state, burn),
    );
    let n = inner.height.saturating_sub(1) as usize;
    let count = app.file_count();
    let first = app.file.saturating_sub(n / 2).min(count.saturating_sub(n));
    for i in first..count.min(first + n) {
        let at = row(inner, i + 1 - first);
        let focused = app.files && app.file == i;
        let combined = i == app.r.inputs.len();
        let selected = app.scope.contains(&i) || combined && app.scope.is_empty();
        if focused || selected {
            f.render_widget(Block::default().bg(SELECTED), at)
        }
        if combined {
            f.render_widget(
                Line::from(format!(
                    " {} Combined  ·  {i} chains",
                    if focused { "›" } else { " " }
                ))
                .fg(TEAL),
                at,
            );
        } else {
            let path = &app.r.inputs[i];
            let leaf = path.file_name().unwrap_or(path.as_os_str());
            let display = if app
                .r
                .inputs
                .iter()
                .enumerate()
                .any(|(j, other)| j != i && other.file_name() == Some(leaf))
            {
                std::path::PathBuf::from(
                    path.parent().and_then(Path::file_name).unwrap_or_default(),
                )
                .join(leaf)
            } else {
                leaf.into()
            };
            let label = display.to_string_lossy();
            let prefix = if focused { "› " } else { "  " };
            let body = fit(&label, width.saturating_sub(5));
            let filename = Line::from(vec![
                prefix.fg(TEAL),
                "● ".fg(chain_color(i)),
                body.fg(if selected { TEAL } else { INK }),
            ]);
            f.render_widget(filename, inset(at, 0, width));
            let j = if app.scope.is_empty() {
                Some(i)
            } else {
                app.scope.iter().position(|&id| id == i)
            };
            let stamp = j
                .and_then(|n| {
                    app.view.rows.first()?.get("chains")?.get(n)?["raw_last_state"].as_str()
                })
                .unwrap_or("—");
            let value = fit(stamp, state.saturating_sub(1));
            f.render_widget(
                Line::from(format!("{value} ")).right_aligned().fg(INK),
                inset(at, width, state),
            );
            let b = match app.r.burn(i + 1) {
                sophy_model::Burnin::Percent(p) => format!("{p}%"),
                sophy_model::Burnin::Samples(n) => format!("{n} samples"),
                sophy_model::Burnin::States(n) => format!("{n} states"),
            };
            let color = if app.r.chain_burnin.contains_key(&(i + 1)) {
                GOLD
            } else {
                MUTED
            };
            f.render_widget(
                Line::from(format!("{} ", fit(&b, burn.saturating_sub(1))))
                    .right_aligned()
                    .fg(color),
                inset(at, width + state, burn),
            );
        }
        app.hit(at, Hit::File(i));
    }
}
fn page_label(app: &App) -> String {
    if let Some(p) = app.view.pages.as_ref()
        && p.page_count() > 1
    {
        format!(
            " · page {}/{}  [ ]",
            app.view.page_index + 1,
            p.page_count()
        )
    } else {
        String::new()
    }
}
fn table(f: &mut Frame, a: Rect, app: &App) {
    let visible = app.visible_rows();
    let ready = app.view.live.is_some();
    let count = visible.len();
    let mut title = if ready {
        "Parameters".to_owned()
    } else if app.r.action == Action::Trace {
        if app.index {
            "Traces".into()
        } else {
            "Results · Traces".into()
        }
    } else {
        "Results".into()
    };
    title.push_str(&format!(" · {count}"));
    if ready && app.r.inputs.len() > 1 {
        if app.view.live_chain == 0 {
            title.push_str(" · first active chain")
        } else {
            title.push_str(&format!(" · chain {}", app.view.live_chain))
        }
    }
    if app.low_ess {
        title.push_str(" · ESS < 200")
    }
    if !app.search.is_empty() {
        title.push_str(&format!(" / {}", app.search));
    } else if !app.marked.is_empty() {
        title.push_str(&format!(" · {} marked", app.marked.len()));
    }
    title.push_str(&page_label(app));
    let inner = panel(f, a, &title, !app.files);
    let w = inner.width as usize;
    let has_chain = app.r.inputs.len() > 1 && (!app.index || ready);
    let mut cols = vec![];
    if w > 30 {
        cols.push(("mean", "Mean", 11));
    }
    if w >= 58 {
        cols.push(("median", "median", 11));
    }
    if w >= 24 {
        cols.push(("ess", "ESS", 8));
    }
    if w >= 39 && (!ready || has_chain) {
        cols.push(if has_chain {
            ("chain", "Chain", 6)
        } else {
            ("kind", "Type", 5)
        });
    }
    let name_width = w.saturating_sub(cols.iter().map(|v| v.2).sum::<usize>());
    let head = row(inner, 0);
    let mut x = 0;
    for &(key, label, size) in
        std::iter::once(&("column", "  Statistic", name_width)).chain(cols.iter())
    {
        let at = inset(head, x, size);
        let suffix = match app.sort {
            Some((k, desc)) if k == key => {
                if desc {
                    "↓"
                } else {
                    "↑"
                }
            }
            _ => " ",
        };
        let line = Line::from(format!("{label}{suffix}")).fg(VIOLET).bold();
        f.render_widget(if x == 0 { line } else { line.right_aligned() }, at);
        app.hit(at, Hit::Sort(key));
        x += size;
    }
    let n = inner.height.saturating_sub(1) as usize;
    app.data_window.set(n.max(1));
    let first = app
        .first
        .get()
        .min(app.scroll)
        .max((app.scroll + 1).saturating_sub(n))
        .min(count.saturating_sub(n));
    app.first.set(first);
    if count == 0 {
        f.render_widget(
            Line::from(" No matches · Esc clears filters").fg(GOLD),
            row(inner, 1),
        );
    }
    for (i, &index) in visible.iter().enumerate().skip(first).take(n) {
        let at = row(inner, i - first + 1);
        let v = &app.view.rows[index];
        let active = i == app.scroll && !app.files;
        let name = v["column"].as_str().unwrap_or_default();
        let marked = app.marked.contains(name);
        let bg = if active {
            SELECTED
        } else if marked {
            Color::Rgb(28, 65, 72)
        } else if i % 2 == 0 {
            PANEL
        } else {
            NAVY
        };
        let fg = if active || marked { TEAL } else { INK };
        f.render_widget(Block::default().bg(bg), at);
        let sym = if active && marked {
            "◆"
        } else if active {
            "›"
        } else if marked {
            "●"
        } else {
            " "
        };
        let name = name
            .graphemes(true)
            .skip(app.horizontal)
            .collect::<String>();
        let label = fit(&name, name_width.saturating_sub(2));
        let line = Line::from(format!("{sym} {label}")).fg(fg);
        f.render_widget(
            if active { line.bold() } else { line },
            inset(at, 0, name_width),
        );
        let mut pos = name_width;
        for &(key, _, size) in &cols {
            let val = &v[key];
            let text = match key {
                "kind" => val
                    .as_str()
                    .unwrap_or("—")
                    .chars()
                    .take(1)
                    .collect::<String>()
                    .to_uppercase(),
                "chain" => field(val),
                _ => num(val, size - 1),
            };
            let color = if key == "ess" && val.as_f64().is_some_and(|x| x < 200.) {
                GOLD
            } else if key == "kind" {
                MUTED
            } else {
                fg
            };
            f.render_widget(
                Line::from(format!("{} ", fit(&text, size - 1)))
                    .right_aligned()
                    .fg(color),
                inset(at, pos, size),
            );
            pos += size;
        }
        let bottom = inner.y.saturating_add(count.min(n) as u16);
        app.hit(at, Hit::Column(i, inner.y + 1, bottom));
    }
}
fn stats(f: &mut Frame, a: Rect, app: &App) {
    let Some(v) = app.selected_row() else { return };
    let title = v["column"].as_str().unwrap_or("");
    let heading = if app.marked.len() > 1 {
        format!("{} selected · focus {title}", app.marked.len())
    } else {
        title.into()
    };
    let inner = panel(
        f,
        a,
        &fit(&heading, (a.width as usize).saturating_sub(6)),
        false,
    );
    let w = inner.width as usize;
    let w1 = w / 3;
    for (idx, (k, name)) in [
        ("mean", "Mean"),
        ("median", "Median"),
        ("sd", "SD"),
        ("mcse", "MCSE"),
        ("count", "N"),
        ("ess", "ESS"),
    ]
    .iter()
    .enumerate()
    {
        let part = inset(row(inner, idx / 3), w1 * (idx % 3), w1);
        let text = num(&v[*k], w1.saturating_sub(name.len() + 2));
        let ink = if *k == "ess" && v[*k].as_f64().is_some_and(|e| e < 200.) {
            GOLD
        } else {
            TEAL
        };
        f.render_widget(
            Line::from(vec![format!(" {name} ").fg(MUTED), text.fg(ink).bold()]),
            part,
        );
    }
    let interval = hpd(&v["hpd95"]);
    f.render_widget(
        Line::from(vec![
            " 95% HPD  ".fg(MUTED),
            interval.fg(INK),
            "   D Detail".fg(BLUE),
        ]),
        row(inner, 2),
    );
    if app.inspector.detail {
        f.render_widget(
            Line::from(" Chain          Mean        median       MCSE          ESS        N")
                .fg(MUTED),
            row(inner, 3),
        );
        for (i, c) in v["chains"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .take(inner.height.saturating_sub(4) as usize)
        {
            let line = format!(
                " {:>4}    {:>11}    {:>10}  {:>10}   {:>10}   {:>6}",
                field(&c["chain"]),
                num(&c["mean"], 11),
                num(&c["median"], 10),
                num(&c["mcse"], 10),
                num(&c["ess"], 10),
                field(&c["retained"])
            );
            f.render_widget(Line::from(line).fg(INK), row(inner, i + 4));
        }
    }
}
fn tracer(f: &mut Frame, a: Rect, app: &App) {
    let show_files = a.height >= 14 && a.width >= 84;
    let narrow = a.width < 85 || a.height < 17;
    let left = if narrow {
        a.width
    } else {
        (a.width * 45 / 100).clamp(42, 59)
    };
    let files_height = if app.files || show_files {
        ((app.file_count() + 3).min(a.height as usize / 2) as u16)
            .max(4)
            .min(a.height)
    } else {
        0
    };
    let [filelist, params] =
        Layout::vertical([Constraint::Length(files_height), Constraint::Min(1)]).areas(inset(
            a,
            0,
            left as usize,
        ));
    if files_height > 0 {
        files(f, filelist, app)
    }
    if narrow {
        if app.index && params.height > 14 {
            let [list, detail] =
                Layout::vertical([Constraint::Min(6), Constraint::Length(8)]).areas(params);
            table(f, list, app);
            if app.inspector.tab == 0 {
                stats(f, detail, app)
            } else {
                plot(f, detail, app)
            }
        } else {
            table(f, params, app)
        }
        return;
    }
    table(f, params, app);
    let right = inset(a, left as usize, a.width as usize);
    let [tabs, status, work] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(right);
    let mut x = 0;
    for (i, name) in inspect::PANELS.iter().enumerate() {
        let label = if right.width >= 64 {
            format!(" F{} {name} ", i + 1)
        } else {
            format!(" F{} {} ", i + 1, ["Est.", "Density", "Joint", "Trace"][i])
        };
        let size = label.width();
        item(
            f,
            inset(tabs, x, size),
            app,
            &label,
            i == app.inspector.tab,
            Hit::Key(K::F(i as u8 + 1)),
        );
        x += size;
    }
    let n = app.selected().len();
    let desc = match app.inspector.tab {
        1 => format!(
            "g {}  ·  C {}",
            inspect::STYLES[app.inspector.style],
            if app.inspector.separate {
                "By chain"
            } else {
                "Combined"
            }
        ),
        2 => "Shift+↑↓ for two or more parameters".into(),
        3 => format!(
            "g Burn-in {}   + / − zoom",
            if app.inspector.hide_burnin {
                "hidden"
            } else {
                "shown"
            }
        ),
        _ => "Posterior summary".into(),
    };
    let paging = if n > app.inspector.page_size() {
        format!("  , .  {} / {n}", app.inspector.offset + 1)
    } else {
        String::new()
    };
    bar(f, status, &format!(" Results · {desc}{paging}"), false);
    let summary = if app.inspector.detail {
        (app.r.inputs.len() + 6).min((work.height as usize).saturating_sub(6))
    } else if app.inspector.tab == 0 {
        5
    } else {
        0
    };
    let [data, chart] =
        Layout::vertical([Constraint::Length(summary as u16), Constraint::Min(1)]).areas(work);
    if summary > 0 {
        stats(f, data, app)
    }
    plot(f, chart, app)
}
fn plot(f: &mut Frame, a: Rect, app: &App) {
    if app.drag.is_some() {
        f.render_widget(Paragraph::new(" Release to update the plot").fg(TEAL), a);
        return;
    }
    if !app.inspector.message.is_empty() {
        let inner = panel(f, a, "Plot", false);
        f.render_widget(
            Paragraph::new(app.inspector.message.as_str())
                .fg(GOLD)
                .wrap(Wrap { trim: false }),
            inner,
        );
    } else if let Some(view) = app.inspector.plot.as_deref() {
        draw_chart(f, a, app, view)
    } else if app.selected_row().is_some() {
        f.render_widget(Paragraph::new(" Preparing chart…").fg(MUTED), a);
    }
}
fn live(f: &mut Frame, a: Rect, app: &App) {
    let frame = app.view.live.as_ref().unwrap();
    let height = (frame.chains.len() + 3).clamp(4, (a.height as usize / 3).max(4));
    let [head, body] =
        Layout::vertical([Constraint::Length(height as u16), Constraint::Min(1)]).areas(a);
    let rows = head.height.saturating_sub(3).max(1) as usize;
    let pages = frame.chains.len().div_ceil(rows).max(1);
    let page = app.inspector.layer % pages;
    if app.files {
        files(f, head, app)
    } else {
        let mut title = format!(
            "Results · {} chain{}   ·   {} parameter{}",
            frame.chains.len(),
            if frame.chains.len() == 1 { "" } else { "s" },
            frame.parameters.len(),
            if frame.parameters.len() == 1 { "" } else { "s" }
        );
        if app.paused {
            title.push_str("   PAUSED")
        }
        if pages > 1 {
            title.push_str(&format!("   G Chains {}/{}", page + 1, pages));
        }
        if let Some((i, message)) = frame
            .chains
            .iter()
            .enumerate()
            .find_map(|(j, c)| c["error"].as_str().map(|e| (j, e)))
        {
            title.push_str(&format!("   Chain {} · {}", i + 1, fit(message, 40)));
        }
        let inner = panel(f, head, &title, false);
        let compact = inner.width < 108;
        let h = if compact {
            " ID   Status      Complete   Kept      Latest    Cutoff   Log UTC"
        } else {
            " ID   Status        Complete   Retained       Latest       Cutoff     Trees   Matched    Log UTC   Tree UTC"
        };
        f.render_widget(Line::from(h).fg(MUTED), row(inner, 0));
        for (i, c) in frame.chains.iter().enumerate().skip(page * rows).take(rows) {
            let state = field(&c["status"]);
            let color = if state == "ready" {
                TEAL
            } else if state == "waiting" {
                GOLD
            } else {
                Color::LightRed
            };
            let time = |v: &Value| {
                v.as_u64()
                    .map(|t| format!("{:02}:{:02}:{:02}", t / 3600 % 24, t / 60 % 60, t % 60))
                    .unwrap_or_else(|| "—".into())
            };
            let label = if compact {
                format!(
                    " {:>2}   {state:<11} {:>8} {:>6} {:>11} {:>9}  {}",
                    i + 1,
                    field(&c["complete"]),
                    field(&c["retained"]),
                    field(&c["latest"]),
                    field(&c["cutoff"]),
                    time(&c["log_updated"])
                )
            } else {
                format!(
                    " {:>2}   {state:<11} {:>10}  {:>9} {:>12} {:>12} {:>9} {:>9}   {:>8}  {:>8}",
                    i + 1,
                    field(&c["complete"]),
                    field(&c["retained"]),
                    field(&c["latest"]),
                    field(&c["cutoff"]),
                    field(&c["tree_count"]),
                    field(&c["pairing"]["matched"]),
                    time(&c["log_updated"]),
                    time(&c["tree_updated"])
                )
            };
            let at = row(inner, i + 1 - page * rows);
            let style = if app.view.live_chain == i + 1 {
                Style::new().fg(color).bg(SELECTED).bold()
            } else {
                Style::new().fg(color)
            };
            f.render_widget(Line::from(label).style(style), at);
            app.hit(at, Hit::Chain(i + 1));
        }
    }
    if body.width < 84 || body.height < 12 {
        table(f, body, app);
        return;
    }
    let [list, detail] =
        Layout::horizontal([Constraint::Percentage(45), Constraint::Percentage(55)]).areas(body);
    table(f, list, app);
    let Some(selected) = app.selected_row() else {
        return;
    };
    let Some(data) = frame
        .parameters
        .get(selected["index"].as_u64().unwrap_or(0) as usize)
    else {
        return;
    };
    let n = data["chains"].as_array().map_or(0, Vec::len);
    let [top, graph] = Layout::vertical([
        Constraint::Length((n + 5).min(body.height.saturating_sub(6) as usize) as u16),
        Constraint::Min(1),
    ])
    .areas(detail);
    let per_page = top.height.saturating_sub(4).max(1) as usize;
    let detail_pages = n.div_ceil(per_page).max(1);
    let part = app.inspector.layer % detail_pages;
    let mut name = field(&data["column"]);
    if detail_pages > 1 {
        name.push_str(&format!(" · G Chains {}/{}", part + 1, detail_pages));
    }
    let summary = panel(f, top, &name, false);
    let d = &data["diagnostics"];
    let text = if n == 0 {
        " Waiting for retained samples".to_owned()
    } else if n < 2 {
        " Single chain · R-hat needs two chains".to_owned()
    } else if let Some(reason) = d["reason"].as_str() {
        format!(" R-hat — · {reason}")
    } else {
        format!(
            " R-hat {}    Bulk ESS {}    Tail ESS {}",
            num(&d["rhat"], 9),
            num(&d["ess_bulk"], 8),
            num(&d["ess_tail"], 8)
        )
    };
    f.render_widget(Line::from(text).fg(TEAL), row(summary, 0));
    f.render_widget(
        Line::from(" ID         Mean       median        ESS      ESS/h").fg(MUTED),
        row(summary, 1),
    );
    for (i, chain) in data["chains"]
        .as_array()
        .into_iter()
        .flatten()
        .skip(part * per_page)
        .take(per_page)
        .enumerate()
    {
        let s = &chain["summary"];
        let at = row(summary, i + 2);
        let chain_id = chain["chain"].as_u64().unwrap_or(0) as usize;
        let mut style = Style::new().fg(INK);
        if app.view.live_chain == chain_id {
            style = style.bg(SELECTED).fg(TEAL);
        }
        f.render_widget(
            Line::from(format!(
                " {:>2}  {:>11}  {:>11}  {:>9}  {:>9}",
                field(&chain["chain"]),
                num(&s["mean"], 11),
                num(&s["median"], 11),
                num(&s["ess"], 9),
                num(&chain["ess_per_hour"], 9)
            ))
            .style(style),
            at,
        );
        app.hit(at, Hit::Chain(chain_id));
    }
    if app.view.series.is_empty() {
        f.render_widget(
            Paragraph::new(" History unavailable · set curve-every in Settings").fg(GOLD),
            graph,
        );
    } else {
        draw_chart(f, graph, app, &app.view);
    }
}
fn idle(f: &mut Frame, a: Rect, app: &App) {
    let [top, bottom] = Layout::vertical([
        Constraint::Length(if app.r.inputs.is_empty() {
            0
        } else {
            (app.file_count() + 3).min(a.height as usize / 2) as u16
        }),
        Constraint::Min(1),
    ])
    .areas(a);
    files(f, top, app);
    let inner = panel(f, bottom, "Results · Workspace", false);
    let r = &app.r;
    let mut lines = Vec::new();
    if a.width >= 82 && a.height >= 15 && r.inputs.is_empty() {
        lines.extend([
            Line::from(vec![
                "   ╭───●   ".fg(BLUE),
                "Summaries of Phylogenies".fg(TEAL).bold(),
            ]),
            Line::from(vec![
                " ──┤       ".fg(BLUE),
                session::TOOLS[session::tool(r.action)].2.fg(MUTED),
            ]),
            Line::from("   ╰─┬─●".fg(VIOLET)),
            Line::from("     ╰─●".fg(VIOLET)),
        ]);
    }
    if r.inputs.is_empty() {
        lines.push(
            Line::from(" Insert  Browse files   ·   Space to select several")
                .fg(TEAL)
                .bold(),
        );
        lines.push(Line::from(" i       Paste paths, one per line").fg(MUTED));
    } else {
        lines.push(Line::from(" Enter  Run preview   ·   F6  Files   ·   B  Burn-in").fg(TEAL));
    }
    lines.push(Line::from(" Tab     Settings   ·   o Output   ·   x Export").fg(MUTED));
    lines.push(Line::from(""));
    match r.action {
        Action::Combine => {
            lines.push(
                Line::from(format!(
                    " File type   {}    Resample   {}    Renumber   {}",
                    if r.flag("trees") { "Trees" } else { "Auto" },
                    r.opt("resample").unwrap_or("off"),
                    if r.flag("renumber") { "on" } else { "off" }
                ))
                .fg(BLUE),
            );
        }
        Action::Annotate => {
            lines.push(
                Line::from(format!(
                    " Target tree type   {}    Node heights   {}",
                    r.opt("topology").unwrap_or("profile default"),
                    r.opt("heights").unwrap_or("profile default")
                ))
                .fg(BLUE),
            );
            lines.push(
                Line::from(format!(
                    " Posterior probability limit   {}",
                    r.opt("limit-frequency").unwrap_or("0")
                ))
                .fg(MUTED),
            );
        }
        Action::Monitor | Action::Analyse | Action::Trace => {
            lines.push(Line::from(" v  Choose parameters    A  All columns").fg(BLUE));
        }
        _ => {}
    }
    f.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), inner);
}
fn text_view(f: &mut Frame, a: Rect, app: &App) {
    let show = app.tab == Tab::Results
        && (!app.view.series.is_empty() || !app.view.matrix.is_empty())
        && a.height >= 16;
    let filelist = app.tab == Tab::Results
        && (app.files
            || matches!(app.r.action, Action::Combine | Action::Annotate) && a.height >= 20);
    let [filebox, table, chart] = Layout::vertical([
        Constraint::Length(if filelist {
            (app.file_count() + 3).min(a.height as usize / 3) as u16
        } else {
            0
        }),
        Constraint::Min(1),
        Constraint::Length(if show { a.height * 2 / 5 } else { 0 }),
    ])
    .areas(a);
    files(f, filebox, app);
    let lines = app.lines();
    let mut title = if app.tab == Tab::Raw {
        format!("Output · byte {} · row {}", app.view.offset, app.scroll + 1)
    } else {
        format!(
            "Results · row {} / {}",
            (app.scroll + 1).min(lines.len()),
            lines.len()
        )
    };
    title.push_str(&page_label(app));
    let inner = panel(f, table, &title, false);
    let n = inner.height as usize;
    app.data_window.set(n.max(1));
    let first = app
        .scroll
        .saturating_sub(n / 2)
        .min(lines.len().saturating_sub(n));
    if lines.is_empty() {
        f.render_widget(
            Line::from(" No matches · Esc clears filters").fg(GOLD),
            inner,
        )
    }
    for (i, line) in lines.iter().enumerate().skip(first).take(n) {
        let text = line
            .replace('\t', "  ")
            .chars()
            .skip(app.horizontal)
            .take(inner.width as usize)
            .collect::<String>();
        let col = if line.contains("failed") || line.contains("restarted") {
            Color::LightRed
        } else if i == 0 && app.tab != Tab::Raw {
            VIOLET
        } else if line.contains("warning") || line.contains("waiting") {
            GOLD
        } else if i % 2 == 0 {
            INK
        } else {
            MUTED
        };
        let style = if i == app.scroll {
            Style::new().fg(TEAL).bg(SELECTED).bold()
        } else {
            Style::new().fg(col)
        };
        f.render_widget(Paragraph::new(text).style(style), row(inner, i - first));
    }
    if show {
        draw_chart(f, chart, app, &app.view)
    }
}
pub(super) fn draw(f: &mut Frame, a: Rect, app: &App) {
    if app.tab == Tab::Raw {
        text_view(f, a, app)
    } else if app.view.live.is_some() && app.columns() {
        live(f, a, app)
    } else if app.view.text.is_empty() {
        idle(f, a, app)
    } else if app.index && app.columns() {
        tracer(f, a, app)
    } else if app.columns() {
        let show = (!app.view.series.is_empty() || !app.view.matrix.is_empty()) && a.height >= 12;
        let keep = if app.files {
            (app.file_count() + 3).min(a.height as usize / 3) as u16
        } else {
            0
        };
        let [top, list, plot] = Layout::vertical([
            Constraint::Length(keep),
            Constraint::Min(3),
            Constraint::Length(if show {
                ((a.height - keep) as usize).saturating_sub((app.view.rows.len() + 4).clamp(5, 12))
                    as u16
            } else {
                0
            }),
        ])
        .areas(a);
        files(f, top, app);
        table(f, list, app);
        if show {
            draw_chart(f, plot, app, &app.view)
        }
    } else {
        text_view(f, a, app)
    }
}
