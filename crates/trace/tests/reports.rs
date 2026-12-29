use serde_json::Value;
use sophy_model::{Burnin, Compat, Context, Format, Request};
use std::fs::{read_to_string, write};
fn run(r: &Request) -> anyhow::Result<Vec<u8>> {
    let mut data = vec![];
    sophy_trace::run(r, &Context::default(), &mut data)?;
    Ok(data)
}
fn rows(r: &Request) -> Value {
    serde_json::from_slice(&run(r).unwrap()).unwrap()
}
fn request(name: &str) -> Request {
    let input = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/inputs")
        .join(name);
    Request {
        inputs: vec![input],
        ..Request::default()
    }
}
#[test]
fn precise_states_steps_and_unequal_chains() {
    let dir = tempfile::tempdir().unwrap();
    let paths: Vec<_> = ["first.log", "second.log"]
        .map(|n| dir.path().join(n))
        .into_iter()
        .collect();
    for (k, p) in paths.iter().enumerate() {
        let mut log = String::from(if k == 0 {
            "state\talpha\tbeta\n"
        } else {
            "state\tbeta\talpha\n"
        });
        for i in 0..14 + k {
            let (a, b) = if k == 0 { (i, i + 100) } else { (i + 100, i) };
            log.push_str(&format!(
                "{}\t{a}\t{b}\n",
                9007199254740993u64 + i as u64 * 1000
            ));
        }
        write(p, log).unwrap();
    }
    let mut r = Request {
        inputs: paths,
        burnin: Some(Burnin::Samples(1)),
        ..Request::default()
    };
    let data = rows(&r);
    assert_eq!(data[0]["first_state"], 9007199254741993u64);
    assert_eq!(data[2]["column"], "alpha");
    assert_eq!(data[2]["mean"], 7.5);
    assert!(data[0]["diagnostics"]["rhat"].is_null());
    r.options.insert("common-prefix".into(), "true".into());
    r.options.insert("combined".into(), "true".into());
    r.options.insert("diagnostic-step".into(), "3000".into());
    r.options
        .insert("runtime-seconds".into(), "3600,120".into());
    r.options.insert(
        "runtime-source".into(),
        "scheduler active interval (pauses excluded)".into(),
    );
    let data = rows(&r);
    assert_eq!(data[0]["diagnostics"]["discarded"][1], 1);
    assert_eq!(
        data[0]["diagnostics"]["state_ranges"][1][1],
        9007199254753993u64
    );
    assert!(data[0]["diagnostics"]["rhat"].is_number());
    assert_eq!(data[4]["count"], 27);
    assert_eq!(
        data[0]["diagnostic_series"][0]["state"],
        9007199254741993u64
    );
    assert!(
        (data[0]["ess_per_hour"].as_f64().unwrap() - data[0]["ess"].as_f64().unwrap()).abs()
            < 1e-13
    );
}
#[test]
fn profile_burnin() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("nonzero.log");
    let mut input = "state\talpha\n".to_owned();
    for i in 0..15 {
        input.push_str(&format!("{}\t{i}.0\n", 5000 + 1000 * i))
    }
    write(&p, input).unwrap();
    let mut r = Request {
        inputs: vec![p],
        compat: Compat::Beastx,
        ..Request::default()
    };
    assert_eq!(rows(&r)[0]["first_state"], 6000);
    r.burnin = Some(Burnin::States(2500));
    assert_eq!(rows(&r)[0]["first_state"], 7000);
    r.compat = Compat::Sophy;
    assert_eq!(rows(&r)[0]["first_state"], 5000);
    r.compat = Compat::Beast2;
    r.burnin = Some(Burnin::Percent(10));
    assert_eq!(rows(&r)[0]["first_state"], 6000);
    r.burnin = Some(Burnin::Percent(100));
    assert!(run(&r).is_err());
    r.compat = Compat::Beastx;
    r.burnin = None;
    r.options.insert("short".into(), "true".into());
    assert_eq!(rows(&r)[0]["first_state"], 5000);
}
#[test]
fn filter_categories_time_and_exports() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("traces.log");
    write(
        &p,
        "Sample\tx\tcategory\ttime\nmustfail\t1.0\tA B\t2024-03-01\n",
    )
    .unwrap();
    let mut r = Request {
        inputs: vec![p.clone()],
        burnin: Some(Burnin::Samples(1)),
        ..Request::default()
    };
    assert!(run(&r).is_err());
    write(&p,"Sample\tx\tcategory\ttime\n0\t200\tA B\t2024-02-28\n1\t3.00\tA B\t2024-02-29\n2\t\tC\t2024-03-01\n3\t1.0\tC\t2024-03-02\n4\t2\tA B\t2024-03-03\n").unwrap();
    r.options
        .insert("types".into(), "time=time,category=categorical".into());
    let base = rows(&r);
    assert_eq!(base[0]["missing"], 1);
    assert_eq!(base[0]["mean"], 2.);
    assert_eq!(base[1]["mode"], "A B");
    assert_eq!(base[1]["mode_frequency"], 2);
    assert_eq!(base[2]["min"], 2024. + 59. / 366.);
    r.options
        .insert("filter".into(), "x=2..3;category=A B|C".into());
    r.options.insert("display-burnin".into(), "true".into());
    let path = dir.path().join("filtered.tsv");
    r.options
        .insert("selected-trace".into(), path.to_string_lossy().into_owned());
    let filtered = rows(&r);
    assert_eq!(filtered[0]["mean"], 2.5);
    assert_eq!(filtered[1]["mode_probability"], 1.);
    let out = read_to_string(&path).unwrap();
    assert!(out.contains("1\t1\t1\t3.00\tA B\t2024-02-29"));
    assert_eq!(out.lines().count(), 3);
    assert!(run(&r).is_err());
}
#[test]
fn mixed_levels_keep_spelling() {
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("levels.log");
    write(&p, "state\tcategory\n0\t001\n1\t1\n2\tA\n3\t001\n").unwrap();
    let r = Request {
        inputs: vec![p],
        ..Request::default()
    };
    let data = rows(&r);
    assert_eq!(data[0]["unique"], 3);
    assert_eq!(data[0]["mode"], "001");
}
#[test]
fn native_headers() {
    let mut r = request("stats4.log");
    r.format = Format::Native;
    r.compat = Compat::Beastx;
    r.burnin = Some(Burnin::Samples(0));
    let native = String::from_utf8(run(&r).unwrap()).unwrap();
    assert!(native.contains("x\t26.5\t49.0068\t2\t1\t100\t4\t1\t2\t*"));
    for key in ["short", "hpd", "std-err", "ess"] {
        r.options.insert(key.into(), "true".into());
    }
    let native = String::from_utf8(run(&r).unwrap()).unwrap();
    assert!(native.contains("x stdErr\tx hpdLower\tx hpdUpper\tx ESS\tminESS\tchainLength"));
    r.options.clear();
    r.compat = Compat::Beast2;
    let native = String::from_utf8(run(&r).unwrap()).unwrap();
    assert!(native.contains("geometric-mean"));
    r.options.insert("oneline".into(), "true".into());
    let native = String::from_utf8(run(&r).unwrap()).unwrap();
    assert!(native.starts_with("sample\tfilename\tx.mean\tx.stderr\tx.stddev"));
}
#[test]
fn rejects_missing_and_conflicts() {
    let mut r = request("burn15.log");
    r.options.insert("marginal".into(), "absent".into());
    assert!(run(&r).is_err());
    r.options.clear();
    r.memory_limit = 80;
    assert!(run(&r).is_err());
    r.memory_limit = 1 << 25;
    r.options.insert("oneline".into(), "true".into());
    r.options.insert("short".into(), "true".into());
    assert!(run(&r).is_err());
}

#[test]
fn exact_projection_and_thread_budget() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = Request {
        threads: 1,
        burnin: Some(Burnin::Samples(7)),
        thin: 2,
        ..Request::default()
    };
    for chain in 0..2 {
        let path = dir.path().join(format!("chain{chain}.log"));
        let mut table = String::from(if chain == 0 {
            "state\talpha\tbeta\tgamma\tgroup\n"
        } else {
            "state\tbeta\talpha\tgamma\tgroup\n"
        });
        for i in 0..300 {
            let mut pair = [i + chain, 2 * i + chain];
            if chain == 1 {
                pair.reverse()
            }
            table.push_str(&format!(
                "{}\t{}.1\t{}.2\t{}\t{}\n",
                i * 1000,
                pair[0],
                pair[1],
                i % 10,
                ["red", "blue"][i % 2]
            ));
        }
        std::fs::write(&path, table)?;
        r.inputs.push(path);
    }
    r.options.insert("combined".into(), "true".into());
    let standard = run(&r)?;
    r.threads = 2;
    assert_eq!(standard, run(&r)?);
    for n in ["1", "2", "3"] {
        r.options.insert("column-batch".into(), n.into());
        assert_eq!(standard, run(&r)?);
    }
    r.options.remove("column-batch");
    r.options.insert("preview-width".into(), "64".into());
    let preview = run(&r)?;
    for n in ["1", "2", "3"] {
        r.options.insert("column-batch".into(), n.into());
        assert_eq!(preview, run(&r)?);
    }
    r.options.insert("column-batch".into(), "0".into());
    assert!(run(&r).is_err());
    r.options.insert("column-batch".into(), "1".into());
    r.memory_limit = 1 << 10;
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn per_chain_burn_after_expanding_directories() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    for name in ["a.log", "b.log"] {
        write(
            dir.path().join(name),
            "state\tparameter\n0\t1\n10\t2\n20\t3\n",
        )?;
    }
    let mut r = Request {
        inputs: vec![dir.path().into()],
        burnin: Some(Burnin::Samples(0)),
        ..Request::default()
    };
    r.options.insert("recursive".into(), "true".into());
    r.chain_burnin.insert(2, Burnin::Samples(1));
    let values = rows(&r);
    assert_eq!(values[0]["removed"], 0);
    assert_eq!(values[1]["removed"], 1);
    r.chain_burnin.insert(3, Burnin::Samples(1));
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn block_decoder_matches_streaming_for_finite_and_mixed_types() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("blocks.log");
    let mut text = String::from("# Example log\r\nstate\talpha\tbeta\tgamma\tdelta\tcategory\n");
    for i in 0..32000 {
        let x = (i as f64 * 0.6180339887498948).sin();
        text.push_str(&format!(
            "{}\t{x}\t{}\t{:.17}\t{}\t{}\n",
            i * 1000,
            x * x,
            (x + 2.).ln(),
            i % 7,
            i % 5
        ));
    }
    assert!(text.len() > 2 << 20);
    text.pop();
    write(&path, &text)?;
    let mut r = Request {
        inputs: vec![path.clone()],
        thin: 3,
        threads: 1,
        ..Request::default()
    };
    let expected = run(&r)?;
    r.threads = 3;
    assert_eq!(run(&r)?, expected);
    text.push_str("\n32000000\t1.0\t2.0\t3.0\t0\tnew level\n");
    write(&path, &text)?;
    let expected = run(&r)?;
    r.threads = 1;
    assert_eq!(run(&r)?, expected);
    text.push_str("32000000\t1.0\t1.0\t3.0\t0\t4\n");
    write(&path, text)?;
    for threads in [1, 3] {
        r.threads = threads;
        assert!(run(&r).is_err());
    }
    Ok(())
}

#[test]
fn fx_tag_filter_preserves_first_header_order() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("A.log");
    let b = dir.path().join("B.log");
    write(
        &a,
        "Sample\talpha\tignored\tbeta\n0\t1.1\t-1\t2.2\n1000\t1.2\t0\t2.3\n",
    )?;
    write(
        &b,
        "Sample\tbeta\talpha\tignored\n0\t2.2\t1.1\t-2\n1000\t2.3\t1.2\t0\n",
    )?;
    let mut r = Request {
        inputs: vec![a, b],
        threads: 1,
        compat: Compat::Beast2,
        ..Request::default()
    };
    r.options.insert("tag".into(), "beta,alpha".into());
    let table = rows(&r);
    assert_eq!(table[0]["column"], "alpha");
    assert_eq!(table[2]["column"], "alpha");
    assert_eq!(table[0]["mean"], table[2]["mean"]);
    assert_eq!(table[0]["compat_version"], "2.7.8");
    r.options.insert("column-batch".into(), "1".into());
    assert_eq!(rows(&r), table);
    r.options.insert("tag".into(), "missing".into());
    assert!(run(&r).is_err());
    Ok(())
}

#[test]
fn charge_dense_outputs_before_computing() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("levels.log");
    let mut text = String::from("state\tid\tcontinuous\n");
    for i in 0..2048 {
        text.push_str(&format!("{}\t{i}\t{i}.01\n", i * 10000));
    }
    write(&file, text)?;
    let mut r = Request {
        inputs: vec![file],
        memory_limit: 1 << 20,
        threads: 1,
        ..Request::default()
    };
    r.options.insert("types".into(), "id=integer".into());
    assert!(
        run(&r)
            .unwrap_err()
            .to_string()
            .contains("integer frequencies")
    );
    r.options.clear();
    r.options.insert("diagnostic-step".into(), "1".into());
    assert!(
        run(&r)
            .unwrap_err()
            .to_string()
            .contains("diagnostic series")
    );
    r.options.clear();
    r.options.insert("panel".into(), "histogram".into());
    r.options.insert("bins".into(), "100000".into());
    assert!(run(&r).unwrap_err().to_string().contains("histogram data"));
    Ok(())
}

#[test]
fn rename_preserves_sources_and_selections() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("simple.log");
    write(
        &input,
        "state\talpha\tbeta\n0\t001.25\t10\n10\t002.50\t20\n20\t004.25\t30\n",
    )?;
    let mut r = Request {
        inputs: vec![input],
        burnin: Some(Burnin::Samples(0)),
        ..Request::default()
    };
    r.options
        .insert("rename".into(), "alpha=Posterior scale,beta=alpha".into());
    let original = rows(&r);
    assert_eq!(original[0]["column"], "Posterior scale");
    assert_eq!(original[0]["source_column"], "alpha");
    assert_eq!(original[1]["column"], "alpha");
    assert_eq!(original[1]["mean"], 20.);
    r.options.insert("column-batch".into(), "1".into());
    assert_eq!(rows(&r), original);
    r.options.remove("column-batch");
    let selected = dir.path().join("selected.tsv");
    r.options
        .insert("selected-trace".into(), selected.to_str().unwrap().into());
    r.options.insert("filter".into(), "alpha=2..".into());
    assert_eq!(rows(&r)[0]["count"], 2);
    let raw = read_to_string(selected)?;
    assert!(raw.starts_with("chain\tindex\tstate\tPosterior scale\talpha\n1\t1\t10\t002.50\t20\n"));
    r.options.remove("selected-trace");
    for name in [
        "alpha",
        "alpha=beta",
        "absent=a",
        "alpha=x,alpha=y",
        "alpha= ",
        "alpha=state",
        "alpha=A\tB",
    ] {
        r.options.insert("rename".into(), name.into());
        assert!(run(&r).is_err(), "unexpectedly accepted {name}");
    }
    Ok(())
}

#[test]
fn scientific_state_and_nonfinite_reasons() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("scientific.log");
    write(
        &input,
        "state\ttheta\tlabel\n0E3\t1e-15\t001\n1E3\tNA\t1\n2e3\tNaN\tblue\n3e3\t+Infinity\t001\n4e3\t-INF\tblue\n5e3\t-2.5e-15\tblue\n",
    )?;
    let mut r = Request {
        inputs: vec![input.clone()],
        burnin: Some(Burnin::Samples(0)),
        ..Request::default()
    };
    for compat in [
        Compat::Sophy,
        Compat::Beastx,
        Compat::Beast2,
        Compat::Tracer,
    ] {
        r.compat = compat;
        let summary = rows(&r);
        assert_eq!(summary[0]["last_state"], 5000);
        assert_eq!(summary[0]["count"], 2);
        assert_eq!(summary[0]["missing"], 4);
        for name in ["nan", "absent", "positive_infinity", "negative_infinity"] {
            assert_eq!(summary[0]["missing_reasons"][name], 1);
        }
        assert_eq!(summary[1]["unique"], 3);
        assert_eq!(summary[1]["mode"], "blue");
    }
    r.options.insert("missing".into(), "error".into());
    let error = run(&r).unwrap_err().to_string();
    assert!(
        error.contains("absent cell") && error.contains("state 1000"),
        "{error}"
    );
    r.options.remove("missing");
    write(input, "state\tx\n0\t1e999\n1\t0\n")?;
    assert!(format!("{:#}", run(&r).unwrap_err()).contains("outside f64 range"));
    Ok(())
}

#[test]
fn irregular_delphy_uses_actual_state_threshold() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("irregular.log");
    write(
        &input,
        "state\tnumMuts\tlikelihood_really_logG\n0\t1\t1\n125100\t2\t2\n208500\t3\t3\n333600\t4\t4\n417000\t5\t5\n",
    )?;
    let mut r = Request {
        inputs: vec![input.clone()],
        burnin: Some(Burnin::States(220000)),
        ..Request::default()
    };
    for compat in [
        Compat::Sophy,
        Compat::Beastx,
        Compat::Beast2,
        Compat::Tracer,
    ] {
        r.compat = compat;
        let summary = rows(&r);
        assert_eq!(summary[0]["first_state"], 333600);
        assert_eq!(summary[0]["removed"], 3);
        assert_eq!(summary[0]["act_unit"], "retained_draws");
        assert!(summary[0]["step_states"].is_null());
        assert!(summary[0]["input_step"].is_null());
    }
    r.burnin = Some(Burnin::Samples(0));
    write(&input, "state\tx\n0\t0\n10\t1\n31\t2\n")?;
    assert!(run(&r).is_err());
    r.options.insert("until-state".into(), "5".into());
    write(input, "state\tx\n10\t1\n0\t2\n")?;
    assert!(format!("{:#}", run(&r).unwrap_err()).contains("ambiguous"));
    Ok(())
}
