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
