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
