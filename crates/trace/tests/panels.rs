use anyhow::Result;
use serde_json::Value;
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{
    fs::{read, read_to_string, write},
    path::Path,
};

fn command(dir: &Path, cols: &[&str]) -> Result<Request> {
    let path = dir.join("samples.log");
    if !path.exists() {
        let mut data = String::from("state\talpha\tbeta\tint\tcat\tclock\n");
        for i in 0..80usize {
            let x = if i < 40 {
                0.3 + i as f64 * 0.1
            } else {
                70. + i as f64 * 0.2
            };
            let y = if i == 43 {
                "NA".into()
            } else {
                format!("{}", x * 2. + 5.)
            };
            let name = ["pale blue", "dark blue", "rust red"][i % 3];
            data.push_str(&format!(
                "{}\t{x}\t{y}\t{}\t{name}\t2024-02-{:02}\n",
                9007199254740993i128 + 1000 * i as i128,
                i % 3,
                1 + i % 29
            ));
        }
        write(&path, data)?;
    }
    Ok(Request {
        action: Action::Trace,
        inputs: vec![path],
        columns: cols.iter().map(|s| s.to_string()).collect(),
        burnin: Some(Burnin::Samples(40)),
        threads: 1,
        ..Request::default()
    })
}
fn set(r: &mut Request, k: &str, v: &str) {
    r.options.insert(k.into(), v.into());
}
fn run(r: &Request) -> Result<Value> {
    let mut data = vec![];
    sophy_trace::run(r, &Context::default(), &mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
fn panel(r: &mut Request, dir: &Path, key: &str) -> Result<Vec<Vec<String>>> {
    let p = dir.join(format!("{key}.tsv"));
    set(r, "panel-data", p.to_str().unwrap());
    run(r)?;
    let data = read_to_string(p)?;
    Ok(data
        .lines()
        .skip(1)
        .map(|line| line.split('\t').map(str::to_string).collect())
        .collect())
}

#[test]
fn preview_selection_and_exact_axis() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha"])?;
    set(&mut r, "panel", "trace");
    let first = run(&r)?;
    assert_eq!(
        first[0]["preview"][0]["points"].as_array().unwrap().len(),
        40
    );
    set(&mut r, "display-burnin", "true");
    let visible = run(&r)?;
    assert_eq!(
        visible[0]["preview"][0]["points"].as_array().unwrap().len(),
        80
    );
    assert_eq!(visible[0]["mean"], first[0]["mean"]);
    set(&mut r, "sample", "8");
    let sampled = run(&r)?;
    assert_eq!(sampled[0]["mean"], first[0]["mean"]);
    let points = sampled[0]["preview"][0]["points"].as_array().unwrap();
    assert!(points.len() <= 8);
    assert_eq!(points[0][0], 0.);
    assert_eq!(points.last().unwrap()[0], 79000.);
    let exported = panel(&mut r, d.path(), "trace")?;
    assert_eq!(exported.len(), 80);
    assert_eq!(exported[0][6], "9007199254740993");
    assert_eq!(exported[39][12], "true");
    assert_eq!(exported[40][12], "false");
    assert_eq!(exported[79][11], "9007199254819993");
    r.options.remove("panel-data");
    r.burnin = Some(Burnin::Samples(0));
    assert_ne!(run(&r)?[0]["mean"], first[0]["mean"]);
    Ok(())
}

#[test]
fn exact_histogram_kde_violin_and_intervals() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha"])?;
    set(&mut r, "panel", "histogram");
    set(&mut r, "bins", "4");
    let hist = panel(&mut r, d.path(), "hist")?;
    assert_eq!(hist.len(), 6);
    assert_eq!(
        hist.iter()
            .map(|row| row[13].parse::<usize>().unwrap())
            .sum::<usize>(),
        40
    );
    let area = hist
        .iter()
        .map(|row| row[7].parse::<f64>().unwrap() * row[25].parse::<f64>().unwrap())
        .sum::<f64>();
    assert!((area - 1.).abs() < 1e-12);
    set(&mut r, "panel", "kde");
    set(&mut r, "bandwidth", "0.5");
    let kde = panel(&mut r, d.path(), "kde")?;
    assert_eq!(kde.len(), 512);
    assert_eq!(kde[0][24], "0.5");
    let area = kde
        .windows(2)
        .map(|pair| {
            let f = |i: usize, j: usize| pair[i][j].parse::<f64>().unwrap();
            (f(0, 7) + f(1, 7)) * 0.5 * (f(1, 6) - f(0, 6))
        })
        .sum::<f64>();
    assert!((area - 1.).abs() < 1e-11);
    set(&mut r, "panel", "violin");
    let violin = panel(&mut r, d.path(), "violin")?;
    for (left, right) in violin.iter().zip(violin.iter().rev()) {
        assert_eq!(left[6], right[6]);
        assert_eq!(left[7].parse::<f64>()?, -right[7].parse::<f64>()?);
    }
    set(&mut r, "panel", "box");
    let boxplot = panel(&mut r, d.path(), "box")?;
    assert_eq!(boxplot.len(), 1);
    assert_eq!(boxplot[0][18], "79.95");
    assert_eq!(boxplot[0][19], "83.85");
    r.compat = Compat::Tracer;
    let interval = panel(&mut r, d.path(), "interval")?;
    assert_ne!(interval[0][18], boxplot[0][18]);
    Ok(())
}

#[test]
fn joint_rows_and_marginal_frequencies() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha", "beta"])?;
    set(&mut r, "panel", "joint");
    let paired = panel(&mut r, d.path(), "pairs")?;
    assert_eq!(paired.len(), 39);
    assert_eq!(paired[3][10], "44");
    for row in paired {
        assert!((row[6].parse::<f64>()? * 2. + 5. - row[7].parse::<f64>()?).abs() < 1e-12);
    }
    r.columns.push("int".into());
    let matrix = panel(&mut r, d.path(), "matrix")?;
    assert_eq!(matrix.len(), 9);
    assert_eq!(matrix[1][13], "39");
    assert!((matrix[1][17].parse::<f64>()? - 1.).abs() < 1e-12);
    r.columns = vec!["int".into(), "cat".into()];
    let table = panel(&mut r, d.path(), "bubble")?;
    assert_eq!(table.len(), 9);
    assert_eq!(table.iter().filter(|row| row[13] == "0").count(), 6);
    assert_eq!(
        table
            .iter()
            .map(|row| row[13].parse::<usize>().unwrap())
            .sum::<usize>(),
        40
    );
    assert!(
        table
            .iter()
            .any(|row| row[9] == "dark blue" && row[16] == "14")
    );
    r.columns[0] = "beta".into();
    let groups = panel(&mut r, d.path(), "group")?;
    assert_eq!(groups.len(), 3);
    assert_eq!(
        groups
            .iter()
            .map(|row| row[13].parse::<usize>().unwrap())
            .sum::<usize>(),
        39
    );
    Ok(())
}
#[test]
fn every_chart_saves_headless_vectors() -> Result<()> {
    let d = tempfile::tempdir()?;
    let methods = [
        ("estimates", vec!["alpha"]),
        ("density", vec!["alpha", "beta"]),
        ("box", vec!["alpha", "beta"]),
        ("trace", vec!["alpha"]),
        ("acf", vec!["beta"]),
        ("histogram", vec!["clock"]),
        ("violin", vec!["beta"]),
        ("bar", vec!["cat"]),
        ("interval", vec!["alpha"]),
        ("bubble", vec!["int", "cat"]),
        ("group", vec!["cat", "alpha"]),
        ("scatter", vec!["alpha", "beta"]),
        ("correlation", vec!["int", "beta", "alpha"]),
        ("diagnostics", vec!["alpha"]),
    ];
    for (name, cols) in methods {
        let mut r = command(d.path(), &cols)?;
        set(&mut r, "panel", name);
        set(&mut r, "types", "clock=time");
        set(&mut r, "legend", "bottom-right");
        set(&mut r, "title", "Sophy <x> & α");
        if name == "diagnostics" {
            set(&mut r, "diagnostic-step", "5000");
            set(&mut r, "metric", "ess");
        }
        if name == "correlation" {
            set(&mut r, "show-points", "true");
        }
        if name == "trace" {
            set(&mut r, "display-burnin", "true");
        }
        let pdf = d.path().join(format!("{name}.pdf"));
        let svg = d.path().join(format!("{name}.svg"));
        set(&mut r, "pdf", pdf.to_str().unwrap());
        set(&mut r, "svg", svg.to_str().unwrap());
        let result = run(&r)?;
        assert_eq!(result[0]["panel"], name);
        let data = read(&pdf)?;
        assert!(data.starts_with(b"%PDF-") && data.len() > 1000);
        let xml = read_to_string(&svg)?;
        assert!(
            xml.contains("Sophy &lt;x&gt; &amp; α")
                && xml.contains("clipPath")
                && !xml.contains("NaN")
        );
        assert!(run(&r).is_err());
    }
    Ok(())
}

#[test]
fn repeat_vector_exports_across_randomized_hash_tables() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha", "beta"])?;
    set(&mut r, "panel", "trace");
    set(&mut r, "display-burnin", "true");
    let mut baseline = None;
    for i in 0..8 {
        let pdf = d.path().join(format!("repeat-{i}.pdf"));
        set(&mut r, "pdf", pdf.to_str().unwrap());
        run(&r)?;
        let current = read(pdf)?;
        if let Some(ref bytes) = baseline {
            assert!(bytes == &current, "PDF bytes changed on run {i}");
        } else {
            baseline = Some(current);
        }
    }
    Ok(())
}

#[test]
fn cross_chain_panels_pair_original_states_and_indices() -> Result<()> {
    let d = tempfile::tempdir()?;
    let first = d.path().join("first.log");
    let next = d.path().join("second.log");
    write(
        &first,
        "state\tlevel\tvalue\n0\ta\t1.0\n10\ta\t2.0\n20\tb\t3.0\n30\ta\t4.0\n40\tb\t5.0\n50\ta\t6.0\n60\ta\t7.0\n",
    )?;
    write(
        &next,
        "state\tvalue\tlevel\n10\t12.0\tz\n30\t14.0\tw\n50\tNA\tz\n70\t18.0\tz\n",
    )?;
    let mut r = Request {
        action: Action::Trace,
        inputs: vec![first, next],
        burnin: Some(Burnin::Samples(0)),
        columns: vec!["value".into()],
        threads: 1,
        ..Request::default()
    };
    set(&mut r, "panel", "joint");
    let samples = panel(&mut r, d.path(), "joint")?;
    assert_eq!(samples.len(), 2);
    assert_eq!(samples[0][3], "scatter");
    assert_eq!(&samples[0][6..8], ["2", "12"]);
    assert_eq!(&samples[1][6..8], ["4", "14"]);
    assert_eq!(samples[0][11], "10");
    assert_eq!(samples[1][11], "30");
    assert_eq!(samples[0][10], "1");
    assert_eq!(samples[0].last().unwrap(), "0");
    assert_eq!(samples[1][10], "3");
    assert_eq!(samples[1].last().unwrap(), "1");
    r.columns = vec!["level".into()];
    let levels = panel(&mut r, d.path(), "bubble-across")?;
    assert_eq!(levels.len(), 2);
    assert_eq!(&levels[0][8..10], ["a", "z"]);
    assert_eq!(levels[0][13], "2");
    assert_eq!(levels[1][13], "1");
    r.columns = vec!["value".into()];
    set(&mut r, "panel", "correlation");
    set(&mut r, "show-points", "true");
    set(&mut r, "pdf", d.path().join("across.pdf").to_str().unwrap());
    let matrix = panel(&mut r, d.path(), "matrix-across")?;
    assert_eq!(matrix.len(), 4);
    assert_eq!(matrix[1][13], "2");
    assert!((matrix[1][17].parse::<f64>()? - 1.).abs() < 1e-14);
    assert_eq!(matrix[0][13], "7");
    assert_eq!(matrix[3][13], "3");
    r.options.clear();
    set(&mut r, "panel", "joint");
    r.chain_burnin.insert(1, Burnin::Samples(6));
    assert!(
        run(&r)
            .unwrap_err()
            .to_string()
            .contains("no jointly observed states")
    );
    Ok(())
}

#[test]
fn scatter_ess_display_never_changes_exported_pairs() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha", "beta"])?;
    r.compat = Compat::Tracer;
    set(&mut r, "panel", "scatter");
    let reduced = run(&r)?;
    let preview = reduced[0]["preview"][0]["points"].as_array().unwrap();
    let size = (reduced[0]["ess"]
        .as_f64()
        .unwrap()
        .min(reduced[1]["ess"].as_f64().unwrap()) as usize)
        .clamp(20, 39);
    assert_eq!(preview.len(), size);
    set(&mut r, "full-points", "true");
    let full = run(&r)?;
    let all = full[0]["preview"][0]["points"].as_array().unwrap();
    assert_eq!(all.len(), 39);
    for (index, p) in preview.iter().enumerate() {
        assert_eq!(p, &all[index * (39 / size)]);
    }
    assert_eq!(reduced[0]["mean"], full[0]["mean"]);
    let all = panel(&mut r, d.path(), "all")?;
    r.options.remove("full-points");
    assert_eq!(all, panel(&mut r, d.path(), "sampled")?);
    Ok(())
}

#[test]
fn tracer_joint_diagonal_uses_release_normalization() -> Result<()> {
    let d = tempfile::tempdir()?;
    let mut r = command(d.path(), &["alpha", "beta"])?;
    set(&mut r, "panel", "correlation");
    r.compat = Compat::Tracer;
    let table = panel(&mut r, d.path(), "tracer-scale")?;
    for row in &table {
        let n = row[13].parse::<f64>()?;
        let coefficient = row[17].parse::<f64>()?;
        assert!((coefficient - (n - 1.) / n).abs() < 1e-12);
    }
    r.compat = Compat::Sophy;
    for row in panel(&mut r, d.path(), "sophy-scale")? {
        assert!((row[17].parse::<f64>()? - 1.).abs() < 1e-12);
    }
    Ok(())
}

fn exported_svg(r: &mut Request, dir: &Path, name: &str) -> Result<(Value, String)> {
    let p = dir.join(format!("{name}.svg"));
    set(r, "svg", p.to_str().unwrap());
    let result = run(r)?;
    Ok((result, read_to_string(p)?))
}

#[test]
fn vector_layout_reserves_the_actual_ink_extent() -> Result<()> {
    use svg2pdf::usvg;
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha", "beta"])?;
    let wide = "W".repeat(84);
    let mut opts = usvg::Options::default();
    opts.fontdb_mut()
        .load_font_data(include_bytes!("../assets/NotoSans-Regular.ttf").to_vec());
    fn text_boxes(group: &usvg::Group, size: usvg::Size) {
        for node in group.children() {
            if let usvg::Node::Group(sub) = node {
                text_boxes(sub, size);
            } else if let usvg::Node::Text(_) = node {
                let b = node.abs_bounding_box();
                assert!(
                    b.left() >= 0.
                        && b.top() >= 0.
                        && b.right() <= size.width()
                        && b.bottom() <= size.height(),
                    "out of page: {b:?} on {size:?}"
                );
            }
        }
    }
    for (name, legend) in [("trace", "right"), ("scatter", "none"), ("box", "left")] {
        set(&mut r, "title", &wide);
        set(&mut r, "rename", &format!("alpha={wide},beta=Z{wide}"));
        set(&mut r, "legend", legend);
        set(&mut r, "panel", name);
        let (_, svg) = exported_svg(&mut r, dir.path(), name)?;
        square_panes(&svg);
        let tree = usvg::Tree::from_str(&svg, &opts)?;
        text_boxes(tree.root(), tree.size());
        if legend == "left" {
            assert!(!svg.contains("rotate(-90,23,"));
        }
    }
    Ok(())
}

#[test]
fn isolated_and_offscreen_samples_are_not_blank() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha"])?;
    set(&mut r, "panel", "trace");
    r.burnin = Some(Burnin::Samples(79));
    let (single, svg) = exported_svg(&mut r, dir.path(), "singleton")?;
    assert_eq!(single[0]["count"], 1);
    assert!(svg.contains("<circle "));
    write(
        &r.inputs[0],
        "state\talpha\n0\t1.0\n1\t2.0\n2\tNA\n3\t4.0\n4\tNA\n5\t6.0\n",
    )?;
    r.burnin = Some(Burnin::Samples(0));
    let (full, svg) = exported_svg(&mut r, dir.path(), "gaps")?;
    assert_eq!(svg.matches("<circle ").count(), 2);
    set(&mut r, "x-range", "0.3..0.7");
    let (part, svg) = exported_svg(&mut r, dir.path(), "crossing")?;
    assert!(!svg.contains("No finite observations"));
    assert_eq!(full, part);
    set(&mut r, "x-range", "30..50");
    let (outside, svg) = exported_svg(&mut r, dir.path(), "outside")?;
    assert!(svg.contains("No finite observations"));
    assert_eq!(outside, full);
    Ok(())
}

#[test]
fn narrow_axis_has_distinct_tick_text() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha"])?;
    set(&mut r, "panel", "trace");
    set(&mut r, "y-range", "1000000000..1000000001");
    let (_, svg) = exported_svg(&mut r, dir.path(), "precision")?;
    let ticks: std::collections::BTreeSet<_> = svg
        .split("<text ")
        .filter(|v| v.contains("text-anchor=\"end\""))
        .map(|v| v.split_once('>').unwrap().1.split('<').next().unwrap())
        .collect();
    assert_eq!(ticks.len(), 6);
    Ok(())
}

#[test]
fn cell_labels_have_visible_ink_on_light_and_dark_fills() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["int", "cat"])?;
    let mut rows = String::from("state\tint\tcat\n");
    for i in 0..48 {
        rows.push_str(&format!(
            "{i}\t{}\t{}\n",
            i % 3,
            if i % 7 == 0 { "cold" } else { "hot" }
        ));
    }
    write(&r.inputs[0], rows)?;
    r.burnin = Some(Burnin::Samples(0));
    set(&mut r, "panel", "bubble");
    let (_, svg) = exported_svg(&mut r, dir.path(), "ink")?;
    assert!(svg.contains("<g fill=\"#ffffff\"><text"));
    assert!(svg.contains("<g fill=\"#000000\"><text"));
    assert_eq!(svg.matches("<circle ").count(), 6);
    Ok(())
}

#[test]
fn publication_axes_fit_labels_without_oblique_text() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha", "beta"])?;
    set(&mut r, "panel", "violin");
    set(&mut r, "legend", "right");
    for (name, wide) in [("short", false), ("wide", true)] {
        if wide {
            let prefix = "skygrid.logPopSize".repeat(4);
            set(
                &mut r,
                "rename",
                &format!("alpha={prefix}19,beta={prefix}20"),
            );
        }
        let (_, svg) = exported_svg(&mut r, dir.path(), name)?;
        square_panes(&svg);
        let axes = svg.split_once("class=\"tidy-axes\"").unwrap().1;
        assert!(axes.contains("v4\" stroke=\"#000000\""));
        assert!(axes.contains("h-4\" stroke=\"#000000\""));
        assert!(!svg.contains("#f7fafb") && !svg.contains("#dce6ec"));
        assert_eq!(svg.matches("rotate(-90,").count(), if wide { 3 } else { 1 });
        assert!(svg.split("rotate(").skip(1).all(|s| s.starts_with("-90,")));
    }
    Ok(())
}

fn square_panes(svg: &str) -> usize {
    let mut count = 0;
    for rec in svg.split("<clipPath ").skip(1) {
        let attribute = |name: &str| {
            rec.split_once(&format!("{name}=\""))
                .unwrap()
                .1
                .split_once('"')
                .unwrap()
                .0
                .parse::<f64>()
                .unwrap()
        };
        let side = attribute("width");
        assert!(side > 0. && side.is_finite());
        assert_eq!(side, attribute("height"));
        count += 1;
    }
    assert!(count > 0);
    count
}

#[test]
fn chain_identity_and_inks_survive_filtering_and_workspace_publication() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha"])?;
    set(&mut r, "display-burnin", "true");
    set(&mut r, "plot-slots", "2");
    set(&mut r, "panel", "trace");
    let (table, svg) = exported_svg(&mut r, dir.path(), "chain2")?;
    assert_eq!(square_panes(&svg), 1);
    assert_eq!(table[0]["preview"][0]["paint"]["color"], "#d55e00");
    assert!(svg.contains("Chain 2 · alpha"));
    assert_eq!(table[0]["chain"], 1);
    assert!(svg.contains(r##"fill="#d55e00" fill-opacity="0.058""##));
    assert!(svg.contains(r##"stroke="#d55e00" stroke-opacity="0.32""##));
    assert!(svg.contains(r##"stroke="#d55e00" stroke-opacity="1""##));
    set(&mut r, "workspace", "true");
    let (work, view) = exported_svg(&mut r, dir.path(), "view")?;
    assert_eq!(view, svg);
    assert_eq!(work[0]["mean"], table[0]["mean"]);
    r.options.remove("display-burnin");
    set(&mut r, "hide-burnin", "true");
    let (no_burn, retained) = exported_svg(&mut r, dir.path(), "retained")?;
    assert!(!retained.contains(r#"fill-opacity="0.058""#));
    assert!(!retained.contains(r#"stroke-opacity="0.32""#));
    assert_eq!(no_burn, work);
    set(&mut r, "panel", "density");
    let (posterior, density) = exported_svg(&mut r, dir.path(), "density2")?;
    assert_eq!(posterior, work);
    assert_eq!(square_panes(&density), 1);
    assert!(density.contains(r##"fill="#d55e00" fill-opacity="0.082""##));
    assert!(density.contains(r##"stroke="#d55e00" stroke-opacity="1""##));
    r.options.remove("workspace");
    let (_, printed) = exported_svg(&mut r, dir.path(), "printed")?;
    assert_eq!(density, printed);
    set(&mut r, "plot-slots", "7");
    let (seventh, dashed) = exported_svg(&mut r, dir.path(), "repeated-hue")?;
    let paint = &seventh[0]["preview"][0]["paint"];
    assert_eq!(paint["color"], "#0072b2");
    assert_eq!(paint["dash"], "7 3");
    assert_eq!(paint["alpha"], 0.082);
    assert!(dashed.contains(r#"stroke-dasharray="7 3""#));
    r.options.remove("svg");
    for bad in ["", "1,2", "0", "abc", "1,", "-2"] {
        set(&mut r, "plot-slots", bad);
        assert!(sophy_trace::validate_options(&r).is_err(), "{bad}");
    }
    r.inputs.push(dir.path().join("another.log"));
    set(&mut r, "plot-slots", "2,2");
    assert!(sophy_trace::validate_options(&r).is_err());
    Ok(())
}

#[test]
fn each_vector_pane_is_square_and_uses_its_preview_palette() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for (kind, columns) in [
        ("density", vec!["alpha", "int", "cat"]),
        ("violin", vec!["alpha", "beta"]),
        ("box", vec!["alpha", "beta"]),
        ("histogram", vec!["alpha"]),
        ("correlation", vec!["alpha", "beta"]),
        ("bubble", vec!["int", "cat"]),
    ] {
        let mut r = command(dir.path(), &columns)?;
        set(&mut r, "panel", kind);
        set(&mut r, "legend", "bottom");
        let (table, svg) = exported_svg(&mut r, dir.path(), kind)?;
        if kind == "density" {
            assert_eq!(square_panes(&svg), 3);
        } else {
            assert_eq!(square_panes(&svg), 1);
        }
        let previews = table[0]["preview"].as_array().unwrap();
        for preview in previews {
            let paint = &preview["paint"];
            let color = paint["color"].as_str().unwrap();
            if let Some(cells) = preview["cells"].as_array() {
                let points = preview["points"].as_array().unwrap();
                assert_eq!(cells.len(), points.len());
                for (pair, p) in cells.iter().zip(points) {
                    if kind == "bubble" && p[1] == 0. {
                        continue;
                    }
                    let fill = pair[0].as_str().unwrap();
                    assert!(svg.contains(&format!("fill=\"{fill}\"")));
                    assert!(matches!(pair[1].as_str(), Some("#000000" | "#ffffff")));
                }
            } else {
                assert!(svg.contains(&format!("stroke=\"{color}\"")));
                let a = paint["alpha"].as_f64().unwrap();
                assert!(svg.contains(&format!("fill=\"{color}\" fill-opacity=\"{a}\"")));
            }
        }
    }
    Ok(())
}

#[test]
fn paged_figure_preserves_inks_without_reordering_or_reanalysing_columns() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut all = command(dir.path(), &["alpha", "beta", "int"])?;
    set(&mut all, "panel", "density");
    set(&mut all, "plot-columns", "1/3");
    let mut last = command(dir.path(), &["beta", "int"])?;
    set(&mut last, "panel", "density");
    set(&mut last, "plot-columns", "2/3");
    let second = dir.path().join("chain2.log");
    std::fs::copy(&all.inputs[0], &second)?;
    all.inputs.push(second.clone());
    last.inputs.push(second);
    for group in ["trace", "both", "file"] {
        for r in [&mut all, &mut last] {
            set(r, "group-by", group);
            set(r, "rename", "beta=Second");
        }
        let expected = run(&all)?;
        let page = run(&last)?;
        for (i, j) in [1, 2, 4, 5].into_iter().enumerate() {
            assert_eq!(page[0]["preview"][i], expected[0]["preview"][j]);
            assert_eq!(page[i]["hpd95"], expected[j]["hpd95"]);
        }
    }
    set(&mut last, "plot-slots", "2,7");
    set(&mut last, "plot-columns", "14/17");
    set(&mut last, "pool-marginals", "true");
    set(&mut last, "group-by", "trace");
    set(&mut last, "panel", "estimates");
    let pooled = run(&last)?;
    set(&mut last, "column-batch", "1");
    assert_eq!(pooled, run(&last)?);
    last.options.remove("column-batch");
    assert_eq!(pooled[0]["preview"].as_array().unwrap().len(), 2);
    assert_eq!(pooled[0]["layers"][0]["chain"], 0);
    assert!(pooled[4]["ess"].is_null());
    assert!(!pooled[4]["warnings"].as_array().unwrap().is_empty());
    for v in ["3/3", "0/2", "2", "x/4", "2/0"] {
        set(&mut last, "plot-columns", v);
        assert!(sophy_trace::validate_options(&last).is_err());
    }
    let mut r = command(dir.path(), &["alpha"])?;
    set(&mut r, "panel", "density");
    set(&mut r, "workspace", "true");
    set(&mut r, "pool-marginals", "true");
    assert!(sophy_trace::validate_options(&r).is_err());
    Ok(())
}

#[test]
fn numeric_integer_density_uses_the_estimates_curve_without_changing_type_or_statistics()
-> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["int"])?;
    set(&mut r, "panel", "density");
    let discrete = run(&r)?;
    assert_eq!(discrete[0]["layers"][0]["kind"], "bar");
    set(&mut r, "numeric-kde", "true");
    set(&mut r, "preview-width", "2048");
    let smooth = run(&r)?;
    assert_eq!(smooth[0]["layers"][0]["kind"], "kde");
    for field in ["kind", "mean", "ess", "hpd95", "frequencies"] {
        assert_eq!(discrete[0][field], smooth[0][field]);
    }
    set(&mut r, "workspace", "true");
    let (work, svg) = exported_svg(&mut r, dir.path(), "integer")?;
    assert!(svg.contains(r#"fill-opacity="0.082""#));
    let p = smooth[0]["preview"][0]["points"].as_array().unwrap();
    let q = work[0]["workspace"]["density"].as_array().unwrap();
    assert!(!q.is_empty());
    assert!(q.iter().all(|k| p.contains(k)));
    Ok(())
}

#[test]
fn numeric_facets_share_only_like_parameters_and_preserve_ink() -> Result<()> {
    let dir = tempfile::tempdir()?;
    for kind in ["histogram", "density"] {
        let mut r = command(dir.path(), &["alpha", "beta"])?;
        set(&mut r, "panel", kind);
        set(&mut r, "plot-columns", "1/3");
        set(&mut r, "legend", "top");
        let (full, one) = exported_svg(&mut r, dir.path(), kind)?;
        assert_eq!(square_panes(&one), 1);
        set(&mut r, "plot-layout", "parameter");
        let (split, two) = exported_svg(&mut r, dir.path(), &format!("{kind}-split"))?;
        assert_eq!(square_panes(&two), 2);
        assert_eq!(full, split);
        assert!(two.contains(">alpha</text>") && two.contains(">beta</text>"));
        set(&mut r, "plot-x-ranges", "70..100,140..200");
        let (zoomed, zoom) = exported_svg(&mut r, dir.path(), &format!("{kind}-zoom"))?;
        assert_eq!(zoomed, full);
        assert!(zoom.contains(">100</text>") && zoom.contains(">200</text>"));
        set(&mut r, "plot-layers", "2");
        set(&mut r, "plot-x-ranges", "140..200");
        set(&mut r, "legend", "none");
        let (last, image) = exported_svg(&mut r, dir.path(), &format!("{kind}-one"))?;
        assert_eq!(last, full);
        assert_eq!(square_panes(&image), 1);
        assert!(!image.contains("alpha"));
        let color = full[0]["preview"][1]["paint"]["color"].as_str().unwrap();
        assert!(image.contains(&format!("stroke=\"{color}\"")));
        let out = dir.path().join("invalid.svg");
        set(&mut r, "svg", out.to_str().unwrap());
        for bad in ["0", "2,2", "3", "word"] {
            set(&mut r, "plot-layers", bad);
            assert!(run(&r).is_err());
            assert!(!out.exists());
        }
    }
    let mut r = command(dir.path(), &["alpha", "beta"])?;
    let second = dir.path().join("other.log");
    std::fs::copy(&r.inputs[0], &second)?;
    r.inputs.push(second);
    set(&mut r, "panel", "trace");
    set(&mut r, "plot-layout", "parameter");
    let (_, overlay) = exported_svg(&mut r, dir.path(), "parameters")?;
    assert_eq!(square_panes(&overlay), 2);
    set(&mut r, "plot-layout", "layer");
    set(&mut r, "x-range", "9007199254780993..9007199254800993");
    // Without display-burnin the origin is the first retained sample.
    let (_, trimmed) = exported_svg(&mut r, dir.path(), "retained")?;
    assert_eq!(
        trimmed
            .matches(">Original state - 9007199254780993</text>")
            .count(),
        4
    );
    assert_eq!(trimmed.matches(">20000</text>").count(), 4);
    set(&mut r, "display-burnin", "true");
    let (_, lanes) = exported_svg(&mut r, dir.path(), "lanes")?;
    assert_eq!(
        lanes
            .matches(">Original state - 9007199254740993</text>")
            .count(),
        4
    );
    assert_eq!(square_panes(&lanes), 4);
    assert!(lanes.contains(">40000</text>") && lanes.contains(">60000</text>"));
    assert!(!lanes.contains("No finite observations"));
    Ok(())
}

#[test]
fn facet_order_and_category_identity_across_chains() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = command(dir.path(), &["alpha", "beta"])?;
    let next = dir.path().join("second.log");
    let other = read_to_string(&r.inputs[0])?
        .replace("rust red", "amber")
        .replace("pale blue", "rust red");
    write(&next, other)?;
    r.inputs.push(next);
    set(&mut r, "plot-slots", "2,5");
    set(&mut r, "panel", "trace");
    set(&mut r, "legend", "none");
    set(&mut r, "plot-layout", "layer");
    let (_, lanes) = exported_svg(&mut r, dir.path(), "chains")?;
    let mut rest = lanes.as_str();
    for name in [
        "Chain 2 · alpha",
        "Chain 5 · alpha",
        "Chain 2 · beta",
        "Chain 5 · beta",
    ] {
        rest = rest.split_once(name).unwrap().1;
    }
    r.columns = vec!["cat".into()];
    set(&mut r, "panel", "bar");
    set(&mut r, "plot-layout", "overlay");
    let (_, aligned) = exported_svg(&mut r, dir.path(), "categories")?;
    assert_eq!(square_panes(&aligned), 1);
    for name in ["pale blue", "dark blue", "rust red", "amber"] {
        assert_eq!(aligned.matches(&format!(">{name}</text>")).count(), 1);
    }
    let bars = aligned
        .split("clip-path=")
        .nth(1)
        .unwrap()
        .split("<rect x=\"")
        .skip(1)
        .map(|s| s.split('"').next().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(bars.len(), 6);
    assert_eq!(
        bars[..3].iter().filter(|x| bars[3..].contains(x)).count(),
        2
    );
    Ok(())
}
