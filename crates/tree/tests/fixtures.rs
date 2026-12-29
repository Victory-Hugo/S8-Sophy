use serde_json::Value;
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::path::{Path, PathBuf};

fn input(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/inputs")
        .join(name)
}
fn base(action: Action, split: bool) -> Request {
    let inputs = if split {
        vec![input("part1.trees"), input("part2.trees")]
    } else {
        vec![input("all.trees")]
    };
    Request {
        action,
        inputs,
        burnin: Some(Burnin::Samples(0)),
        threads: 2,
        ..Default::default()
    }
}
fn json(r: &Request) -> Value {
    let mut data = vec![];
    sophy_tree::run(r, &Context::default(), &mut data).unwrap();
    serde_json::from_slice(&data).unwrap()
}
#[test]
fn all_five_clades_both_layouts() {
    let expected = include_str!("../../../tests/fixtures/expected-trees.tsv");
    for split in [false, true] {
        for compat in [Compat::Sophy, Compat::Beastx, Compat::Beast2] {
            for low in [false, true] {
                let mut req = base(Action::Annotate, split);
                req.compat = compat;
                req.options.insert("topology".into(), "mcc".into());
                if low {
                    req.options.insert("low-memory".into(), "true".into());
                    req.threads = 1;
                }
                let values = json(&req);
                let rows = values.as_array().unwrap();
                assert_eq!(rows.len(), 5);
                for line in expected.lines().skip(1) {
                    let fields = line.split('\t').collect::<Vec<_>>();
                    let clade = fields[0].chars().map(|x| x.to_string()).collect::<Vec<_>>();
                    let row = rows
                        .iter()
                        .find(|a| a["clade"] == serde_json::json!(clade))
                        .unwrap();
                    assert_eq!(row["count"], fields[1].parse::<usize>().unwrap());
                    for (i, key) in [(3, "support"), (4, "mean"), (5, "ca")] {
                        assert!(
                            (row[key].as_f64().unwrap() - fields[i].parse::<f64>().unwrap()).abs()
                                <= 1e-12
                        );
                    }
                    assert_eq!(row["on_mcc"], fields[6] == "1");
                }
            }
        }
    }
}
#[test]
fn rf_distance_and_complete_between_chain_pairs() {
    let mut r = base(Action::Treetrace, true);
    for block in [1, 2, 64] {
        r.options.insert("block-size".into(), block.to_string());
        let report = json(&r);
        assert_eq!(report["pairs"], 10);
        assert_eq!(report["chains"][0]["distance_trace"][1]["symmetric_rf"], 0);
        assert_eq!(report["chains"][0]["distance_trace"][2]["symmetric_rf"], 4);
        assert_eq!(
            report["chains"][0]["distance_trace"][2]["x_one_sided_rf"],
            2
        );
        assert_eq!(
            report["chains"][0]["lag_pairs"],
            serde_json::json!([3, 2, 1])
        );
        assert_eq!(report["between"][0]["pairs"], 6);
        assert_eq!(report["between"][0]["rf"]["0"], 3);
        assert_eq!(report["between"][0]["rf"]["4"], 3);
        assert_eq!(report["clades"].as_array().unwrap().len(), 4);
    }
}
#[test]
fn delphy_reference_single_chain() {
    let data = json(&base(Action::Treetrace, false));
    let row = &data["chains"][0];
    assert_eq!(row["lag_squares"], serde_json::json!([0, 48, 16, 16, 16]));
    assert!((row["act"].as_f64().unwrap() - 1.722222222222222).abs() < 1e-12);
    assert!((row["ess"].as_f64().unwrap() - 2.903225806451613).abs() < 1e-12);
}
#[test]
fn rejected_modes_and_empty_selection() {
    for (k, v) in [
        ("topology", "CCD0"),
        ("heights", "unsupported"),
        ("limit-frequency", "1.1"),
        ("kde-count", "2"),
        ("hpd-intervals", "0"),
    ] {
        let mut req = base(Action::Annotate, false);
        req.options.insert(k.into(), v.into());
        assert!(sophy_tree::run(&req, &Context::default(), &mut vec![]).is_err());
    }
    let mut req = base(Action::Annotate, true);
    req.chain_burnin.insert(2, Burnin::States(9000));
    assert!(sophy_tree::run(&req, &Context::default(), &mut vec![]).is_err());
}

#[test]
fn eight_distances_distinguish_x_and_scientific_rules() {
    let dir = tempfile::TempDir::new().unwrap();
    let mut r = base(Action::Annotate, false);
    r.options.insert("topology".into(), "mcc".into());
    for legacy in [false, true] {
        r.compat = if legacy {
            Compat::Beastx
        } else {
            Compat::Sophy
        };
        let path = dir.path().join(format!("metrics-{legacy}.tsv"));
        r.options
            .insert("metrics".into(), path.to_string_lossy().into_owned());
        let _ = json(&r);
        let table = std::fs::read_to_string(path).unwrap();
        let rows: Vec<Vec<f64>> = table
            .lines()
            .skip(1)
            .map(|l| l.split('\t').map(|x| x.parse().unwrap()).collect())
            .collect();
        assert_eq!(rows.len(), 5);
        let offset = if legacy { 1 } else { 3 };
        assert!(rows.iter().all(|r| r.len() == offset + 8));
        // AB/CD each carry length 3 on the target. AC/BD are 4 on
        // sample 2. X does not close the residual sorted-list tail.
        let branch2 = if legacy { 41. } else { 50. };
        let expected: [f64; 8] = [branch2, 50., 4., 21.5, 54., 4., branch2 + 4., 200.];
        for (x, y) in rows[2][offset..].iter().zip(expected) {
            assert!((x * x - y).abs() < 1e-12);
        }
        if legacy {
            // X scans the hash set for the first containing group. In this
            // case the root precedes CD, even on two identical trees.
            assert!((rows[1][offset + 1].powi(2) - 18.).abs() < 1e-12);
        } else {
            assert!(rows[1][offset..].iter().all(|v| *v == 0.));
            assert_eq!(rows[2][2], 2000.);
        }
    }
}

#[test]
fn fixed_trace_scores_constant_chains_against_a_separate_reference() {
    let d = tempfile::TempDir::new().unwrap();
    let a = d.path().join("chain-a.trees");
    let b = d.path().join("chain-b.trees");
    let reference = d.path().join("reference.tree");
    let table = d.path().join("clades.tsv");
    let first = "(((A,B),C),(D,E));";
    let reordered = "((E,D),(C,(B,A)));";
    let other = "(((A,C),B),(D,E));";
    std::fs::write(&a, first.repeat(100)).unwrap();
    std::fs::write(&b, reordered.repeat(75)).unwrap();
    std::fs::write(&reference, other).unwrap();
    let mut r = base(Action::Treetrace, true);
    r.inputs = vec![a, b.clone()];
    r.options.insert("fixed-topology".into(), "true".into());
    r.options
        .insert("reference".into(), reference.to_string_lossy().into_owned());
    r.options
        .insert("clade-report".into(), table.to_string_lossy().into_owned());
    r.options.insert("compact-clades".into(), "true".into());
    let j = json(&r);
    assert_eq!(j["distinct_rf_topologies"], 1);
    assert_eq!(j["settings"]["fixed"], true);
    assert_eq!(j["pairs"], 175 * 174 / 2);
    assert_eq!(j["between"][0]["rf"], serde_json::json!({"0":7500}));
    assert_eq!(j["chains"][0]["within_rf"], serde_json::json!({"0":4950}));
    assert_eq!(j["chains"][1]["within_rf"], serde_json::json!({"0":2775}));
    assert_eq!(j["chains"][0]["distance_trace"][5]["symmetric_rf"], 2);
    assert_eq!(
        j["chains"][1]["lag_squares"],
        serde_json::json!(vec![0; 75])
    );
    assert!(j["chains"][0]["ess"].is_null());
    for c in j["clades"].as_array().unwrap() {
        assert_eq!(c["count"], serde_json::json!([100, 75]));
    }
    let rows = std::fs::read_to_string(&table).unwrap();
    let rows: Vec<_> = rows
        .lines()
        .skip(1)
        .map(|line| serde_json::from_str::<Value>(line.split('\t').nth(1).unwrap()).unwrap())
        .collect();
    assert_eq!(rows.len(), 6);
    assert!(
        rows.iter()
            .any(|v| v["children"] == serde_json::json!(["A", "B"]))
    );
    assert!(
        rows.iter()
            .any(|v| v["children"] == serde_json::json!(["C", 5]))
    );
    r.options.remove("clade-report");
    std::fs::write(&b, other.repeat(75)).unwrap();
    let err = sophy_tree::run(&r, &Context::default(), &mut Vec::new()).unwrap_err();
    let details = format!("{err:#}");
    assert!(
        details.contains("chain 2, tree 1") && details.contains("--fixed-topology mismatch"),
        "{details}"
    );
    r.options.remove("fixed-topology");
    let j = json(&r);
    assert_eq!(j["distinct_rf_topologies"], 2);
    assert_eq!(j["settings"]["fixed"], false);
    assert_eq!(j["between"][0]["rf"], serde_json::json!({"2":7500}));
    assert_eq!(j["clades"][0]["max_difference"], 1.);
    r.options.insert("low-memory".into(), "true".into());
    assert_eq!(json(&r)["between"], j["between"]);
}

#[test]
fn fixed_trace_checks_root_ancestor_even_when_rf_excludes_it() {
    let d = tempfile::TempDir::new().unwrap();
    let file = d.path().join("swapped.trees");
    std::fs::write(&file, "(A:0,B:1);(A:1,B:0);").unwrap();
    let mut r = base(Action::Treetrace, false);
    r.inputs = vec![file];
    r.compat = Compat::Beast2;
    let j = json(&r);
    assert_eq!(j["distinct_rf_topologies"], 1);
    assert_eq!(j["settings"]["fixed"], false);
    assert_eq!(j["chains"][0]["within_rf"], serde_json::json!({"0":1}));
    r.options.insert("fixed-topology".into(), "true".into());
    let err = sophy_tree::run(&r, &Context::default(), &mut Vec::new()).unwrap_err();
    assert!(format!("{err:#}").contains("--fixed-topology mismatch"));
    r.options.insert("no-sa".into(), "true".into());
    assert_eq!(json(&r)["settings"]["fixed"], true);
}

#[test]
fn beastx_uses_intersection_of_tree_and_state_thresholds_before_thinning() {
    let d = tempfile::TempDir::new().unwrap();
    let mut r = base(Action::Annotate, false);
    r.compat = Compat::Beastx;
    r.options.insert("topology".into(), "mcc".into());
    r.options.insert("burnin-trees".into(), "2".into());
    r.thin = 2;
    for (pass, threshold) in [None, Some(1000), Some(3000)].into_iter().enumerate() {
        r.burnin = threshold.map(Burnin::States);
        let path = d.path().join(format!("report-{pass}.json"));
        r.options
            .insert("tree-summary".into(), path.to_string_lossy().into_owned());
        let _ = json(&r);
        let summary: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let chain = &summary["chains"][0];
        assert_eq!(chain["burnin_trees"], 2);
        assert_eq!(chain["first_index"], if pass == 2 { 3 } else { 2 });
        assert_eq!(chain["retained"], if pass == 2 { 1 } else { 2 });
        assert_eq!(summary["settings"]["min_count"], 0);
    }
    r.options.remove("tree-summary");
    for b in [Burnin::Samples(1), Burnin::Percent(5)] {
        r.burnin = Some(b);
        assert!(sophy_tree::run(&r, &Context::default(), &mut Vec::new()).is_err());
    }
    r.burnin = None;
    r.compat = Compat::Beast2;
    assert!(sophy_tree::run(&r, &Context::default(), &mut Vec::new()).is_err());
}
