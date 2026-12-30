use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_service::session::Session;
use std::{
    fs, thread,
    time::{Duration, Instant},
};

fn wait(session: &mut Session, id: &Value) -> Result<Value> {
    let start = Instant::now();
    loop {
        let response = session.call(json!({"op":"columns_poll", "id":id}))?;
        if response["status"] != "running" {
            return Ok(response);
        }
        ensure!(start.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn skygrid_hints_use_the_full_first_header_without_reading_samples() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("grid.log");
    let mut session = Session::new()?;
    let mut request = json!({"op":"columns","task":{"action":"trace","inputs":[path]},"limit":1});
    fs::write(
        &path,
        "state\tage(root)\tskygrid.logPopSize1\tskygrid.logPopSize2\tskygrid.cutOff\trootHeight\n",
    )?;
    let page = session.call(request.clone())?;
    assert_eq!(page["names"], json!(["age(root)"]));
    assert_eq!(
        page["skygrid"],
        json!({
            "skygrid-populations":"skygrid.logPopSize","cutoff":"skygrid.cutOff","root-height":"rootHeight"
        })
    );
    request["offset"] = json!(1);
    assert!(session.call(request.clone())?.get("skygrid").is_none());
    request["offset"] = json!(0);
    request["task"]["action"] = json!("demography");
    fs::write(
        &path,
        "state\tlogPopSizes[0]\tlogPopSizes[1]\tΔ.treeHeight\n",
    )?;
    assert_eq!(
        session.call(request.clone())?["skygrid"],
        json!({
            "skygrid-populations":"logPopSizes","root-height":"Δ.treeHeight"
        })
    );
    fs::write(&path, "state\tposterior\tage(root)\tlogPopSize1\n")?;
    assert_eq!(session.call(request)?["skygrid"], json!({}));
    Ok(())
}

#[test]
fn paginated_columns_share_the_decoder_and_do_not_replace_analysis() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("a.log");
    fs::write(
        &path,
        "state\tAlpha\t\"delta X\"\tBeta\n0\t2\t1\t2\n1\t3\t2\t4\n",
    )?;
    let mut session = Session::new()?;
    let watch = session
        .call(json!({"op":"start","task":{"action":"monitor","inputs":[path]},"mode":"watch"}))?;
    let mut q = json!({"op":"columns","task":{"action":"trace","inputs":[dir.path()],"options":{"recursive":"true"},"chain_burnin":{"1":{"states":"9007199254740995"}}},"search":"A","limit":1,"offset":1});
    let expected = session.call(q.clone())?;
    assert_eq!(expected["names"], json!(["delta X"]));
    assert_eq!(expected["indexes"], json!([1]));
    q["op"] = json!("columns_start");
    let id = session.call(q.clone())?["id"].clone();
    let ready = wait(&mut session, &id)?;
    assert_eq!(ready["status"], "ready");
    assert_eq!(ready["result"], expected);
    assert_eq!(
        ready["progress"],
        json!({"stage":"filter columns","done":3,"total":3})
    );
    assert!(ready["error"].is_null());
    assert!(ready["elapsed_ms"].as_f64().unwrap() >= 0.);
    assert_eq!(ready, wait(&mut session, &id)?);
    q["search"] = json!("ETA");
    q["offset"] = json!(0);
    let selected = session.call(q.clone())?["id"].clone();
    let filtered = wait(&mut session, &selected)?;
    assert_eq!(filtered["result"]["indexes"], json!([2]));
    q["search"] = json!("A");
    q["offset"] = json!(100);
    let replacement = session.call(q)?["id"].clone();
    let blank = wait(&mut session, &replacement)?;
    assert_eq!(blank["result"]["offset"], 100);
    assert_eq!(blank["result"]["names"], json!([]));
    assert_eq!(blank["result"]["total"], 3);
    for op in ["columns_poll", "columns_cancel"] {
        let err = session.call(json!({"op":op,"id":id})).unwrap_err();
        assert!(err.to_string().contains("stale column job ID"));
    }
    assert_eq!(
        session.call(json!({"op":"columns_cancel","id":replacement}))?,
        json!({"cancelled":true})
    );
    let cancelled = wait(&mut session, &replacement)?;
    assert_eq!(cancelled["status"], "cancelled");
    assert!(cancelled["result"].is_null());
    session.call(json!({"op":"cancel","id":watch["id"]}))?;
    Ok(())
}

#[test]
fn invalid_limits_do_not_replace_a_job_and_bad_files_are_recoverable() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("missing.log");
    let mut session = Session::new()?;
    let q = json!({"op":"columns_start","task":{"action":"analyse","inputs":[path]}});
    let id = session.call(q.clone())?["id"].clone();
    for (key, value) in [
        ("limit", 0),
        ("limit", 1001),
        ("timeout_ms", 0),
        ("timeout_ms", 300001),
        ("unknown", 1),
    ] {
        let mut bad = q.clone();
        bad[key] = json!(value);
        assert!(session.call(bad).is_err());
    }
    let failed = wait(&mut session, &id)?;
    assert_eq!(failed["status"], "failed");
    assert!(
        failed["error"]
            .as_str()
            .unwrap()
            .contains("regular log file")
    );
    assert!(failed["result"].is_null());
    fs::write(&path, "Sample\tmean\n1\t2\n")?;
    let next = session.call(q)?["id"].clone();
    let recovered = wait(&mut session, &next)?;
    assert_eq!(recovered["result"]["names"], json!(["mean"]));
    assert!(
        Session::new()?
            .call(json!({"op":"columns_poll","id":next}))
            .is_err()
    );
    Ok(())
}
