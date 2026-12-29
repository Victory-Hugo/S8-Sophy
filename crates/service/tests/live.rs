use anyhow::Result;
use serde_json::{Value, json};
use sophy_model::{Action, Burnin, Context, Request};
use sophy_service::{
    monitor::{Monitor, envelope},
    run,
};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::Path,
};

fn put(path: &Path, bytes: &[u8]) -> Result<()> {
    OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)?
        .write_all(bytes)?;
    Ok(())
}

#[test]
fn replay_after_append_preserves_both_displayed_boundaries() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let log = tmp.path().join("now.log");
    let tree = tmp.path().join("now.trees");
    let snap = tmp.path().join("snapshot.json");
    let result = tmp.path().join("result.jsonl");
    let mut r = Request {
        inputs: vec![log.clone()],
        action: Action::Monitor,
        columns: vec!["x".into()],
        temp_dir: tmp.path().into(),
        ..Default::default()
    };
    r.options
        .insert("trees".into(), tree.to_string_lossy().to_string());
    r.options.insert("follow".into(), "true".into());
    let ctx = Context::default();
    let mut monitor = Monitor::new(&r)?;
    assert_eq!(monitor.poll(&ctx)?.unwrap().chains[0]["status"], "waiting");
    put(&log, b"Sample\tx\n0\t1\n1000\t2\n2000\t3e")?;
    put(
        &tree,
        b"#NEXUS\nBegin trees;\ntree STATE_0 = [&R] (a:1,b:1);\ntree STATE_2000 = [&R] (a:2,",
    )?;
    let frame = monitor.poll(&ctx)?.unwrap();
    assert_eq!(frame.chains[0]["complete"], 2);
    assert_eq!(frame.chains[0]["pairing"]["matched"], 1);
    assert!(monitor.poll(&ctx)?.is_none());
    put(&log, b"0\n")?;
    put(&tree, b"b:2);\n")?;
    assert_eq!(
        monitor.poll(&ctx)?.unwrap().chains[0]["pairing"]["matched"],
        2
    );
    r.output = Some(result.clone());
    r.options
        .insert("snapshot-config".into(), snap.to_string_lossy().to_string());
    let selected = frame.export_request(&r)?;
    run(&selected, &ctx, &mut vec![])?;
    let outcome: Value = serde_json::from_slice(&fs::read(&result)?)?;
    assert_eq!(outcome["cutoffs"], json!(frame.cutoffs));
    assert_eq!(outcome["parameters"], json!(frame.parameters));
    let saved = Request::read_config(fs::File::open(&snap)?)?;
    assert!(saved.output.is_none() && saved.opt("snapshot-config").is_none());
    let mut out = Vec::new();
    run(&saved, &ctx, &mut out)?;
    assert_eq!(
        serde_json::from_slice::<Value>(&out)?["parameters"],
        outcome["parameters"]
    );
    fs::write(&log, b"Sample\tx\n0\t9\n1000\t2\n2000\t3e0\n")?;
    assert!(run(&saved, &ctx, &mut Vec::new()).is_err());
    Ok(())
}

#[test]
fn deterministic_byte_chunks_match_offline_and_by_hand() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut r = Request {
        action: Action::Monitor,
        columns: vec!["x".into()],
        thin: 2,
        burnin: Some(Burnin::Percent(23)),
        temp_dir: tmp.path().into(),
        ..Default::default()
    };
    r.chain_burnin.insert(2, Burnin::Samples(3));
    r.chain_burnin.insert(3, Burnin::States(200000));
    let mut files = vec![];
    let mut streams = vec![];
    let mut ends = vec![];
    for chain in 0..3 {
        let log = tmp.path().join(format!("{chain}.log"));
        let tree = tmp.path().join(format!("{chain}.trees"));
        r.inputs.push(log.clone());
        files.extend([log, tree]);
        let mut a = String::from("state\tx\tgroup\r\n");
        let mut b = String::from("#NEXUS\nBegin trees;\n");
        let (mut left, mut right) = (vec![], vec![]);
        let step = if chain == 2 { 100000 } else { 41700 };
        for i in 0..40 {
            a.push_str(&format!("{}\t{}e0\t温度\r\n", i * step, i * 2 + chain));
            left.push(a.len());
            if i % 6 == 0 {
                b.push_str(&format!(
                    "tree STATE_{} = [&R] (a:[&mutations={{\"突变;{i}\"}}]1,b:1);\n",
                    i * step
                ));
                right.push(b.len() - 1);
            }
        }
        a.push_str("9000000\t9e");
        b.push_str("tree STATE_8000000 = [&R] (a:1,");
        ends.extend([left, right]);
        streams.extend([a.into_bytes(), b.into_bytes()]);
    }
    let trees = files.iter().skip(1).step_by(2).collect::<Vec<_>>();
    r.options
        .insert("trees".into(), serde_json::to_string(&trees)?);
    r.options.insert("common-prefix".into(), "true".into());
    r.options.insert("curve-every".into(), "7".into());
    r.options.insert("follow".into(), "true".into());
    for f in &files {
        fs::write(f, [])?;
    }
    let mut rng = 20261229u64;
    let mut offsets = vec![0usize; files.len()];
    let c = Context::default();
    let mut monitor = Monitor::new(&r)?;
    let mut checks = 0;
    let mut chunks = 0;
    while offsets.iter().zip(&streams).any(|(&i, s)| i < s.len()) {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        let j = (rng >> 32) as usize % files.len();
        let len = (1 + ((rng >> 9) as usize % 5)).min(streams[j].len() - offsets[j]);
        if len == 0 {
            continue;
        }
        let pos = offsets[j];
        put(&files[j], &streams[j][pos..pos + len])?;
        chunks += 1;
        offsets[j] += len;
        if let Some(f) = monitor.poll(&c)? {
            checks += 1;
            let mut saved = Monitor::new(&f.replay(&r)?)?;
            let actual = saved.poll(&c)?.unwrap();
            assert_eq!(f.parameters, actual.parameters);
            assert_eq!(f.chains, actual.chains);
            assert_eq!(json!(f.cutoffs), json!(actual.cutoffs));
            for (chain, row) in f.chains.iter().enumerate() {
                let index = 2 * chain;
                let count = ends[index].partition_point(|&limit| limit <= offsets[index]);
                let trees = ends[index + 1].partition_point(|&limit| limit <= offsets[index + 1]);
                let selected = match chain {
                    0 => count * 23 / 100,
                    1 => 3,
                    _ => 2,
                };
                let values = (selected..count).step_by(2).collect::<Vec<_>>();
                assert_eq!(row["complete"], count);
                assert_eq!(row["tree_count"], trees);
                assert_eq!(row["pairing"]["matched"], trees.min(count.div_ceil(6)));
                assert_eq!(row["retained"], values.len());
                if !values.is_empty() {
                    let rec = f.parameters[0]["chains"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .find(|v| v["chain"] == chain + 1)
                        .unwrap();
                    let sum = values.iter().map(|&i| 2 * i + chain).sum::<usize>();
                    assert!(
                        (rec["summary"]["mean"].as_f64().unwrap()
                            - sum as f64 / values.len() as f64)
                            .abs()
                            < 1e-12
                    );
                    assert!(rec["ess_per_hour"].is_null());
                }
            }
        }
        assert!(monitor.poll(&c)?.is_none());
    }
    assert!(chunks > 1000 && checks >= 120);
    Ok(())
}

#[test]
fn restart_isolated_after_truncation_reversal_and_file_replacement() -> Result<()> {
    for failure in ["truncate", "reverse", "replace"] {
        let tmp = tempfile::tempdir()?;
        let files = vec![tmp.path().join("a.log"), tmp.path().join("b.log")];
        for file in &files {
            fs::write(file, b"state\tx\n0\t1\n1000\t2\n")?;
        }
        let r = Request {
            action: Action::Monitor,
            inputs: files.clone(),
            temp_dir: tmp.path().into(),
            options: [("follow".to_owned(), "true".to_owned())].into(),
            ..Default::default()
        };
        let mut monitor = Monitor::new(&r)?;
        let c = Context::default();
        assert_eq!(monitor.poll(&c)?.unwrap().chains[0]["retained"], 2);
        match failure {
            "truncate" => fs::write(&files[0], b"state\tx\n")?,
            "reverse" => put(&files[0], b"0\t2\n")?,
            _ => {
                let fresh = tmp.path().join("replacement");
                fs::write(&fresh, b"state\tx\n0\t1\n1000\t2\n")?;
                fs::rename(&fresh, &files[0])?;
            }
        }
        put(&files[1], b"2000\t3\n")?;
        let f = monitor.poll(&c)?.unwrap();
        assert_eq!(f.chains[0]["status"], "restarted");
        assert_eq!(f.chains[0]["retained"], 0);
        assert_eq!(f.chains[1]["retained"], 3);
        assert!(f.replay(&r).is_err());
        assert!(monitor.poll(&c)?.is_none());
    }
    Ok(())
}

#[test]
fn preview_preserves_order_when_maximum_precedes_minimum() {
    let states: Vec<_> = (0..9).collect();
    let x = [2., 9., 3., -5., 4., 3., 1., 6., 2.];
    assert_eq!(
        envelope(&states, &x, 4),
        vec![(0, 2.), (1, 9.), (3, -5.), (8, 2.)]
    );
}

#[test]
fn bounded_history_uses_original_states_and_the_complete_last_prefix() -> anyhow::Result<()> {
    use sophy_model::{Action, Context, Request};
    use sophy_service::monitor::Monitor;
    let dir = tempfile::tempdir()?;
    let mut r = Request {
        action: Action::Monitor,
        ..Default::default()
    };
    for i in [0, 1] {
        let path = dir.path().join(format!("chain-{i}.log"));
        let mut text = "state\tx\n".to_owned();
        for j in 0..31 {
            text.push_str(&format!(
                "{}\t{}\n",
                9007199254740993_i128 + j * 1000,
                (j * 11 + i * 5) % 17
            ));
        }
        std::fs::write(&path, text)?;
        r.inputs.push(path);
    }
    r.options.insert("curve-points".into(), "7".into());
    let frame = Monitor::new(&r)?.poll(&Context::default())?.unwrap();
    let value = &frame.parameters[0];
    let curve = value["history"].as_array().unwrap();
    assert_eq!(curve.len(), 7);
    let last = curve.last().unwrap();
    assert_eq!(last["state"], 9007199254770993_i64);
    assert_eq!(last["diagnostics"], value["diagnostics"]);
    assert_eq!(last["ess"][0], value["chains"][0]["summary"]["ess"]);
    r.options.insert("curve-every".into(), "2".into());
    assert!(Monitor::new(&r).is_err());
    r.options.remove("curve-every");
    for n in ["0", "513"] {
        r.options.insert("curve-points".into(), n.into());
        assert!(Monitor::new(&r).is_err());
    }
    Ok(())
}

#[test]
fn invalid_append_does_not_publish_rows_beyond_committed_log_or_tree_bytes() -> Result<()> {
    for failure in ["numeric", "rollback", "tree"] {
        let d = tempfile::tempdir()?;
        let log = d.path().join("chain.log");
        let tree = d.path().join("chain.trees");
        fs::write(&log, "state\tx\ty\n0\t1\t2\n1\t2\t3\n")?;
        fs::write(
            &tree,
            "tree STATE_0 = (a:1,b:1);\ntree STATE_1 = (a:1,b:1);\n",
        )?;
        let task = Request {
            action: Action::Monitor,
            inputs: vec![log.clone()],
            columns: vec!["x".into(), "y".into()],
            options: [
                ("follow".into(), "true".into()),
                ("trees".into(), serde_json::to_string(&[&tree])?),
            ]
            .into(),
            ..Default::default()
        };
        let mut monitor = Monitor::new(&task)?;
        let ctx = Context::default();
        let before = monitor.poll(&ctx)?.unwrap();
        match failure {
            "numeric" => put(&log, b"2\t3\t4\n3\t1\tbad\n")?,
            "rollback" => put(&log, b"2\t3\t4\n0\t1\t2\n")?,
            _ => put(
                &tree,
                b"tree STATE_2 = (b:1,a:1);\ntree STATE_1 = (a:1,b:1);\n",
            )?,
        }
        let after = monitor.poll(&ctx)?.unwrap();
        assert_eq!(
            after.chains[0]["status"],
            if failure == "numeric" {
                "failed"
            } else {
                "restarted"
            }
        );
        assert_eq!(after.chains[0]["retained"], 0);
        for key in ["complete", "latest", "tree_count", "tree_latest", "pairing"] {
            assert_eq!(after.chains[0][key], before.chains[0][key]);
        }
        assert_eq!(
            serde_json::to_value(after.cutoffs.clone())?,
            serde_json::to_value(before.cutoffs)?
        );
        assert!(after.replay(&task).is_err());
        assert!(monitor.poll(&ctx)?.is_none());
    }
    Ok(())
}

#[test]
fn rewritten_prefix_and_disappearance_stop_old_feed_but_new_session_starts_clean() -> Result<()> {
    use std::time::{Duration, SystemTime};
    for failure in ["same-length", "regrow", "missing"] {
        let d = tempfile::tempdir()?;
        let path = d.path().join("growing.log");
        let mut original = String::from("state\tx\n");
        for i in 0..300 {
            original.push_str(&format!("{i}\t1\n"));
        }
        fs::write(&path, &original)?;
        let task = Request {
            action: Action::Monitor,
            inputs: vec![path.clone()],
            options: [("follow".into(), "true".into())].into(),
            ..Default::default()
        };
        let ctx = Context::default();
        let mut old = Monitor::new(&task)?;
        let first = old.poll(&ctx)?.unwrap();
        let replay = first.replay(&task)?;
        match failure {
            "same-length" => {
                let changed = original.replacen("150\t1\n", "150\t7\n", 1);
                fs::write(&path, changed)?;
                OpenOptions::new()
                    .write(true)
                    .open(&path)?
                    .set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(172800))?;
            }
            "regrow" => {
                let changed = original.replacen("0\t1\n", "0\t9\n", 1) + "300\t3\n";
                fs::write(&path, changed)?;
            }
            _ => fs::remove_file(&path)?,
        }
        let second = old.poll(&ctx)?.unwrap();
        assert_eq!(second.chains[0]["status"], "restarted");
        assert_eq!(second.chains[0]["retained"], 0);
        assert!(Monitor::new(&replay)?.poll(&ctx).is_err());
        fs::write(&path, "state\tx\n500\t9\n501\t2\n")?;
        assert!(old.poll(&ctx)?.is_none());
        let fresh = Monitor::new(&task)?.poll(&ctx)?.unwrap();
        assert_eq!(fresh.chains[0]["first"], 500);
        assert_eq!(fresh.chains[0]["complete"], 2);
    }
    Ok(())
}

#[cfg(unix)]
#[test]
fn revoked_read_access_on_idle_file_is_checked_before_claiming_no_change() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let d = tempfile::tempdir()?;
    let path = d.path().join("idle.log");
    fs::write(&path, "state\tx\n0\t4\n1\t9\n")?;
    let task = Request {
        action: Action::Monitor,
        inputs: vec![path.clone()],
        options: [("follow".into(), "true".into())].into(),
        ..Default::default()
    };
    let ctx = Context::default();
    let mut monitor = Monitor::new(&task)?;
    monitor.poll(&ctx)?.unwrap();
    let saved = fs::metadata(&path)?.permissions();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000))?;
    let denied = fs::File::open(&path).is_err();
    let update = monitor.poll(&ctx);
    fs::set_permissions(&path, saved)?;
    // Elevated CI users can still have read access to their temporary files.
    if denied {
        let frame = update?.unwrap();
        assert_eq!(frame.chains[0]["status"], "failed");
        assert_eq!(frame.chains[0]["retained"], 0);
    } else {
        assert!(update?.is_none());
    }
    Ok(())
}

#[test]
fn tre_files_and_gzip_magic_are_identified_even_when_the_header_is_split() -> Result<()> {
    let d = tempfile::tempdir()?;
    let tree = d.path().join("chain.TrE");
    let log = d.path().join("compressed.log");
    fs::write(&tree, "tree STATE_9007199254740993 = (a:1,b:1);\n")?;
    fs::write(&log, [0x1f])?;
    let mut task = Request {
        action: Action::Monitor,
        inputs: vec![tree.clone(), log.clone()],
        options: [("follow".into(), "true".into())].into(),
        ..Default::default()
    };
    let ctx = Context::default();
    let mut monitor = Monitor::new(&task)?;
    let frame = monitor.poll(&ctx)?.unwrap();
    assert_eq!(frame.chains[0]["tree_latest"], 9007199254740993_i64);
    assert!(frame.cutoffs[0].log.is_none());
    assert_eq!(frame.chains[1]["status"], "waiting");

    put(&log, &[0x8b, 8, 0])?;
    put(&tree, b"tree STATE_9007199254740994 = (b:1,a:1);\n")?;
    let frame = monitor.poll(&ctx)?.unwrap();
    assert_eq!(frame.chains[0]["tree_count"], 2);
    assert_eq!(frame.chains[1]["status"], "failed");
    assert!(frame.chains[1]["error"].as_str().unwrap().contains("gzip"));
    assert_eq!(frame.cutoffs[1].log.as_ref().unwrap().bytes, 0);

    task.options.clear();
    task.inputs = vec![log];
    let error = Monitor::new(&task)?.poll(&ctx).unwrap_err();
    assert!(error.to_string().contains("uncompressed input"));
    Ok(())
}

#[test]
fn preview_and_history_limits_never_thin_statistics() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("bounded.log");
    let mut text = "state\tx\ty\n".to_owned();
    for i in 0..3000 {
        text.push_str(&format!("{}\t{}\t{}\n", i, i % 47, i % 13));
    }
    fs::write(&path, text)?;
    let mut r = Request {
        action: Action::Monitor,
        inputs: vec![path],
        burnin: Some(Burnin::Samples(0)),
        memory_limit: 2 << 20,
        ..Default::default()
    };
    let ctx = Context::default();
    let baseline = Monitor::new(&r)?.poll(&ctx)?.unwrap();
    assert_eq!(baseline.parameters.len(), 2);
    for (key, value) in [("curve-every", "1"), ("preview-points", "1000000")] {
        r.options.insert(key.into(), value.into());
        let err = Monitor::new(&r)?.poll(&ctx).unwrap_err();
        assert!(err.to_string().contains("memory limit exceeded by monitor"));
        r.options.remove(key);
    }
    r.options.insert("preview-points".into(), "8".into());
    r.options.insert("curve-points".into(), "3".into());
    let bounded = Monitor::new(&r)?.poll(&ctx)?.unwrap();
    assert_eq!(bounded.chains, baseline.chains);
    for (p, b) in bounded.parameters.iter().zip(&baseline.parameters) {
        assert_eq!(p["chains"][0]["summary"], b["chains"][0]["summary"]);
        assert_eq!(p["chains"][0]["summary"]["count"], 3000);
        assert!(p["chains"][0]["preview"].as_array().unwrap().len() <= 8);
        assert_eq!(p["history"][2]["ess"][0], b["chains"][0]["summary"]["ess"]);
    }
    Ok(())
}

#[test]
fn history_uses_the_furthest_chain_that_contains_each_column() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("a.log");
    let b = dir.path().join("b.log");
    fs::write(&a, "state\tx\ty\n0\t1\t4\n5\t2\t6\n10\t3\t8\n")?;
    fs::write(&b, "state\ty\tz\n0\t2\t7\n9\t4\t9\n18\t6\t11\n27\t8\t13\n")?;
    let mut r = Request {
        action: Action::Monitor,
        inputs: vec![a, b],
        burnin: Some(Burnin::Samples(0)),
        ..Default::default()
    };
    r.options.insert("curve-points".into(), "2".into());
    let ctx = Context::default();
    let full = Monitor::new(&r)?.poll(&ctx)?.unwrap();
    for (p, (id, end)) in full
        .parameters
        .iter()
        .zip([("x", 10), ("y", 27), ("z", 27)])
    {
        assert_eq!(p["column"], id);
        assert_eq!(p["history"][1]["state"], end);
        assert_eq!(p["history"][1]["diagnostics"], p["diagnostics"]);
    }
    r.options.remove("curve-points");
    r.options.insert("curve-every".into(), "2".into());
    let fixed = Monitor::new(&r)?.poll(&ctx)?.unwrap();
    assert_eq!(fixed.parameters[1]["history"].as_array().unwrap().len(), 1);
    assert_eq!(fixed.parameters[1]["history"][0]["state"], 5);
    assert_eq!(fixed.parameters[2]["history"][1]["state"], 27);
    Ok(())
}

#[test]
fn automatic_columns_follow_complete_numeric_fields_across_reordered_chains() -> Result<()> {
    let tmp = tempfile::tempdir()?;
    let a = tmp.path().join("first.log");
    let b = tmp.path().join("second.log");
    put(
        &a,
        b"state\tnumMuts\tzeta\tlabel\talpha\n0\t20\t4\tA\t0.25\n10\t22\t6\tB\t0.75\n20\t30\t1",
    )?;
    put(
        &b,
        b"Sample\talpha\tnumMuts\tzeta\n0\t0.1\t21\t1\n10\t0.7\t23\t3\n",
    )?;
    let mut r = Request {
        action: Action::Monitor,
        inputs: vec![a.clone(), b],
        burnin: Some(Burnin::Percent(0)),
        ..Default::default()
    };
    let c = Context::default();
    let mut m = Monitor::new(&r)?;
    let f = m.poll(&c)?.unwrap();
    assert_eq!(
        f.parameters
            .iter()
            .map(|v| v["column"].as_str().unwrap())
            .collect::<Vec<_>>(),
        ["numMuts", "zeta", "alpha"]
    );
    assert_eq!(f.parameters[1]["chains"][0]["summary"]["mean"], 5.);
    assert_eq!(f.parameters[1]["chains"][1]["summary"]["mean"], 2.);
    assert_eq!(f.parameters[2]["chains"][0]["summary"]["mean"], 0.5);
    assert!(m.poll(&c)?.is_none());
    let replay = f.replay(&r)?;
    put(&a, b"2\tA\t1\n")?;
    let next = m.poll(&c)?.unwrap();
    assert_eq!(next.chains[0]["complete"], 3);
    let mut check = Monitor::new(&replay)?;
    assert_eq!(check.poll(&c)?.unwrap().parameters, f.parameters);
    r.columns = vec!["alpha".into()];
    let single = Monitor::new(&r)?.poll(&c)?.unwrap();
    assert_eq!(single.parameters.len(), 1);
    assert_eq!(single.parameters[0], next.parameters[2]);
    Ok(())
}
