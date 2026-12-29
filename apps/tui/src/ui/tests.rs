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
            "◇  Sophy  0.0.1    LogAnalyzer  sophy   burn default   0 inputs",
            "0   Home        ╭ Results · Workspace ───────────────────────────────────────────────────────────────────╮"
        ]
    );
    assert!(wide.contains("Summaries of Phylogenies"));
    let mut nav = wide.as_str();
    for (_, name, _) in TOOLS {
        nav = nav.split_once(name).unwrap().1;
    }
    assert!(nav.contains("Settings"));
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

#[test]
fn cycling_table_chains_preserves_full_diagnostics_and_skips_missing_columns() {
    let mut app = App::new(
        Request {
            action: Action::Monitor,
            inputs: vec!["a/chain.log".into(), "b/chain.log".into()],
            ..Default::default()
        },
        None,
    )
    .unwrap();
    let frame = LiveFrame {
        generation: 3,
        observed_seconds: 7.5,
        cutoffs: vec![],
        chains: vec![
            json!({"chain":1,"status":"ready"}),
            json!({"chain":2,"status":"ready"}),
        ],
        parameters: vec![
            json!({"column":"skygrid.logPopSize101","chains":[
                {"chain":1,"summary":{"mean":11,"ess":100}},
                {"chain":2,"summary":{"mean":22,"ess":300}}
            ],"diagnostics":{"rhat":1.003}}),
            json!({"column":"skygrid.logPopSize102","chains":[
                {"chain":1,"summary":{"mean":2,"ess":150}}
            ]}),
        ],
    };
    let original = serde_json::to_vec(&frame).unwrap();
    app.view.frame(frame).unwrap();
    app.watching = true;
    press(&mut app, K::Char('C'));
    assert_eq!(app.view.rows[0]["mean"], 11);
    press(&mut app, K::Char('C'));
    assert_eq!(app.view.rows[0]["mean"], 22);
    assert!(app.view.rows[1]["ess"].is_null());
    let (axes, _) = snapshot(&app, 145, 36);
    assert!(axes.contains("chain 2") && axes.contains("R-hat 1.003"));
    press(&mut app, K::Char('l'));
    assert!(app.visible_rows().is_empty());
    press(&mut app, K::Esc);
    assert!(app.watching && !app.low_ess);
    press(&mut app, K::Char('I'));
    let (files, _) = snapshot(&app, 145, 36);
    assert!(
        files.contains(
            &std::path::PathBuf::from("a")
                .join("chain.log")
                .to_string_lossy()
                .to_string()
        )
    );
    assert_eq!(
        serde_json::to_vec(app.view.live.as_ref().unwrap()).unwrap(),
        original
    );
}

#[test]
fn sorting_duplicate_statistic_names_preserves_the_chain() {
    let mut app = App::new(Request::default(), None).unwrap();
    app.view.rows = vec![
        json!({"column":"theta","ess":2,"chain":1}),
        json!({"column":"theta","ess":8,"chain":2}),
    ];
    app.scroll = 1;
    app.sort = Some(("ess", true));
    app.sort_rows();
    assert_eq!(app.selected_row().unwrap()["chain"], 2);
    assert_eq!(app.scroll, 0);
}
