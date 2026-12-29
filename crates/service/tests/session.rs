use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_service::session::Session;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn wait(session: &mut Session, id: &Value, status: &str) -> Result<Value> {
    let start = Instant::now();
    loop {
        let value = session.call(json!({"op":"poll","id":id}))?;
        if value["status"] == status {
            return Ok(value);
        }
        ensure!(
            start.elapsed() < Duration::from_secs(10) && value["status"] == "running",
            "{value}"
        );
        thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn worker_preserves_decimal_anchors_and_chain_overrides() -> Result<()> {
    let d = tempfile::tempdir()?;
    let p = d.path().join("input.log");
    fs::write(
        &p,
        "state\tx\ty\n9007199254740993\t1.0\t2.0\n9007199254740994\t2.0\t3.0\n9007199254740995\t3.0\t4.0\n",
    )?;
    let mut s = Session::new()?;
    let task = json!({"action":"trace","inputs":[p,p],"chain_burnin":{"1":{"states":"9007199254740994"}},"columns":["x"],"options":{"panel":"trace"}});
    let header = s.call(json!({"op":"columns","task":task,"limit":1,"offset":1}))?;
    assert_eq!(header["total"], 2);
    assert_eq!(header["names"], json!(["y"]));
    let job = s.call(json!({"op":"start","task":task,"mode":"preview"}))?;
    let id = &job["id"];
    wait(&mut s, id, "ready")?;
    let page = s.call(json!({"op":"page","id":id,"index":0}))?;
    assert_eq!(page["data"][0]["count"], 2);
    assert_eq!(page["data"][1]["count"], 3);
    assert_eq!(page["data"][0]["first_state"], "9007199254740994");
    assert_eq!(page["data"][1]["first_state"], "9007199254740993");
    Ok(())
}

#[test]
fn rapid_changes_reject_stale_pages_and_preview_does_not_export() -> Result<()> {
    let d = tempfile::tempdir()?;
    let p = d.path().join("input.log");
    let out = d.path().join("table.tsv");
    let raw = d.path().join("raw.tsv");
    fs::write(&p, "state\tx\n0\t1.0\n1\t2.0\n2\t3.0\n")?;
    let mut s = Session::new()?;
    let task = json!({"version":0,"burnin_percent":0,"inputs":[p],"output":out,"options":{"raw-trace":raw}});
    let mut id = Value::Null;
    for _ in 0..100 {
        let new = s.call(json!({"op":"start","mode":"preview","task":task}))?;
        if !id.is_null() {
            assert!(s.call(json!({"op":"poll","id":id})).is_err());
            assert!(s.call(json!({"op":"cancel","id":id})).is_err());
        }
        id = new["id"].clone();
    }
    wait(&mut s, &id, "ready")?;
    assert!(!out.exists() && !raw.exists());
    let exp = s.call(json!({"op":"start","mode":"export","task":task}))?;
    wait(&mut s, &exp["id"], "written")?;
    assert!(out.exists() && raw.exists());
    assert!(
        s.call(json!({"op":"start","mode":"export","task":task}))
            .is_err()
    );
    let watch =
        s.call(json!({"op":"start","mode":"watch","task":{"inputs":[p],"action":"monitor"}}))?;
    wait(&mut s, &watch["id"], "watching")?;
    s.call(json!({"op":"cancel","id":watch["id"]}))?;
    wait(&mut s, &watch["id"], "cancelled")?;
    Ok(())
}

#[test]
fn inline_vector_matches_the_exact_file_writer_and_publishes_nothing() -> Result<()> {
    let d = tempfile::tempdir()?;
    let p = d.path().join("trace.log");
    let file = d.path().join("plot.svg");
    fs::write(&p, "state\tx\n0\t1.0\n1\t2.0\n2\t3.0\n")?;
    let task = json!({"action":"trace","inputs":[p],"options":{"panel":"trace","svg":file}});
    let mut s = Session::new()?;
    let job = s.call(json!({"op":"render","task":task}))?;
    wait(&mut s, &job["id"], "ready")?;
    let page = s.call(json!({"op":"page","id":job["id"],"index":0}))?;
    assert!(!file.exists());
    let job = s.call(json!({"op":"start","task":task,"mode":"export"}))?;
    wait(&mut s, &job["id"], "written")?;
    assert_eq!(page["data"]["svg"], fs::read_to_string(file)?);
    Ok(())
}

#[test]
fn snapshot_exports_only_the_page_seen_by_the_client_even_after_another_poll() -> Result<()> {
    use std::io::Write;
    let d = tempfile::tempdir()?;
    let p = d.path().join("trace.log");
    let output = d.path().join("snapshot.json");
    fs::write(&p, "state\tx\n0\t1.0\n1\t2.0\n2\t3.0\n")?;
    let task = json!({"action":"monitor","inputs":[p],"options":{"interval-ms":"20"}});
    let mut s = Session::new()?;
    let id = s.call(json!({"op":"start","task":task,"mode":"watch"}))?["id"].clone();
    wait(&mut s, &id, "watching")?;
    let received = s.call(json!({"op":"page","id":id,"index":0}))?;
    assert_eq!(received["data"]["generation"], 1);
    writeln!(fs::OpenOptions::new().append(true).open(p)?, "3\t4.0")?;
    let start = Instant::now();
    while s.call(json!({"op":"poll","id":id}))?["generation"] == 1 {
        ensure!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        s.call(json!({"op":"snapshot","id":id,"generation":2,"output":output}))
            .is_err()
    );
    let export = s.call(json!({"op":"snapshot","id":id,"generation":1,"output":output}))?;
    wait(&mut s, &export["id"], "written")?;
    let saved: Value = serde_json::from_slice(&fs::read(output)?)?;
    assert_eq!(saved["chains"][0]["complete"], 3);
    assert_eq!(saved["cutoffs"], received["data"]["cutoffs"]);
    Ok(())
}

#[test]
fn reject_conflicting_options_before_reading_missing_files() -> Result<()> {
    let mut s = Session::new()?;
    for (action, options, message) in [
        (
            "combine",
            json!({"renumber":"true","keep-states":"true"}),
            "--keep-states",
        ),
        (
            "combine",
            json!({"audit":"a.tsv","mapping":"b.tsv"}),
            "--mapping",
        ),
        ("trace", json!({"panel":"bogus"}), "unknown panel"),
        (
            "annotate",
            json!({"include-plugins":"true"}),
            "--include-plugins",
        ),
    ] {
        let r=s.call(json!({"op":"start","mode":"export","task":{
            "action":action,"inputs":["absent-file.log"],"options":options,"output":"absent-dir-test-no-output.tsv"}}));
        assert!(
            format!("{:#}", r.unwrap_err()).contains(message),
            "{action}"
        );
    }
    Ok(())
}

#[test]
fn folder_columns_follow_analysis_order_and_compatibility_extensions() -> Result<()> {
    let d = tempfile::tempdir()?;
    let empty = d.path().join("empty");
    let logs = d.path().join("logs");
    fs::create_dir(&empty)?;
    fs::create_dir_all(logs.join("a"))?;
    fs::write(logs.join("a/1.txt"), "state\tfirst\tdelta\n0\t0\t1\n")?;
    fs::write(logs.join("b.log"), "state\tsecond\n0\t42\n")?;
    let mut s = Session::new()?;
    let mut q = json!({"op":"columns","limit":1,"task":{"action":"trace","inputs":[empty,logs]}});
    assert!(
        s.call(q.clone())
            .unwrap_err()
            .to_string()
            .contains("--recursive")
    );
    q["task"]["options"] = json!({"recursive":"true"});
    let first = s.call(q.clone())?;
    assert_eq!(first["names"], json!(["first"]));
    assert_eq!(first["total"], 2);
    q["offset"] = json!(1);
    assert_eq!(s.call(q.clone())?["names"], json!(["delta"]));
    q["offset"] = json!(0);
    q["task"]["compat"] = json!("beastx");
    q["task"]["options"] = json!({});
    assert_eq!(s.call(q)?["names"], json!(["second"]));
    Ok(())
}

#[test]
fn combine_header_matches_chain_discovery_and_particles() -> Result<()> {
    let d = tempfile::tempdir()?;
    for i in 0..2 {
        let dir = d.path().join(format!("particle{i}"));
        fs::create_dir(&dir)?;
        fs::write(dir.join("alternate.log"), "state\tother\n0\t3\n")?;
        fs::write(dir.join("chain.log"), "state\ttarget\n0\t4\n")?;
    }
    let mut s = Session::new()?;
    let mut q = json!({"op":"columns","task":{"action":"combine","inputs":[d.path()],"options":{"discover":"true"}}});
    assert_eq!(s.call(q.clone())?["names"], json!(["target"]));
    q["task"]["options"] = json!({"particle-dir":d.path(),"particles":"2"});
    q["task"]["inputs"] = json!(["alternate.log"]);
    assert_eq!(s.call(q.clone())?["names"], json!(["other"]));
    q["task"]["options"]["particles"] = json!("3");
    assert!(s.call(q).unwrap_err().to_string().contains("particle 2"));
    Ok(())
}

#[test]
fn live_state_markers_history_and_tree_matches_are_exact_on_the_wire() -> Result<()> {
    use sophy_model::{Context, Request};
    use sophy_service::monitor::Monitor;

    let temp = tempfile::tempdir()?;
    let log = temp.path().join("large.log");
    let trees = temp.path().join("paired.trees");
    for start in [9007199254740993_i128, -(1i128 << 90), i128::MAX - 38] {
        let mut text = String::from("state\tx\n");
        for i in 0..20 {
            text.push_str(&format!("{}\t{}\n", start + 2 * i, i % 7));
        }
        fs::write(&log, text)?;
        let mut text = String::new();
        for offset in [1, 2, 38] {
            text.push_str(&format!("tree STATE_{} = (a:1,b:1);\n", start + offset));
        }
        fs::write(&trees, text)?;
        let task = json!({"action":"monitor","inputs":[log],"columns":["x"],"burnin":{"samples":0},
            "options":{"snapshots":"1","curve-points":"5","trees":serde_json::to_string(&[&trees])?}});
        let native = Monitor::new(&Request::decode_config(task.clone())?)?
            .poll(&Context::default())?
            .unwrap();
        let mut session = Session::new()?;
        let id = session.call(json!({"op":"start","task":task,"mode":"watch"}))?["id"].clone();
        wait(&mut session, &id, "ready")?;
        let response = session.call(json!({"op":"page","id":id,"index":0}))?;
        let wire: Value = serde_json::from_slice(&serde_json::to_vec(&response)?)?;
        let chain = &wire["data"]["chains"][0];
        let last = (start + 38).to_string();
        for key in ["latest", "cutoff", "tree_latest"] {
            assert_eq!(chain[key], last);
            assert!(native.chains[0][key].is_number());
            assert_eq!(native.chains[0][key].to_string(), last);
        }
        assert_eq!(chain["first"], start.to_string());
        assert_eq!(chain["pairing"]["first_unmatched_log"], start.to_string());
        assert_eq!(
            chain["pairing"]["first_unmatched_tree"],
            (start + 1).to_string()
        );
        let parameter = &wire["data"]["parameters"][0];
        assert_eq!(parameter["chains"][0]["preview"][0][0], start.to_string());
        for i in 0..5 {
            assert_eq!(
                parameter["history"][i]["state"],
                (start + 6 + i as i128 * 8).to_string()
            );
            assert!(native.parameters[0]["history"][i]["state"].is_number());
        }
        assert_eq!(
            parameter["history"][4]["diagnostics"],
            parameter["diagnostics"]
        );
    }
    Ok(())
}

fn open_workspace(session: &mut Session, task: &Value) -> Result<(Value, Value)> {
    let id = session.call(json!({"op":"start","mode":"preview","task":task}))?["id"].clone();
    wait(session, &id, "ready")?;
    let data = session.call(json!({"op":"page","id":id,"index":0}))?["data"].clone();
    assert!(data[0]["workspace"].is_object());
    Ok((id, data))
}

// In the seven-chain workflow a single pretty-printed panel row can be
// larger than 1 MiB. Every reply must remain structured without changing
// the number of samples used in either pooled or separate estimates.
#[test]
fn density_pages_are_structured_for_pooled_and_separate_chains() -> Result<()> {
    use std::fmt::Write;
    let d = tempfile::tempdir()?;
    let mut files = vec![];
    for chain in 0..7 {
        let p = d.path().join(format!("chain-{chain}.log"));
        let mut text = String::from("state\tx\ty\tz\n");
        for n in 0..2001 {
            let t = (n + chain * 13) as f64;
            writeln!(
                text,
                "{}\t{:.9}\t{:.9}\t{:.9}",
                n * 1000,
                t.sin(),
                t.cos(),
                t / 9. + 0.75
            )?;
        }
        fs::write(&p, text)?;
        files.push(p);
    }
    let mut s = Session::new()?;
    for pooled in [false, true] {
        let mut task = json!({"action":"trace","inputs":files,"columns":["x","y","z"],
            "burnin":{"samples":740},"options":{"panel":"density"}});
        if pooled {
            task["options"]["pool-marginals"] = json!("true");
        }
        let id = s.call(json!({"op":"start","mode":"preview","task":task}))?["id"].clone();
        let job = wait(&mut s, &id, "ready")?;
        let mut rows = Vec::new();
        for index in 0..job["pages"].as_u64().unwrap() {
            let page = s.call(json!({"op":"page","id":id,"index":index}))?;
            assert!(page["text"].is_null());
            rows.extend_from_slice(page["data"].as_array().expect("structured display page"));
        }
        let layers = rows[0]["layers"].as_array().unwrap();
        assert_eq!(layers.len(), if pooled { 3 } else { 21 });
        assert_eq!(layers.len(), rows[0]["preview"].as_array().unwrap().len());
        for layer in layers {
            assert_eq!(layer["chain"] == 0, pooled);
            assert_eq!(layer["count"], if pooled { 8827 } else { 1261 });
        }
        assert_eq!(rows.len(), if pooled { 24 } else { 21 });
        for r in &rows {
            assert_eq!(r["count"], if r["chain"] == 0 { 8827 } else { 1261 });
        }
    }
    Ok(())
}

#[test]
fn workspace_table_publication_matches_normal_trace_and_keeps_cli_contract() -> Result<()> {
    use sophy_model::{Context, Format, Request};
    let d = tempfile::tempdir()?;
    let p = d.path().join("in.log");
    fs::write(
        &p,
        "state\tx\ty\n0\t1\t9\n1\t2\t8\n2\t3\t7\n3\t4\t6\n4\t5\t5\n",
    )?;
    let task = json!({"action":"trace","inputs":[p],"columns":["x"],"threads":1,
        "burnin":{"samples":1},"options":{"workspace":"true","panel":"trace","preview-width":"32"}});
    for format in [Format::Tsv, Format::Native] {
        let mut ordinary = Request::decode_config(task.clone())?;
        ordinary.format = format;
        let err = sophy_service::validate(&ordinary).unwrap_err();
        assert!(format!("{err:#}").contains("workspace requires trace JSON"));
        ordinary.options.remove("workspace");
        let mut expected = Vec::new();
        sophy_service::run(&ordinary, &Context::default(), &mut expected)?;
        assert!(!expected.is_empty());

        let mut session = Session::new()?;
        let (id, _) = open_workspace(&mut session, &task)?;
        let output = d.path().join(format!("{format:?}.txt"));
        let export =
            session.call(json!({"op":"publish","id":id,"format":format,"output":output}))?;
        wait(&mut session, &export["id"], "written")?;
        assert_eq!(fs::read(output)?, expected);
    }
    Ok(())
}

#[test]
fn workspace_publication_keeps_json_and_renders_the_same_formal_svg() -> Result<()> {
    use sophy_model::{Context, Request};
    let d = tempfile::tempdir()?;
    let p = d.path().join("in.log");
    fs::write(&p, "state\tx\n0\t1\n1\t2\n2\t3\n3\t4\n4\t1\n")?;
    let task = json!({"action":"trace","inputs":[p],"columns":["x"],"threads":1,
        "burnin":{"samples":0},"options":{"workspace":"true","panel":"trace","preview-width":"32"}});
    let output = d.path().join("published.json");
    let svg = d.path().join("trace.svg");
    let mut session = Session::new()?;
    let (id, shown) = open_workspace(&mut session, &task)?;
    let export = session.call(
        json!({"op":"publish","id":id,"format":"json","output":output,"extras":{"svg":svg}}),
    )?;
    wait(&mut session, &export["id"], "written")?;
    let written: Value = serde_json::from_slice(&fs::read(output)?)?;
    assert_eq!(written, shown);
    let image = fs::read_to_string(svg)?;
    assert!(image.contains("<svg") && image.contains("</svg>"));
    let reference = d.path().join("reference.svg");
    let mut direct = Request::decode_config(task.clone())?;
    direct
        .options
        .insert("svg".into(), reference.to_string_lossy().into_owned());
    sophy_service::run(&direct, &Context::default(), &mut std::io::sink())?;
    assert_eq!(image, fs::read_to_string(reference)?);
    Ok(())
}

#[test]
fn changed_workspace_inputs_reject_rerenders_but_preserve_original_json() -> Result<()> {
    for (format, aux) in [
        ("tsv", false),
        ("native", false),
        ("json", true),
        ("json", false),
    ] {
        let d = tempfile::tempdir()?;
        let p = d.path().join("in.log");
        let output = d.path().join("export");
        let svg = d.path().join("trace.svg");
        fs::write(&p, "state\tx\n0\t1\n1\t2\n2\t3\n3\t4\n")?;
        let task = json!({"action":"trace","inputs":[p],"columns":["x"],"threads":1,
            "burnin":{"samples":0},"options":{"workspace":"true","panel":"trace","preview-width":"32"}});
        let mut session = Session::new()?;
        let (id, shown) = open_workspace(&mut session, &task)?;
        fs::write(&p, "state\tx\n0\t6\n1\t7\n2\t8\n3\t9\n4\t10\n")?;
        let extras = if aux { json!({"svg":svg}) } else { json!({}) };
        let export = session.call(
            json!({"op":"publish","id":id,"format":format,"output":output,"extras":extras}),
        )?;
        if format == "json" && !aux {
            wait(&mut session, &export["id"], "written")?;
            assert_eq!(serde_json::from_slice::<Value>(&fs::read(output)?)?, shown);
        } else {
            let failed = wait(&mut session, &export["id"], "failed")?;
            assert!(
                failed["error"]
                    .as_str()
                    .unwrap()
                    .contains("changed since preview")
            );
            assert!(!output.exists() && !svg.exists());
        }
    }
    Ok(())
}

#[test]
fn recall_is_explicit_and_preserves_snapshot_export_and_stale_guards() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let p = tmp.path().join("chain.log");
    fs::write(
        &p,
        "state\tx\ty\n0\t10.0\t20.0\n1\t15.0\t30.0\n2\t20.0\t42.0\n",
    )?;
    let mut s = Session::new()?;
    let mut ids = vec![];
    for column in ["x", "y"] {
        let start=s.call(json!({"op":"start","mode":"preview","task":{"action":"trace","inputs":[p],"columns":[column],"options":{"workspace":"true"}}}))?;
        wait(&mut s, &start["id"], "ready")?;
        ids.push(start["id"].clone());
    }
    assert!(s.call(json!({"op":"page","id":ids[0],"index":0})).is_err());
    s.call(json!({"op":"recall","id":ids[0]}))?;
    let page = s.call(json!({"op":"page","id":ids[0],"index":0}))?;
    assert_eq!(page["data"][0]["column"], "x");
    assert!(s.call(json!({"op":"page","id":ids[1],"index":0})).is_err());
    let output = tmp.path().join("x.json");
    fs::write(&p, "state\tx\n0\t3.0\n1\t4.0\n")?;
    let published = s.call(json!({"op":"publish","id":ids[0],"format":"json","output":output}))?;
    wait(&mut s, &published["id"], "written")?;
    let saved: Value = serde_json::from_slice(&std::fs::read(output)?)?;
    assert_eq!(saved[0]["mean"], page["data"][0]["mean"]);
    assert_eq!(saved[0]["mean"], 15.);
    s.call(json!({"op":"recall","id":ids[1]}))?;
    let output = tmp.path().join("y.tsv");
    let published = s.call(json!({"op":"publish","id":ids[1],"format":"tsv","output":output}))?;
    wait(&mut s, &published["id"], "failed")?;
    assert!(!output.exists());
    Ok(())
}
