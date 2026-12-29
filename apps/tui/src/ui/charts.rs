use super::*;
use ratatui::{
    symbols::Marker,
    widgets::{Axis, Chart, Dataset, GraphType},
};
use serde_json::Value;
use std::sync::LazyLock;

struct Colors {
    discrete: Vec<u32>,
    order: Vec<usize>,
}
fn parse(s: &str) -> u32 {
    u32::from_str_radix(s.trim_start_matches('#'), 16).unwrap_or(0)
}
static COLORS: LazyLock<Colors> = LazyLock::new(|| {
    let v: Value = serde_json::from_str(sophy_service::FIGURE_STYLE).unwrap();
    Colors {
        discrete: v["discrete"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| parse(v.as_str().unwrap()))
            .collect(),
        order: serde_json::from_value(v["chain_order"].clone()).unwrap(),
    }
});
fn rgb(x: u32) -> Color {
    Color::Rgb((x >> 16) as u8, (x >> 8) as u8, x as u8)
}
pub(super) fn chain_color(slot: usize) -> Color {
    rgb(COLORS.discrete[COLORS.order[slot % COLORS.order.len()]])
}
pub(super) fn series_color(index: usize, count: usize) -> Color {
    let colors = &COLORS.discrete;
    let pos = if (2..6).contains(&count) {
        (index * 5 / (count - 1)) as f64
    } else if count <= colors.len() {
        index as f64
    } else {
        index as f64 * (colors.len() - 1) as f64 / (count - 1) as f64
    };
    let lower = colors[pos.floor() as usize];
    let upper = colors[pos.ceil() as usize];
    let channel = |shift: u32| {
        let lo = ((lower >> shift) & 255) as f64;
        let hi = ((upper >> shift) & 255) as f64;
        (lo + (hi - lo) * pos.fract()).round() as u8
    };
    Color::Rgb(channel(16), channel(8), channel(0))
}
// A fixed decimal precision can make two different posterior limits look
// identical. Increase the displayed precision only when the span needs it.
fn endpoints(lo: f64, hi: f64) -> [String; 2] {
    for digits in 3..=10 {
        let values = [lo, hi].map(|n| {
            if n != 0. && !(1e-3..1e7).contains(&n.abs()) {
                format!("{n:.digits$e}")
            } else {
                format!("{n:.digits$}")
            }
        });
        if lo == hi || values[0] != values[1] {
            return values;
        }
    }
    [lo.to_string(), hi.to_string()]
}
fn intervals(f: &mut Frame, a: Rect, view: &View, app: &App) {
    let rows = a.height.saturating_sub(4).max(1) as usize;
    let n = view.series.len();
    let pages = n.div_ceil(rows);
    let page = app.inspector.layer % pages;
    let start = page * rows;
    let style = if view.series[0].kind == "interval" {
        "95% HPD"
    } else if app.r.compat == sophy_model::Compat::Sophy {
        "Box · IQR"
    } else {
        "Box · 95% HPD"
    };
    let mut title = format!("{} · 1× · {style}", view.label);
    if pages > 1 {
        title.push_str(&format!(" · G {}/{}", page + 1, pages));
    }
    if view.omitted > 0 {
        title.push_str(&format!(" · {} more in file", view.omitted));
    }
    let inner = panel(f, a, &title, false);
    let width = inner.width as usize;
    let left = (width * 2 / 5).min(36);
    let graph = width.saturating_sub(left + 1).max(1);
    let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
    for value in view.series.iter().filter_map(|s| s.interval).flatten() {
        min = min.min(value);
        max = max.max(value);
    }
    let col = |v: f64| {
        if max == min {
            return graph / 2;
        }
        let span = max - min;
        let u = if span.is_finite() {
            (v - min) / span
        } else {
            (v * 0.5 - min * 0.5) / (max * 0.5 - min * 0.5)
        };
        (u * (graph - 1) as f64)
            .round()
            .clamp(0., (graph - 1) as f64) as usize
    };
    let edge = endpoints(min, max);
    f.render_widget(
        Line::from(" ┃ median   ○ mean").fg(MUTED),
        inset(row(inner, 0), 0, left),
    );
    f.render_widget(
        Line::from(edge[0].clone()).fg(MUTED),
        inset(row(inner, 0), left, graph / 2),
    );
    f.render_widget(
        Line::from(edge[1].clone()).fg(MUTED).right_aligned(),
        inset(row(inner, 0), left + graph / 2, graph - graph / 2),
    );
    for (i, s) in view.series.iter().enumerate().skip(start).take(rows) {
        let at = row(inner, i - start + 1);
        let color = s.color.map(rgb).unwrap_or_else(|| series_color(i, n));
        let [first, low, mid, high, last, mean] = s.interval.unwrap().map(col);
        let mut line = vec![' '; graph];
        line[first..=last].fill('─');
        line[first] = '┊';
        line[last] = '┊';
        line[low..=high].fill('━');
        line[mid] = '┃';
        line[mean] = if mid == mean { '◉' } else { '○' };
        f.render_widget(
            Line::from(fit(&s.label, left.saturating_sub(1))).fg(INK),
            inset(at, 0, left),
        );
        f.render_widget(
            Line::from(line.into_iter().collect::<String>())
                .fg(color)
                .bold(),
            inset(at, left, graph),
        );
    }
    let info = if pages > 1 {
        " G Next page · ◉ mean and median in the same cell"
    } else {
        " ◉ mean and median in the same cell"
    };
    f.render_widget(Line::from(info).fg(MUTED), row(inner, rows.min(n) + 1));
    // Unrelated parameters often span many orders of magnitude. Keep the
    // shared axis for visual comparison and show the exact summary fields
    // below it when the terminal has room.
    if rows >= n * 2 + 3 && width >= 54 {
        let digits = (width / 6).min(16);
        let label = width - 4 * digits;
        let head = row(inner, n + 3);
        f.render_widget(Line::from("Statistic").fg(MUTED), inset(head, 0, label));
        for (j, key) in ["Mean", "Median", "Lower", "Upper"].iter().enumerate() {
            f.render_widget(
                Line::from(*key).right_aligned().fg(MUTED),
                inset(head, label + j * digits, digits),
            );
        }
        for (i, s) in view.series.iter().enumerate() {
            let at = row(inner, n + 4 + i);
            f.render_widget(
                Line::from(fit(&s.label, label.saturating_sub(1))).fg(INK),
                inset(at, 0, label),
            );
            let bounds = s.interval.unwrap();
            for (j, idx) in [5, 2, 1, 3].into_iter().enumerate() {
                let text = workspace::num(&Value::from(bounds[idx]), digits - 1);
                f.render_widget(
                    Line::from(text).right_aligned().fg(TEAL),
                    inset(at, label + j * digits, digits),
                );
            }
        }
    }
}
fn matrix(f: &mut Frame, a: Rect, view: &View, app: &App) {
    let layer = app.inspector.layer % view.matrix.len();
    let (info, data) = &view.matrix[layer];
    let names = info["x_labels"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let n = names.len();
    if n == 0 {
        return;
    }
    let text = format!(
        "Correlation · {}   g Chain {}/{}",
        info["label"].as_str().unwrap_or(""),
        layer + 1,
        view.matrix.len()
    );
    let inside = panel(f, a, &text, false);
    let w = inside.width as usize;
    let k = if w >= n * 6 + 10 { 6 } else { 3 };
    let label = w.saturating_sub(n * k).clamp(4, 24);
    let width = w.saturating_sub(label) / k;
    let start = (app.horizontal / k).min(n.saturating_sub(width));
    let j = n.min(start + width);
    for (y, name) in names
        .iter()
        .enumerate()
        .take(inside.height.saturating_sub(1) as usize)
    {
        let r = row(inside, y + 1);
        let title = fit(name.as_str().unwrap_or(""), label.saturating_sub(4));
        f.render_widget(
            Line::from(format!("{:2} {title}", y + 1)).fg(MUTED),
            inset(r, 0, label),
        );
        for x in start..j {
            let pos = y * n + x;
            let cell = label + (x - start) * k;
            let paint = &data["cells"][pos];
            let v = data["points"][pos][1].as_f64();
            let text = if let Some(value) = v {
                if k == 6 {
                    format!("{value:>5.2} ")
                } else {
                    format!("{:>3.0}", 100. * value)
                }
            } else {
                "  —".into()
            };
            let bg = paint[0].as_str().map(|s| rgb(parse(s))).unwrap_or(NAVY);
            let fg = paint[1].as_str().map(|s| rgb(parse(s))).unwrap_or(INK);
            f.render_widget(Paragraph::new(text).fg(fg).bg(bg), inset(r, cell, k));
            if y == 0 {
                f.render_widget(
                    Line::from(format!("{:>k$}", x + 1)).fg(MUTED),
                    inset(row(inside, 0), cell, k),
                );
            }
        }
    }
    if k == 3 {
        f.render_widget(
            Line::from("r×100").fg(GOLD),
            inset(row(inside, 0), 0, label),
        );
    }
}
pub(super) fn draw_chart(f: &mut Frame, area: Rect, app: &App, view: &View) {
    if area.width < 15 || area.height < 5 {
        return;
    }
    if !view.matrix.is_empty() {
        matrix(f, area, view, app);
        return;
    }
    let n = view.series.len();
    if n > 0
        && view
            .series
            .iter()
            .all(|s| s.interval.is_some() && matches!(s.kind.as_str(), "box" | "interval"))
    {
        intervals(f, area, view, app);
        return;
    }
    let mut lo = (f64::INFINITY, f64::INFINITY);
    let mut hi = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut data = Vec::with_capacity(n);
    let mut legend = vec![];
    let mut used = 0;
    let mut skipped = 0;
    let mut has_burn = false;
    for (i, s) in view.series.iter().enumerate() {
        let p = &s.points;
        let subset = if s.kind == "violin" {
            &p[..]
        } else {
            &p[p.len().saturating_sub((p.len() / app.zoom).max(2))..]
        };
        if subset.is_empty() {
            continue;
        }
        for &(x, y) in subset {
            lo = (lo.0.min(x), lo.1.min(y));
            hi = (hi.0.max(x), hi.1.max(y));
        }
        let color = if s.burn {
            has_burn = true;
            MUTED
        } else if let Some(c) = s.color {
            rgb(c)
        } else if s.slot > 0 {
            chain_color(s.slot - 1)
        } else {
            series_color(i, n)
        };
        let marker = if n > 11 && s.slot == 0 && i % 2 == 1 {
            Marker::Dot
        } else {
            Marker::Braille
        };
        let kind = if view.scatter || subset.len() == 1 {
            GraphType::Scatter
        } else if matches!(s.kind.as_str(), "histogram" | "bar") {
            lo.1 = lo.1.min(0.);
            GraphType::Bar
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
        if s.label.is_empty() {
            continue;
        }
        let label = format!(" ● {} ", fit(&s.label, if n > 2 { 20 } else { 30 }));
        if used + label.width() > area.width as usize - 4 {
            skipped += 1;
            continue;
        }
        used += label.width();
        legend.push(label.fg(color).bold());
    }
    if data.is_empty() {
        f.render_widget(Paragraph::new("No plot for this selection").fg(MUTED), area);
        return;
    }
    if skipped > 0 {
        legend.push(format!("+{skipped}").fg(GOLD))
    }
    let axis = |min: f64, max: f64, dimension: usize| {
        let [a, b] = if max <= min {
            let pad = (min.abs() * 0.01).max(0.5);
            [min - pad, min + pad]
        } else {
            [min, max]
        };
        let mut labels = endpoints(a, b);
        let names = &view.series[0].axes[dimension];
        if !names.is_empty() && view.series.iter().all(|s| &s.axes[dimension] == names) {
            for (index, pos) in [a, b].into_iter().enumerate() {
                if pos >= 0.
                    && pos.fract() == 0.
                    && let Some(name) = names.get(pos as usize)
                {
                    labels[index] = fit(name, 16);
                }
            }
        }
        if dimension == 0 && view.series[0].kind == "violin" {
            labels = [
                fit(&view.series[0].label, 16),
                if n == 1 {
                    String::new()
                } else {
                    fit(&view.series[n - 1].label, 16)
                },
            ];
        }
        Axis::default()
            .bounds([a, b])
            .labels(labels)
            .style(Style::new().fg(MUTED))
    };
    let mut title = format!("{} · {}×", view.label, app.zoom);
    if has_burn {
        title.push_str(" · gray Burn-in")
    }
    if view.omitted > 0 {
        title.push_str(&format!(" · {} more in file", view.omitted))
    }
    if n > 11 && !has_burn {
        title.push_str(" · similar colors")
    }
    let a = panel(f, area, &title, false);
    let [graph, key] = Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(a);
    if graph.height >= 2 {
        f.render_widget(
            Chart::new(data)
                .x_axis(axis(lo.0, hi.0, 0))
                .y_axis(axis(lo.1, hi.1, 1))
                .bg(PANEL),
            graph,
        );
    }
    f.render_widget(Line::from(legend), key);
}
