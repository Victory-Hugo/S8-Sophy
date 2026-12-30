//! Interactive Temporal Analysis must retain each added curve's own bindings.
use serde_json::{Value, json};
use sophy_model::{Action, Burnin, Compat, Context, Format, Request};
use std::{fs::write, path::Path};

fn input(dir: &Path) -> anyhow::Result<Request> {
    let path = dir.join("temporal.log");
    write(
        &path,
        "state\tn0\tm\ta\tb\tp1\tp2\tp3\tg1\tg2\n\
        0\t10\t101\t1\t0\t2\t4\t8\t1\t1\n\
        10\t12\t103\t2\t1\t3\t6\t9\t1\t1\n\
        20\t14\t105\t1\t3\t4\t8\t16\t1\t1\n\
        30\t16\t107\t2\t3\t5\t10\t21\t1\t1\n",
    )?;
    Ok(Request {
        action: Action::Demography,
        inputs: vec![path],
        burnin: Some(Burnin::Samples(0)),
        options: [("model", "temporal"), ("bins", "5"), ("max-height", "4")]
            .map(|(k, v)| (k.to_owned(), v.to_owned()))
            .into(),
        ..Request::default()
    })
}
fn run(r: &Request) -> anyhow::Result<Value> {
    let mut bytes = Vec::new();
    sophy_trace::run(r, &Context::default(), &mut bytes)?;
    Ok(serde_json::from_slice(&bytes)?)
}
fn standalone(r: &Request, model: &str, settings: &[(&str, &str)]) -> anyhow::Result<Value> {
    let mut single = r.clone();
    single.options.remove("overlay");
    single.options.remove("preview-width");
    single.options.insert("model".into(), model.into());
    for (k, v) in settings {
        single.options.insert(k.to_string(), v.to_string());
    }
    run(&single)
}
fn set(r: &mut Request, key: &str, value: &str) {
    r.options.insert(key.into(), value.into());
}

#[test]
fn separate_bindings_survive_repeats_across_chains_and_previews() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = input(dir.path())?;
    let second = dir.path().join("two.log");
    std::fs::copy(&r.inputs[0], &second)?;
    r.inputs.push(second);
    r.chain_burnin.insert(2, Burnin::Samples(1));
    r.thin = 2;
    set(&mut r, "filter", "m=101..107");
    set(&mut r, "preview-width", "120");
    set(
        &mut r,
        "overlay",
        r#" [
        {"model":"constant","map":"n0=m"},
        {"model":"time-density","density-column":"a"},
        {"model":"constant"},
        {"model":"time-density","density-column":"b","absolute-dates":"false"},
        {"model":"constant","map":"n0=const:8"}
    ]"#,
    );
    let expected = [
        standalone(&r, "constant", &[("map", "n0=m")])?,
        standalone(&r, "time-density", &[("density-column", "a")])?,
        standalone(&r, "constant", &[])?,
        standalone(&r, "time-density", &[("density-column", "b")])?,
        standalone(&r, "constant", &[("map", "n0=const:8")])?,
    ];
    let labels = [
        "constant",
        "time-density",
        "constant #2",
        "time-density #2",
        "constant #3",
    ];
    let value = run(&r)?;
    assert_eq!(value.as_array().unwrap().len(), 10);
    for chain in 0..2 {
        for (index, label) in labels.into_iter().enumerate() {
            let n = chain * 5 + index;
            let mut result = value[n].clone();
            assert_eq!(result["model"], label);
            assert_eq!(
                value[0]["preview"][n]["label"],
                format!("{} · {label}", chain + 1)
            );
            result.as_object_mut().unwrap().remove("preview");
            result["model"] = expected[index][chain]["model"].clone();
            assert_eq!(result, expected[index][chain]);
        }
    }
    assert_ne!(value[0]["points"], value[2]["points"]);
    assert_ne!(value[1]["points"], value[3]["points"]);
    r.format = Format::Tsv;
    let mut bytes = vec![];
    sophy_trace::run(&r, &Context::default(), &mut bytes)?;
    let tsv = String::from_utf8(bytes)?;
    assert!(tsv.contains("2\ttime-density #2\t"));
    assert!(tsv.contains("1\tconstant #3\t"));
    Ok(())
}

#[test]
fn skyline_curves_reuse_pairing_with_distinct_interpolation() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = input(dir.path())?;
    let trees = dir.path().join("grid.trees");
    let mut text = String::from("#NEXUS\nBegin trees;\n");
    for s in [0, 10, 20, 30] {
        text.push_str(&format!("tree STATE_{s} = [&R] ((a:2,b:2):2,c:4);\n"));
    }
    text.push_str("End;\n");
    write(&trees, text)?;
    set(&mut r, "trees", trees.to_str().unwrap());
    set(
        &mut r,
        "overlay",
        r#"[{"model":"skyline","groups":"g","skyline-populations":"p1,p2"},
        {"model":"skyline","groups":"g","skyline-populations":"p","change":"linear","growth-rate":"true"}]"#,
    );
    let v = run(&r)?;
    assert_eq!(
        v[0],
        standalone(
            &r,
            "skyline",
            &[("groups", "g"), ("skyline-populations", "p1,p2")]
        )?[0]
    );
    let mut rate = standalone(
        &r,
        "skyline",
        &[
            ("groups", "g"),
            ("skyline-populations", "p"),
            ("change", "linear"),
            ("growth-rate", "true"),
        ],
    )?;
    rate[0]["model"] = json!("skyline #2");
    assert_eq!(v[1], rate[0]);
    assert_eq!(v[1]["pairing"]["matched"], 4);
    Ok(())
}

#[test]
fn invalid_layers_are_rejected_before_reconstruction() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = input(dir.path())?;
    for invalid in [
        "constant,constant",
        "[]",
        "[{}]",
        "[null]",
        r#"[{"model":"time-density","density-column":"a","absolute-dates":"1"}]"#,
        r#"[{"model":"time-density","density-column":"a","absolute-dates":true}]"#,
        r#"[{"model":"time-density"}]"#,
        r#"[{"model":"time-density","density-column":" "}]"#,
        r#"[{"model":"constant","map":null}]"#,
        r#"[{"model":"constant","map":"n0=n0","map":"n0=m"}]"#,
        r#"[{"model":"constant","model":"exponential"}]"#,
        r#"[{"model":"constant","groups":"g"}]"#,
        r#"[{"model":"constant","bins":"200"}]"#,
        r#"[{"model":"time-density","density-column":"a","map":"n0=m"}]"#,
        r#"[{"model":"temporal"}]"#,
        r#"[{"model":"skygrid"}]"#,
        r#"[{"model":"lineages"}]"#,
    ] {
        set(&mut r, "overlay", invalid);
        assert!(run(&r).is_err(), "accepted {invalid}");
    }
    set(&mut r, "overlay", r#"[{"model":"constant"}]"#);
    for k in [
        "density-column",
        "map",
        "groups",
        "absolute-dates",
        "populations",
        "change",
        "skyline-populations",
        "growth-rate",
        "skyride-populations",
        "skygrid-populations",
        "cutoff",
    ] {
        set(&mut r, k, "false");
        assert!(run(&r).is_err(), "accepted global {k}");
        r.options.remove(k);
    }
    r.compat = Compat::Tracer;
    set(
        &mut r,
        "overlay",
        r#"[{"model":"time-density","density-column":"a","absolute-dates":"true"}]"#,
    );
    assert!(run(&r).is_err());
    set(&mut r, "overlay", "constant,time-density");
    set(&mut r, "density-column", "b");
    assert_eq!(run(&r)?.as_array().unwrap().len(), 2);
    Ok(())
}

#[test]
fn bounded_output_and_pre_cancelled_requests_leave_no_partial_result() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut r = input(dir.path())?;
    let curves = vec![json!({"model":"constant"}); 80];
    set(&mut r, "overlay", &serde_json::to_string(&curves)?);
    let ctx = Context::default();
    ctx.cancel();
    let mut bytes = vec![];
    assert!(sophy_trace::run(&r, &ctx, &mut bytes).is_err());
    r.memory_limit = 1 << 20;
    set(&mut r, "bins", "2000");
    let err = sophy_trace::run(&r, &Context::default(), &mut bytes).unwrap_err();
    assert!(err.to_string().contains("memory limit"), "{err:#}");
    assert!(bytes.is_empty());
    Ok(())
}
