//! Synthetic, hand-checkable trajectories. No upstream runtime required.
use serde_json::Value;
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{fs::write, path::Path};
fn run(r: &Request) -> anyhow::Result<Value> {
    let mut data = vec![];
    sophy_trace::run(r, &Context::default(), &mut data)?;
    Ok(serde_json::from_slice(&data)?)
}
fn request(path: &Path, model: &str) -> Request {
    Request {
        action: Action::Demography,
        burnin: Some(Burnin::Samples(0)),
        inputs: vec![path.into()],
        options: [("model", model), ("bins", "5"), ("max-height", "4")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into(),
        ..Request::default()
    }
}
fn set(r: &mut Request, k: &str, v: &str) {
    r.options.insert(k.to_owned(), v.to_owned());
}
fn close(x: &Value, expected: f64) {
    let a = x.as_f64().unwrap();
    assert!(
        (a - expected).abs() < 1e-10 * expected.abs().max(1.),
        "{a} vs {expected}"
    );
}

#[test]
fn parameterisations_equivalence_and_transitions() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("parameters.log");
    let rate = std::f64::consts::LN_2;
    let header = "state\tpopulationSize\tgrowthRate\tdoublingTime\tshape\tancestralProportion\tancestralSize\tduration\ttransitionTime\ttransitionTime2\tspikeFactor\tspikeTime\trate2\trate3\tlogisticRate\tancestralRate\trootHeight\tlogN\n";
    let row = format!(
        "\t20.0\t{rate}\t1.0\t2.0\t0.25\t5.0\t2.0\t1.0\t3.0\t4.0\t1.0\t{}\t0.0\t{rate}\t{}\t4.0\t{}\n",
        2. * rate,
        2. * rate,
        20f64.ln()
    );
    write(&log, format!("{header}0{row}1{row}"))?;
    let names = "constant,exponential,exponential-doubling,logistic,logistic-doubling,expansion,expansion-doubling,constant-exponential,constant-logistic,constant-exponential-constant-size,constant-exponential-constant-rate,exponential-exponential,exponential-logistic,boom-bust,two-epoch,three-epoch";
    let mut r = request(&log, "temporal");
    set(&mut r, "overlay", names);
    set(&mut r, "map", "n0=exp(logN)");
    let result = run(&r)?;
    assert_eq!(result.as_array().unwrap().len(), 16);
    for i in 0..16 {
        close(&result[i]["points"][0]["mean"], 20.);
    }
    for (a, b) in [(1, 2), (3, 4), (5, 6), (9, 10), (11, 14)] {
        for k in 0..5 {
            close(
                &result[a]["points"][k]["mean"],
                result[b]["points"][k]["mean"].as_f64().unwrap(),
            );
        }
    }
    for (i, k, expected) in [
        (0, 4, 20.),
        (1, 2, 5.),
        (3, 2, 10.),
        (5, 1, 12.5),
        (7, 4, 10.),
        (8, 2, 12.5),
        (9, 1, 20.),
        (9, 3, 5.),
        (11, 2, 2.5),
        (12, 2, 7.5),
        (13, 1, 80.),
        (13, 2, 40.),
        (15, 3, 0.625),
        (15, 4, 0.625),
    ] {
        close(&result[i]["points"][k]["mean"], expected)
    }
    set(&mut r, "map", "n0=const:-2");
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn grid_calendar_root_and_density() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("root.log");
    let mut text = String::from("state\tn0\ttreeModel.rootHeight\ttime\n");
    for i in 0..40 {
        let x = if i == 39 { 150 } else { i + 1 };
        text.push_str(&format!("{i}\t{x}\t{x}\t{}\n", i % 4))
    }
    write(&log, text)?;
    let mut r = request(&log, "temporal");
    set(&mut r, "overlay", "constant,time-density");
    set(&mut r, "density-column", "time");
    set(&mut r, "time-range", "2020-01-01..2026-01-01");
    set(&mut r, "age-of-youngest", "2024-01-01");
    set(&mut r, "bins", "7");
    let v = run(&r)?;
    assert_eq!(v[0]["grid"], v[1]["grid"]);
    assert_eq!(v[0]["points"][0]["count"], 0);
    close(&v[0]["points"][2]["time"], 2024.);
    close(&v[0]["points"][2]["height"], 0.);
    close(&v[0]["points"][3]["upper"], 41.775);
    close(&v[0]["root"]["hpd95"][1], 38.);
    close(&v[1]["points"][2]["mean"], 0.25);
    assert!(v[0]["points"][0]["mean"].is_null());
    r.options.remove("time-range");
    r.options.remove("age-of-youngest");
    set(&mut r, "max-height", "median");
    close(&run(&r)?[0]["grid"]["max_height"], 20.5);
    r.compat = Compat::Tracer;
    let v = run(&r)?;
    close(&v[0]["grid"]["max_height"], 20.);
    close(&v[0]["points"][0]["upper"], 39.);
    assert_eq!(v[1]["points"][1]["count"], 40);
    Ok(())
}

fn paired(dir: &Path, states: &[i128], tree_states: &[i128]) -> anyhow::Result<Request> {
    let log = dir.join("history.log");
    let trees = dir.join("history.trees");
    let mut data =
        String::from("state\tpop1\tpop2\tpop3\tgroup1\tgroup2\tlogPop1\tlogPop2\tskygrid.cutOff\n");
    for (i, s) in states.iter().enumerate() {
        data.push_str(&format!(
            "{s}\t{}\t40\t80\t1\t1\t{}\t{}\t{}\n",
            10 + i,
            10f64.ln(),
            40f64.ln(),
            2 + i
        ));
    }
    write(&log, data)?;
    let mut text = String::from("#NEXUS\nBegin trees;\n");
    for s in tree_states {
        text.push_str(&format!("tree STATE_{s} = [&R] ((a:2,b:2):2,c:3);\n"))
    }
    text.push_str("End;\n");
    write(&trees, text)?;
    let mut r = request(&log, "skyline");
    set(&mut r, "trees", trees.to_str().unwrap());
    set(&mut r, "populations", "pop1,pop2");
    Ok(r)
}
#[test]
fn event_boundaries_and_interpolation() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = paired(dir.path(), &[0, 1000], &[0, 1000])?;
    let v = run(&r)?;
    close(&v[0]["points"][2]["mean"], 10.5);
    close(&v[0]["points"][3]["mean"], 40.);
    set(&mut r, "change", "linear");
    assert!(run(&r).is_err());
    set(&mut r, "populations", "pop");
    let v = run(&r)?;
    close(&v[0]["points"][1]["mean"], 25.25);
    close(&v[0]["points"][3]["mean"], 60.);
    set(&mut r, "growth-rate", "true");
    close(&run(&r)?[0]["points"][3]["mean"], -0.5 * 2f64.ln());
    r.options.remove("growth-rate");
    set(&mut r, "change", "exponential");
    close(&run(&r)?[0]["points"][3]["mean"], (40f64 * 80.).sqrt());
    r.compat = Compat::Tracer;
    let v = run(&r)?;
    assert!(v[0]["points"][1]["mean"].is_null() && v[0]["warnings"][0].is_string());
    set(&mut r, "change", "linear");
    assert_eq!(run(&r)?[0]["points"][3]["count"], 0);
    r.options.remove("change");
    r.options.remove("populations");
    set(&mut r, "model", "skyride,lineages");
    let v = run(&r)?;
    close(&v[0]["points"][1]["mean"], 25.);
    assert_eq!(v[0]["points"][3]["count"], 0);
    close(&v[1]["points"][0]["mean"], 3.);
    r.compat = Compat::Sophy;
    let v = run(&r)?;
    close(&v[0]["points"][3]["mean"], 40.);
    close(&v[1]["points"][0]["mean"], 2.);
    close(&v[1]["points"][1]["mean"], 3.);
    close(&v[1]["points"][3]["mean"], 2.);
    set(&mut r, "model", "skygrid");
    r.options.remove("trees");
    close(&run(&r)?[0]["points"][2]["mean"], 25.);
    Ok(())
}
#[test]
fn state_identity_before_selection_and_restart() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = paired(dir.path(), &[0, 1000, 2000], &[0, 2000])?;
    r.thin = 2;
    let error = run(&r).unwrap_err().to_string();
    assert!(error.contains("1000"), "{error}");
    set(&mut r, "pairing", "intersect");
    let v = run(&r)?;
    assert_eq!(v[0]["pairing"]["missing_trees"], 1);
    assert_eq!(v[0]["retained"], 2);
    close(&v[0]["points"][0]["mean"], 11.);
    r = paired(dir.path(), &[0, 1000, 0, 1000], &[0, 1000, 0, 1000])?;
    r.burnin = Some(Burnin::Samples(2));
    let v = run(&r)?;
    assert_eq!(v[0]["pairing"]["segments"], 2);
    close(&v[0]["points"][0]["mean"], 12.5);
    r.burnin = Some(Burnin::States(1));
    assert!(run(&r).is_err());
    r = paired(dir.path(), &[0, 1000], &[0, 0])?;
    assert!(run(&r).is_err());
    r = paired(dir.path(), &[0, 1000], &[0, 500])?;
    assert!(run(&r).is_err());
    r = paired(dir.path(), &[0, 1], &[0, 1])?;
    write(
        dir.path().join("history.trees"),
        "((a:2,b:2):2,c:3);\n((a:2,b:2):2,c:3);\n",
    )?;
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn skygrid_axes_are_identical_in_vector_and_preview_and_never_transform_summaries()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let log = dir.path().join("grid.log");
    let mut text = String::from(
        "state\trootHeight\tskygrid.cutOff\tskygrid.logPopSize1\tskygrid.logPopSize2\tskygrid.logPopSize3\n",
    );
    for i in 0..40 {
        let delta = i as f64 / 200.;
        text.push_str(&format!(
            "{i}\t{}\t4\t{}\t{}\t{}\n",
            5. + delta,
            6. + delta,
            15. + delta,
            9. + delta
        ));
    }
    write(&log, text)?;
    let mut r = request(&log, "skygrid");
    r.compat = Compat::Tracer;
    r.options.remove("max-height");
    set(&mut r, "preview-width", "100");
    set(&mut r, "solid-interval", "true");
    let f = dir.path().join("grid.svg");
    set(&mut r, "svg", f.to_str().unwrap());
    let v = run(&r)?;
    let trace = &v[0];
    let layer = &trace["preview"][0];
    assert_eq!(layer["axis"]["log"], true);
    assert_eq!(layer["axis"]["x"], serde_json::json!([0., 4.]));
    assert_eq!(layer["axis"]["y"], serde_json::json!([10., 10000000.]));
    assert_eq!(layer["root_lines"][1][1], "Mean");
    let svg = std::fs::read_to_string(f)?;
    assert!(svg.contains("population (log10)") && svg.contains("class=\"credible-band\""));
    assert!(!svg.contains("NaN"));
    set(&mut r, "population-scale", "linear");
    set(&mut r, "center", "mean");
    set(&mut r, "hide-interval", "true");
    let f = dir.path().join("linear.svg");
    set(&mut r, "svg", f.to_str().unwrap());
    let linear = run(&r)?;
    assert_eq!(linear[0]["points"], trace["points"]);
    assert_eq!(linear[0]["root"], trace["root"]);
    assert_eq!(linear[0]["preview"][0]["axis"]["log"], false);
    assert_eq!(linear[0]["preview"][0]["root_lines"][1][1], "Median");
    let svg = std::fs::read_to_string(f)?;
    assert!(!svg.contains("credible-band") && !svg.contains("log10"));
    set(&mut r, "population-scale", "log");
    set(&mut r, "y-range", "0..10");
    r.options.remove("svg");
    assert_eq!(run(&r)?[0]["preview"][0]["axis"]["log"], false);
    Ok(())
}
