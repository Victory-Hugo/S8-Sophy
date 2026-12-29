use anyhow::{Result, ensure};
use serde_json::{Value, json};
use sophy_service::session::Session;
use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant},
};

fn ready(session: &mut Session, q: Value) -> Result<Value> {
    let id = session.call(q)?["id"].clone();
    let start = Instant::now();
    loop {
        let p = session.call(json!({"op":"columns_poll","id":id}))?;
        match p["status"].as_str() {
            Some("ready") => {
                assert_eq!(p["progress"]["done"], p["progress"]["total"]);
                return Ok(p["result"].clone());
            }
            Some("running") => ensure!(start.elapsed() < Duration::from_secs(5)),
            _ => anyhow::bail!("inspection did not finish successfully: {}", p["error"]),
        }
        thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn native_headers_segments_and_real_states_are_not_inferred_from_extensions() -> Result<()> {
    let d = tempfile::tempdir()?;
    let x = d.path().join("x.trees");
    let delphy = d.path().join("delphy.tmp");
    let sample = d.path().join("b.data");
    let anonymous = d.path().join("q.log");
    fs::write(
        &x,
        "# comment\nstate\t\"a b\"\tz\n9007199254740993\t1\t2\n9007199254740995\t2\t3\nstate\t\"a b\"\tz\n9007199254740997\t3\t4\n100\t0\t1\n100\t1\t2",
    )?;
    fs::write(
        &delphy,
        "Sample\tz\tnumMuts\tlikelihood_really_logG\n0\t1\t1\t2\n20\t1\t2\t3\n50\t1\t2\t3\n",
    )?;
    fs::write(&sample, "Sample\ty\tz\n0\t1\t2\n")?;
    fs::write(&anonymous, "[&R] (a:1,b:1); (b:1,a:1);\n")?;
    let tree = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/inputs/all.trees");
    let mut s = Session::new()?;
    let result = ready(
        &mut s,
        json!({"op":"inspect_start","task":{"inputs":[x,tree,delphy,anonymous,sample]}}),
    )?;
    let files = &result["files"];
    assert_eq!(files[0]["path"], json!(x));
    assert_eq!(files[0]["kind"], "log");
    assert_eq!(files[0]["chain"], 1);
    assert_eq!(files[0]["source"], "BEAST X-style");
    assert_eq!(files[0]["first_state"], "9007199254740993");
    assert_eq!(files[0]["last_state"], "100");
    assert_eq!(files[0]["records"], 5);
    assert_eq!(files[0]["segments"][0]["records"], 2);
    assert_eq!(files[0]["segment_count"], 4);
    assert_eq!(files[0]["segments"][1]["reason"], "header");
    assert_eq!(files[0]["segments"][2]["reason"], "rollback");
    assert_eq!(files[0]["segments"][3]["reason"], "duplicate");
    assert_eq!(files[1]["kind"], "tree");
    assert_eq!(files[1]["chain"], 1);
    assert_eq!(files[1]["source"], "NEXUS");
    assert_eq!(files[1]["records"], 5);
    assert_eq!(files[1]["first_state"], "0");
    assert_eq!(files[1]["last_state"], "4000");
    assert_eq!(files[2]["source"], "Delphy (Sample)");
    assert_eq!(files[2]["chain"], 2);
    assert_eq!(files[2]["segment_count"], 1);
    assert_eq!(files[2]["last_state"], "50");
    assert!(
        files[2]["warnings"][0]
            .as_str()
            .unwrap()
            .contains("intervals")
    );
    assert_eq!(files[3]["source"], "Newick");
    assert_eq!(files[3]["chain"], 2);
    assert_eq!(files[3]["records"], 2);
    assert!(files[3]["first_state"].is_null());
    assert!(files[3]["last_state"].is_null());
    assert_eq!(files[4]["source"], "BEAST 2-style");
    assert_eq!(files[4]["chain"], 3);
    assert!(
        files
            .as_array()
            .unwrap()
            .iter()
            .all(|f| f["complete"] == true && f["error"].is_null())
    );
    assert_eq!(result["intersection"], json!(["z"]));
    assert_eq!(
        result["difference"],
        json!(["a b", "numMuts", "likelihood_really_logG", "y"])
    );
    assert_eq!(result["difference_total"], 4);
    assert_eq!(
        files[2]["extra"],
        json!(["numMuts", "likelihood_really_logG"])
    );
    assert_eq!(files[2]["missing"], json!(["a b", "y"]));
    assert_eq!(files[0]["missing_total"], 3);
    Ok(())
}

#[test]
fn gzip_unknown_missing_directory_and_bad_tail_preserve_useful_results() -> Result<()> {
    let d = tempfile::tempdir()?;
    let gzip = d.path().join("gzip");
    // Gzip members "Sample\talpha\tbeta\n0\t1\t2\n" and "15\t3\t4\n".
    fs::write(
        &gzip,
        [
            31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 11, 78, 204, 45, 200, 73, 229, 76, 204, 41, 200, 72,
            228, 76, 74, 45, 73, 228, 50, 224, 52, 228, 52, 226, 2, 0, 28, 128, 96, 3, 24, 0, 0, 0,
            31, 139, 8, 0, 0, 0, 0, 0, 2, 255, 51, 52, 229, 52, 230, 52, 225, 2, 0, 222, 243, 111,
            124, 7, 0, 0, 0,
        ],
    )?;
    let bad = d.path().join("bad.log");
    fs::write(&bad, "not\ta\tlog\n")?;
    let missing = d.path().join("missing");
    let partial = d.path().join("partial.log");
    fs::write(&partial, "state\talpha\n0\t2\n10\t")?;
    let open = d.path().join("open.nexus");
    fs::write(
        &open,
        "#NEXUS\nBegin trees;\ntree STATE_9876543210000123 = (A:1,B:1);\n",
    )?;
    let mut s = Session::new()?;
    let result = ready(
        &mut s,
        json!({"op":"inspect_start","task":{"inputs":[gzip,bad,missing,d.path(),partial,open]}}),
    )?;
    let files = &result["files"];
    assert_eq!(files[0]["records"], 2);
    assert_eq!(files[0]["last_state"], "15");
    assert_eq!(files[1]["kind"], "unknown");
    assert!(files[1]["error"].is_string());
    assert!(files[2]["error"].is_string());
    assert_eq!(files[3]["kind"], "directory");
    assert!(files[3]["warnings"][0].is_string());
    assert_eq!(files[4]["kind"], "log");
    assert_eq!(files[4]["records"], 1);
    assert_eq!(files[4]["complete"], false);
    assert!(files[4]["error"].is_string());
    assert_eq!(files[5]["kind"], "tree");
    assert_eq!(files[5]["last_state"], "9876543210000123");
    assert_eq!(files[5]["complete"], false);
    assert_eq!(result["intersection"], json!(["alpha"]));
    assert_eq!(result["difference"], json!(["beta"]));
    fs::write(&bad, "state\ta\n0\t1\n")?;
    let next = ready(
        &mut s,
        json!({"op":"inspect_start","task":{"inputs":[bad]}}),
    )?;
    assert_eq!(next["intersection"], json!(["a"]));
    Ok(())
}

#[test]
fn page_and_preview_limits_are_explicit_and_independent_of_confirmed_import() -> Result<()> {
    let d = tempfile::tempdir()?;
    let large = d.path().join("large.log");
    let short = d.path().join("short.log");
    let output = d.path().join("must_not_be_written");
    let mut data = "state\talpha\n".to_owned();
    for i in 0..4100 {
        data.push_str(&format!("{i}\t1\n"));
    }
    fs::write(&large, data)?;
    fs::write(&short, "Sample\tbeta\n0\t1\n")?;
    let mut s = Session::new()?;
    let q = json!({"op":"inspect_start","task":{"inputs":[large,short],"output":output}});
    let preview = ready(&mut s, q.clone())?;
    assert_eq!(preview["files"][0]["complete"], false);
    assert_eq!(preview["files"][0]["records"], 4096);
    assert_eq!(preview["files"][0]["last_state"], "4095");
    assert!(preview["files"][0]["warnings"][0].is_string());
    assert_eq!(preview["files"][1]["complete"], true);
    assert!(!output.exists());
    let mut tiny = q.clone();
    tiny["task"]["memory_limit"] = json!(42);
    let result = ready(&mut s, tiny)?;
    assert_eq!(result["files"][0]["complete"], false);
    assert_eq!(result["files"][0]["records"], 2);
    assert_eq!(result["files"][1]["complete"], true);
    let mut many = json!({"op":"inspect_start","task":{"inputs":vec![short;257]}});
    let page = ready(&mut s, many.clone())?;
    assert_eq!(page["total"], 257);
    assert_eq!(page["files"].as_array().unwrap().len(), 256);
    assert_eq!(page["intersection"], json!(["beta"]));
    many["offset"] = json!(256);
    let page = ready(&mut s, many.clone())?;
    assert_eq!(page["offset"], 256);
    assert_eq!(page["files"][0]["index"], 257);
    assert_eq!(page["files"].as_array().unwrap().len(), 1);
    for n in [0, 257] {
        many["limit"] = json!(n);
        assert!(s.call(many.clone()).is_err());
    }
    let obsolete = s.call(q.clone())?["id"].clone();
    let id = s.call(json!({"op":"columns_start","task":q["task"]}))?["id"].clone();
    assert!(
        s.call(json!({"op":"columns_cancel","id":obsolete}))
            .is_err()
    );
    s.call(json!({"op":"columns_cancel","id":id}))?;
    let id = s.call(q)?["id"].clone();
    s.call(json!({"op":"columns_cancel","id":id}))?;
    assert_eq!(
        s.call(json!({"op":"columns_poll","id":id}))?["status"],
        "cancelled"
    );
    Ok(())
}

#[test]
fn wide_sets_more_than_64_inputs_and_many_restarts_preserve_exact_counts() -> Result<()> {
    let d = tempfile::tempdir()?;
    let wide = d.path().join("wide.log");
    let narrow = d.path().join("narrow.log");
    let mut text = "state".to_owned();
    for i in 0..1105 {
        text.push_str(&format!("\tp{i}"));
    }
    text.push_str("\n0");
    text.push_str(&"\t1".repeat(1105));
    text.push('\n');
    fs::write(&wide, text)?;
    fs::write(
        &narrow,
        format!("Sample\tp1\tx\n{}", "0\t2\t1\n".repeat(40)),
    )?;
    let mut s = Session::new()?;
    let mut inputs = vec![&narrow; 65];
    inputs.push(&wide);
    let page = ready(
        &mut s,
        json!({"op":"inspect_start","task":{"inputs":inputs}}),
    )?;
    assert_eq!(page["intersection"], json!(["p1"]));
    assert_eq!(page["difference_total"], 1105);
    assert_eq!(page["difference"].as_array().unwrap().len(), 1000);
    assert_eq!(page["sets_complete"], true);
    let first = &page["files"][0];
    assert_eq!(first["missing_total"], 1104);
    assert_eq!(first["missing"].as_array().unwrap().len(), 64);
    assert_eq!(first["extra"], json!(["x"]));
    assert_eq!(first["segment_count"], 40);
    assert_eq!(first["segments"].as_array().unwrap().len(), 32);
    let last = &page["files"][65];
    assert_eq!(last["extra_total"], 1104);
    assert_eq!(last["missing"], json!(["x"]));
    let columns = ready(
        &mut s,
        json!({"op":"columns_start","task":{"inputs":[wide]},"offset":1103}),
    )?;
    assert_eq!(columns["names"], json!(["p1103", "p1104"]));
    Ok(())
}
