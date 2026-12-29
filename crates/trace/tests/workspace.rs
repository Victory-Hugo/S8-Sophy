//! Workspace checks use the public Rust request and the exact JSON transport.
use serde_json::{Value, json};
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{
    fs::{read_to_string, write},
    path::PathBuf,
};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/inputs")
        .join(name)
}

fn workspace(inputs: Vec<PathBuf>) -> Request {
    Request {
        action: Action::Trace,
        burnin: Some(Burnin::Samples(0)),
        inputs,
        columns: vec!["x".into()],
        options: [
            ("workspace", "true"),
            ("preview-width", "4"),
            ("panel", "trace"),
        ]
        .map(|(k, v)| (k.into(), v.into()))
        .into(),
        threads: 1,
        ..Default::default()
    }
}

fn index(r: &Request) -> Request {
    let mut result = r.clone();
    result.options.remove("workspace");
    result
        .options
        .insert("workspace-index".into(), "true".into());
    result
}

fn run(r: &Request) -> anyhow::Result<Value> {
    let mut b = vec![];
    sophy_trace::run(r, &Context::default(), &mut b)?;
    Ok(serde_json::from_slice(&b)?)
}

#[test]
fn four_profiles_preserve_order_and_original_statistics() -> anyhow::Result<()> {
    for (profile, median, high) in [
        (Compat::Sophy, 2.5, 100.),
        (Compat::Beastx, 2., 100.),
        (Compat::Tracer, 2., 100.),
        (Compat::Beast2, 3., 3.),
    ] {
        let mut original = None;
        for name in ["stats4.log", "stats4-shuffled.log"] {
            let mut r = workspace(vec![fixture(name)]);
            r.compat = profile;
            let row = &run(&r)?[0];
            let view = &row["workspace"];
            assert!(row.get("preview").is_none() && row.get("layers").is_none());
            assert_eq!(view["unit"], "");
            assert_eq!(row["median"], median);
            assert_eq!(view["summary"]["hpd95"], json!([1., high]));
            assert_eq!(view["summary"]["mean"], 26.5);
            assert_eq!(view["summary"]["rhat"], Value::Null);
            assert!(
                view["summary"]["rhat_reason"]
                    .as_str()
                    .unwrap()
                    .contains("two chains")
            );
            assert_eq!(
                view["density"].as_array().unwrap().len().clamp(2, 512),
                view["density"].as_array().unwrap().len()
            );
            assert_eq!(view["summary"]["ess"], run(&index(&r))?[0]["ess"]);
            let expected: Vec<_> = read_to_string(&r.inputs[0])?
                .lines()
                .skip(1)
                .map(|s| {
                    let (x, y) = s.split_once('\t').unwrap();
                    json!([x, y.parse::<f64>().unwrap()])
                })
                .collect();
            assert_eq!(view["segments"], json!([expected]));
            if let Some(earlier) = original {
                assert_ne!(view["segments"], earlier);
            }
            original = Some(view["segments"].clone());
            r.options.remove("workspace");
            let base = &run(&r)?[0];
            for key in [
                "retained", "mean", "sd", "ess", "median", "hpd95", "act", "mcse", "count",
                "warnings",
            ] {
                assert_eq!(row[key], base[key], "{profile} {key}");
            }
            assert!(base.get("workspace").is_none());
        }
    }
    Ok(())
}

#[test]
fn real_burn_boundaries_are_independent_of_plot_resolution() -> anyhow::Result<()> {
    let mut r = workspace(vec![fixture("burn10005.log")]);
    for (burn, removed) in [
        (Burnin::Samples(1001), 1001),
        (Burnin::States(1_000_001), 1001),
        (Burnin::Percent(10), 1000),
    ] {
        r.burnin = Some(burn);
        let row = &run(&r)?[0];
        let view = &row["workspace"];
        assert_eq!(row["retained"], 10005 - removed);
        assert_eq!(row["removed"], removed);
        assert_eq!(view["first_retained_state"], (removed * 1000).to_string());
        assert_eq!(
            view["burnin_segments"][0]
                .as_array()
                .unwrap()
                .last()
                .unwrap()[0],
            ((removed - 1) * 1000).to_string()
        );
        assert_eq!(view["segments"][0][0][0], (removed * 1000).to_string());
        assert_eq!(view["last_retained_state"], "10004000");
        assert!(view["segments"][0].as_array().unwrap().len() <= 16);
        let mut ordinary = r.clone();
        ordinary.options.clear();
        let base = &run(&ordinary)?[0];
        for key in [
            "first_state",
            "last_state",
            "retained",
            "ess",
            "mean",
            "hpd95",
        ] {
            assert_eq!(row[key], base[key], "{burn} {key}");
        }
    }
    Ok(())
}

#[test]
fn state_precision_extrema_order_and_bounded_size() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("large.log");
    let start = (1i128 << 87) + 13;
    let mut data = String::from("state\tx\n");
    for i in 0..1025 {
        let v = match i {
            29 => 150.,
            49 => -300.,
            291 => -500.,
            303 => 30.,
            _ => 0.5,
        };
        data.push_str(&format!("{}\t{v}\n", start + i));
    }
    write(&p, data)?;
    let mut r = workspace(vec![p]);
    let narrow = &run(&r)?[0];
    let v = &narrow["workspace"];
    assert_eq!(v["state_min"], start.to_string());
    assert_eq!(v["state_max"], (start + 1024).to_string());
    let points = v["segments"][0].as_array().unwrap();
    assert!(points.len() <= 16);
    let ids: Vec<_> = points
        .iter()
        .map(|pair| pair[0].as_str().unwrap().parse::<i128>().unwrap() - start)
        .collect();
    assert_eq!(&ids[..8], &[0, 29, 49, 255, 256, 291, 303, 511]);
    assert_eq!(ids.last(), Some(&1024));
    r.options.insert("preview-width".into(), "2048".into());
    let wide = &run(&r)?[0];
    assert_eq!(
        wide["workspace"]["segments"][0].as_array().unwrap().len(),
        1025
    );
    assert_eq!(wide["workspace"]["summary"], v["summary"]);
    assert_eq!(wide["workspace"]["density"], v["density"]);
    assert_eq!(wide["ess"], narrow["ess"]);
    Ok(())
}

#[test]
fn rollback_gaps_and_filtered_samples_do_not_create_phantom_diagnostics() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("restart.log");
    write(
        &p,
        "state\tx\n0\t1\n10\t2\n20\t3\n0\t4\n10\t5\n20\t6\n30\t7\n40\t8\n",
    )?;
    let mut r = workspace(vec![p]);
    let row = &run(&r)?[0];
    assert_eq!(row["workspace"]["restarts"], 1);
    assert_eq!(row["workspace"]["segments"].as_array().unwrap().len(), 2);
    assert_eq!(row["mean"], 4.5);
    for key in ["act", "ess", "mcse", "last_lag"] {
        assert!(row[key].is_null(), "{key}");
    }
    assert!(
        row["workspace"]["ess_reason"]
            .as_str()
            .unwrap()
            .contains("restart")
    );
    assert_eq!(run(&index(&r))?[0]["ess"], Value::Null);
    r.thin = 4;
    let thin = run(&r)?;
    assert_eq!(
        thin[0]["workspace"]["segments"],
        json!([[["0", 1.]], [["10", 5.]]])
    );
    assert_eq!(thin[0]["ess"], Value::Null);
    r.thin = 1;
    r.burnin = Some(Burnin::Samples(3));
    let kept = &run(&r)?[0];
    assert!(kept["ess"].is_number());
    assert_eq!(
        kept["workspace"]["burnin_segments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(kept["workspace"]["segments"].as_array().unwrap().len(), 1);
    r.burnin = Some(Burnin::States(10));
    assert!(run(&r).unwrap_err().to_string().contains("restarted"));
    r.burnin = Some(Burnin::Samples(0));
    r.options.remove("workspace");
    assert!(run(&r).is_err());
    r.options.insert("workspace".into(), "true".into());
    write(
        &r.inputs[0],
        "state\tx\n0\t1\n10\t2\n20\tNA\n30\t3\n40\t4\n80\t5\n90\t6\n",
    )?;
    let broken = &run(&r)?[0];
    assert_eq!(broken["workspace"]["gaps"], 2);
    assert_eq!(broken["workspace"]["segments"].as_array().unwrap().len(), 3);
    assert!(broken["ess"].is_null());
    assert_eq!(broken["count"], 6);
    assert_eq!(broken["mean"], 3.5);
    r.options.insert("missing".into(), "error".into());
    assert!(run(&r).is_err());
    r.options.remove("missing");
    write(&r.inputs[0], "state\tx\n0\t10\n10\t0\n20\t20\n30\t30\n")?;
    r.options.insert("filter".into(), "x=1..".into());
    assert_eq!(
        run(&r)?[0]["workspace"]["segments"],
        json!([[["0", 10.]], [["20", 20.], ["30", 30.]]])
    );
    Ok(())
}

#[test]
fn unequal_axes_use_declared_prefix_only_for_rank_diagnostics() -> anyhow::Result<()> {
    let mut r = workspace(vec![fixture("stats10.log"), fixture("stats20.log")]);
    let rows = run(&r)?;
    let v = &rows[0]["workspace"];
    assert_eq!(v["state_min"], "0");
    assert_eq!(v["state_max"], "19000");
    assert_eq!(v["last_retained_state"], "9000");
    assert_eq!(rows[1]["workspace"]["last_retained_state"], "19000");
    assert_eq!(rows[1]["workspace"]["state_max"], "19000");
    assert_eq!(v["summary"]["count"], 30);
    assert!(v["summary"]["rhat"].is_null());
    assert!(
        v["summary"]["rhat_reason"]
            .as_str()
            .unwrap()
            .contains("unequal")
    );
    assert!(rows[1]["workspace"].get("summary").is_none());
    assert!(rows[1].get("diagnostics").is_none());
    let totals = &run(&index(&r))?[0];
    assert_eq!(totals["ess"], v["summary"]["ess"]);
    assert_eq!(totals["count"], 30);
    r.options.insert("common-prefix".into(), "true".into());
    let aligned = &run(&r)?[0];
    let summary = &aligned["workspace"]["summary"];
    assert!(summary["rhat"].is_number());
    assert_eq!(summary["rhat_reason"], Value::Null);
    assert_eq!(aligned["diagnostics"]["used"], json!([10, 10]));
    assert_eq!(aligned["diagnostics"]["discarded"], json!([0, 10]));
    assert_eq!(
        aligned["diagnostics"]["state_ranges"],
        json!([["0", "9000"], ["0", "9000"]])
    );
    for key in ["count", "mean", "hpd95", "ess"] {
        assert_eq!(summary[key], v["summary"][key]);
    }
    r.chain_burnin.insert(2, Burnin::Percent(100));
    let zero = run(&r)?;
    assert_eq!(zero[1]["retained"], 0);
    assert_eq!(zero[1]["first_state"], Value::Null);
    assert_eq!(zero[1]["last_state"], Value::Null);
    assert_eq!(zero[1]["first_index"], Value::Null);
    assert_eq!(zero[1]["last_index"], Value::Null);
    assert_eq!(zero[1]["workspace"]["segments"], json!([]));
    assert_eq!(zero[1]["workspace"]["first_retained_state"], Value::Null);
    assert_eq!(zero[0]["workspace"]["summary"]["count"], 10);
    assert_eq!(zero[0]["workspace"]["summary"]["ess"], Value::Null);
    assert!(
        zero[1]["workspace"]["density_reason"]
            .as_str()
            .unwrap()
            .contains("no retained")
    );
    r.burnin = Some(Burnin::Samples(100));
    let emptied = &run(&r)?[0]["workspace"];
    assert_eq!(emptied["summary"]["count"], 0);
    assert_eq!(emptied["summary"]["mean"], Value::Null);
    assert_eq!(emptied["summary"]["hpd95"], Value::Null);
    assert_eq!(run(&index(&r))?[0]["count"], 0);
    Ok(())
}

#[test]
fn index_and_view_agree_for_missing_parameters_categories_and_constant_draws() -> anyhow::Result<()>
{
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("first.log");
    let b = dir.path().join("other.log");
    write(
        &a,
        "state\tx\tgroup\tconstant\tbad\tonlyA\n0\t5\ta\t3\tNA\t1\n10\t2\tb\t3\tinf\t2\n20\t8\tb\t3\t-inf\t3\n30\t4\ta\t3\tNaN\t4\n",
    )?;
    write(
        &b,
        "state\tconstant\tgroup\tx\tbad\n0\t3\tb\t4\t?\n10\t3\ta\t8\t.\n20\t3\ta\t4\tNaN\n30\t3\tc\t3\tN/A\n",
    )?;
    let mut r = workspace(vec![a, b]);
    let mut idx = index(&r);
    idx.columns.clear();
    idx.options.insert("column-batch".into(), "2".into());
    let table = run(&idx)?;
    assert_eq!(table.as_array().unwrap().len(), 5);
    for (i, name) in ["x", "group", "constant", "bad", "onlyA"]
        .iter()
        .enumerate()
    {
        r.columns = vec![(*name).into()];
        let rows = run(&r)?;
        let summary = &rows[0]["workspace"]["summary"];
        assert_eq!(table[i]["column"], *name);
        assert_eq!(table[i]["ess"], summary["ess"]);
        assert_eq!(table[i]["count"], summary["count"]);
        assert_eq!(table[i]["ess_reason"], summary["ess_reason"]);
        assert_eq!(table[i]["ess_method"], summary["ess_method"]);
        match *name {
            "group" => {
                assert_eq!(rows[0]["workspace"]["labels"], json!(["a", "b", "c"]));
                assert_eq!(rows[1]["workspace"]["labels"], json!(["a", "b", "c"]));
                assert_eq!(rows[1]["workspace"]["segments"][0][0][1], 1.);
                assert_eq!(rows[1]["workspace"]["segments"][0][3][1], 2.);
                assert!(summary["mean"].is_null());
                assert!(summary["ess"].is_null());
                assert_eq!(rows[0]["workspace"]["density"], json!([]));
            }
            "constant" => {
                assert_eq!(rows[0]["workspace"]["ess_reason"], "constant draws");
                assert_eq!(rows[1]["workspace"]["density_reason"], "constant draws");
                assert_eq!(summary["mean"], 3.);
                assert!(summary["rhat"].is_null());
            }
            "bad" => {
                assert_eq!(
                    rows[0]["missing_reasons"],
                    json!({"absent":1,"positive_infinity":1,"negative_infinity":1,"nan":1})
                );
                assert_eq!(summary["count"], 0);
                assert_eq!(rows[0]["workspace"]["segments"], json!([]));
            }
            "onlyA" => {
                assert_eq!(summary["count"], 4);
                assert_eq!(summary["mean"], 2.5);
                assert_eq!(rows[1]["parameter_absent"], true);
                assert_eq!(
                    rows[1]["workspace"]["ess_reason"],
                    "parameter absent from chain"
                );
                assert_eq!(summary["rhat_reason"], "parameter absent from a chain");
            }
            _ => assert!(table[i]["ess"].is_number()),
        }
    }
    Ok(())
}

#[test]
fn delphy_clock_intervals_and_time_origins_are_explicit() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("d.log");
    write(
        &p,
        "Sample\tnumMuts\tlikelihood_really_logG\tTreeHeight\tage(root)\tclock.rate\n0\t1\t-4\t1\t2020\t0.03\n10\t2\t-5\t2\t2021\t0.04\n25\t3\t-6\t3\t2022\t0.02\n35\t4\t-7\t4\t2023\t0.05\n",
    )?;
    let mut r = workspace(vec![p]);
    for (name, unit) in [
        ("TreeHeight", "years before latest tip"),
        ("age(root)", "calendar year"),
        ("clock.rate", "per year"),
    ] {
        r.columns = vec![name.into()];
        let row = &run(&r)?[0];
        assert_eq!(row["workspace"]["unit"], unit);
        assert_eq!(row["workspace"]["gaps"], 0);
        assert_eq!(row["act_unit"], "retained_draws");
        assert!(row["ess"].is_number());
        assert_eq!(row["workspace"]["segments"][0][2][0], "25");
    }
    Ok(())
}

#[test]
fn exact_vector_and_tsv_exports_keep_real_states_and_boundaries() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("trace.log");
    let svg = dir.path().join("trace.svg");
    let tsv = dir.path().join("trace.tsv");
    write(&p, "state\tx\n0\t1\n100\t9\n200\t2\n0\t4\n100\t5\n200\t7\n")?;
    let mut r = workspace(vec![p]);
    for (key, path) in [("svg", &svg), ("panel-data", &tsv)] {
        r.options
            .insert(key.into(), path.to_string_lossy().into_owned());
    }
    let data = run(&r)?;
    assert!(!data[0].as_object().unwrap().contains_key("layers"));
    assert_eq!(
        data[0]["workspace"]["segments"].as_array().unwrap().len(),
        2
    );
    let svg = read_to_string(svg)?;
    let trace = svg
        .lines()
        .find(|line| line.contains("stroke-linejoin=\"round\""))
        .unwrap();
    assert!(trace.contains("M") && trace.matches('M').count() >= 2);
    let tsv = read_to_string(tsv)?;
    assert_eq!(tsv.lines().count(), 7);
    assert_eq!(
        tsv.lines()
            .skip(1)
            .map(|line| line.split('\t').nth(11).unwrap())
            .collect::<Vec<_>>(),
        ["0", "100", "200", "0", "100", "200"]
    );
    Ok(())
}

#[test]
fn invalid_requests_are_rejected_before_scanning() {
    let r = workspace(vec!["missing.log".into()]);
    let mut a = r.clone();
    a.columns.push("second".into());
    assert!(run(&a).unwrap_err().to_string().contains("exactly one"));
    for (key, value) in [
        ("preview-width", "3"),
        ("preview-width", "2049"),
        ("panel", "kde"),
        ("workspace-index", "true"),
        ("combined", "true"),
    ] {
        let mut a = r.clone();
        a.options.insert(key.into(), value.into());
        assert!(sophy_trace::validate_options(&a).is_err());
    }
    let mut a = r.clone();
    a.action = Action::Analyse;
    assert!(sophy_trace::validate_options(&a).is_err());
    a.action = Action::Trace;
    a.format = sophy_model::Format::Tsv;
    assert!(sophy_trace::validate_options(&a).is_err());
}

#[test]
fn exact_burnin_threshold_and_memory_limited_index() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("large-state.log");
    let origin = 1i128 << 93;
    let mut data = String::from("state\tx\tb\tc\td\te\tf\tg\th\n");
    for i in 0..1024 {
        let value = (i * 17) % 29;
        data.push_str(&format!(
            "{}\t{value}.0\t0.1\t1\t2\t3\t4\t5\t6\n",
            origin + i
        ));
    }
    write(&path, data)?;
    let mut r = workspace(vec![path]);
    r.burnin = Some(Burnin::States(origin + 123));
    let row = &run(&r)?[0];
    assert_eq!(row["burnin"]["states"], (origin + 123).to_string());
    assert_eq!(
        row["workspace"]["first_retained_state"],
        (origin + 123).to_string()
    );
    let mut idx = index(&r);
    idx.columns.clear();
    idx.memory_limit = 70 * 1024;
    let table = run(&idx)?;
    assert_eq!(table.as_array().unwrap().len(), 8);
    assert_eq!(table[0]["ess"], row["ess"]);
    idx.memory_limit = 16 * 1024;
    assert!(
        run(&idx)
            .unwrap_err()
            .chain()
            .any(|cause| cause.to_string().contains("memory budget"))
    );
    Ok(())
}

fn cached(r: &Request, cache: &sophy_trace::PreviewCache) -> anyhow::Result<(Value, bool)> {
    let ctx = Context {
        timeline: Some(Default::default()),
        ..Default::default()
    };
    let mut bytes = vec![];
    sophy_trace::run_with_cache(r, &ctx, &mut bytes, Some(cache))?;
    let hit = ctx
        .timeline
        .unwrap()
        .events()
        .iter()
        .any(|(label, _)| *label == "trace_cache_hit");
    Ok((serde_json::from_slice(&bytes)?, hit))
}

#[test]
fn projected_columns_are_exact_and_scoped_to_the_selected_input_version() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let p = d.path().join("a.log");
    let q = d.path().join("b.log");
    write(
        &p,
        "state\tx\ty\n0\t1.5\t10.0\n5\t2.5\t25.0\n10\t3.5\t30.0\n15\t4.5\t65.0\n",
    )?;
    write(
        &q,
        "state\tx\ty\n0\t4.5\t15.0\n5\t5.5\t45.0\n10\t3.0\t55.0\n15\t7.0\t75.0\n",
    )?;
    let mut r = workspace(vec![p.clone(), q]);
    r.burnin = Some(Burnin::Samples(1));
    let mut idx = index(&r);
    idx.columns.push("y".into());
    let cache = Default::default();
    let (rows, hit) = cached(&idx, &cache)?;
    assert!(!hit);
    for (i, name) in ["x", "y"].iter().enumerate() {
        r.columns = vec![name.to_string()];
        let (snapshot, hit) = cached(&r, &cache)?;
        assert!(hit);
        assert_eq!(snapshot, run(&r)?);
        for k in ["mean", "median", "sd", "mcse", "hpd95", "ess", "count"] {
            assert_eq!(snapshot[0]["workspace"]["summary"][k], rows[i][k], "{k}");
            for chain in 0..2 {
                assert_eq!(snapshot[chain][k], rows[i]["chains"][chain][k], "{k}");
            }
        }
        let mut panel = r.clone();
        panel.options.remove("workspace");
        panel.options.insert("panel".into(), "density".into());
        let (display, hit) = cached(&panel, &cache)?;
        assert!(hit);
        assert_eq!(display, run(&panel)?);
    }
    let fresh = Default::default();
    assert!(!cached(&r, &fresh)?.1);
    for (key, value) in [
        ("filter", "x=2.5..7.0"),
        ("until-state", "10"),
        ("types", "y=real"),
    ] {
        let mut modified = r.clone();
        modified.options.insert(key.into(), value.into());
        if let Ok(expected) = run(&modified) {
            let (actual, hit) = cached(&modified, &cache)?;
            assert!(!hit);
            assert_eq!(actual, expected);
        } else {
            assert!(cached(&modified, &cache).is_err());
        }
    }
    let mut other = r.clone();
    other.thin = 2;
    assert!(!cached(&other, &cache)?.1);
    other = r.clone();
    other.chain_burnin.insert(2, Burnin::Samples(2));
    assert!(!cached(&other, &cache)?.1);
    other = r.clone();
    other.inputs.reverse();
    assert!(!cached(&other, &cache)?.1);
    let old = run(&r)?;
    let next = d.path().join("replacement");
    write(
        &next,
        "state\tx\ty\n0\t1.5\t10.0\n5\t2.5\t95.0\n10\t3.5\t30.0\n15\t4.5\t65.0\n",
    )?;
    std::fs::remove_file(&p)?;
    std::fs::rename(&next, &p)?;
    let (current, hit) = cached(&r, &cache)?;
    assert!(!hit);
    assert_ne!(old, current);
    assert_eq!(current, run(&r)?);
    Ok(())
}

#[test]
fn zoom_projects_again_from_exact_states_and_omits_no_selected_spike() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let file = d.path().join("d.log");
    let base = 1_i128 << 99;
    let mut data = String::from("state\tx\ty\n");
    for i in 0..1200 {
        let value = match i {
            50 => 1e6,
            101 => -500.,
            103 => 350.,
            _ => 1.0,
        };
        data.push_str(&format!("{}\t{value:.2}\t{:.2}\n", base + i, -value));
    }
    write(&file, data)?;
    let mut r = workspace(vec![file.clone(), file]);
    let full = run(&r)?;
    r.columns.push("y".into());
    r.options.insert("workspace-columns".into(), "true".into());
    r.options.insert(
        "workspace-range".into(),
        format!("{}..{}", base + 100, base + 104),
    );
    let zoom = run(&r)?;
    assert_eq!(zoom.as_array().unwrap().len(), 4);
    assert_eq!(
        zoom[0]["workspace"]["summary"],
        full[0]["workspace"]["summary"]
    );
    for (i, row) in zoom.as_array().unwrap().iter().enumerate() {
        assert_eq!(row["chain"], i % 2 + 1);
        assert_eq!(row["column"], if i < 2 { "x" } else { "y" });
        let view = &row["workspace"];
        assert_eq!(view["state_min"], base.to_string());
        assert_eq!(view["state_max"], (base + 1199).to_string());
        let points = view["segments"][0].as_array().unwrap();
        assert_eq!(points.len(), 5);
        assert_eq!(points[1][1], if i < 2 { -500. } else { 500. });
        assert_eq!(points[3][1], if i < 2 { 350. } else { -350. });
        assert_eq!(row["retained"], 1200);
    }
    r.options.insert("workspace-range".into(), "5..3".into());
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn complete_correlation_cells_keep_undefined_separate_from_zero() -> anyhow::Result<()> {
    let d = tempfile::tempdir()?;
    let path = d.path().join("c.log");
    let mut data = String::from("state\tx\ty\tz\n");
    for i in 0..200 {
        data.push_str(&format!("{i}\t{i}.0\t-{}.0\t4.0\n", i + 1));
    }
    write(&path, data)?;
    let mut r = workspace(vec![path.clone(), path]);
    r.columns = vec!["x".into(), "y".into(), "z".into()];
    r.options.remove("workspace");
    r.options.insert("independent".into(), "true".into());
    r.options.insert("panel".into(), "correlation".into());
    let rows = run(&r)?;
    for i in 0..2 {
        let points = &rows[0]["preview"][i]["points"];
        assert_eq!(points.as_array().unwrap().len(), 9);
        assert_eq!(rows[0]["layers"][i]["x_labels"], json!(["x", "y", "z"]));
        assert!((points[1][1].as_f64().unwrap() + 1.).abs() < 1e-12);
        assert_eq!(points[2], json!([2, null]));
    }
    Ok(())
}
