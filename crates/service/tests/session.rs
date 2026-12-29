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
