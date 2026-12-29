use serde_json::{Value, json};
use sophy_model::{Action, Burnin, Compat, Context, Format, Request};
use std::path::Path;
use tempfile::TempDir;

fn fixture(dir: &TempDir, text: &str, compat: Compat) -> Request {
    let file = dir.path().join("posterior.trees");
    std::fs::write(&file, text).unwrap();
    let mut r = Request {
        action: Action::Annotate,
        compat,
        burnin: Some(Burnin::Samples(0)),
        inputs: vec![file],
        threads: 1,
        ..Default::default()
    };
    r.options.insert("topology".into(), "mcc".into());
    r
}
fn run(r: &Request) -> String {
    let mut out = vec![];
    sophy_tree::run(r, &Context::default(), &mut out).unwrap();
    String::from_utf8(out).unwrap()
}
fn row(r: &Request, names: &[&str]) -> Value {
    let raw: Vec<Value> = serde_json::from_str(&run(r)).unwrap();
    raw.into_iter()
        .find(|v| v["clade"] == json!(names))
        .unwrap()
}
fn output(req: &mut Request, key: &str, path: &Path) {
    req.options.insert(key.into(), path.display().to_string());
}
#[test]
fn exact_limits_and_x_kde_regression() {
    let dir = TempDir::new().unwrap();
    for n in [9, 10, 11, 99, 100, 101, 199, 200, 201] {
        let text = (0..n)
            .map(|i| format!("((A:{},B:{}):{},C:500);\n", i + 1, i + 1, 499 - i))
            .collect::<String>();
        let mut req = fixture(&dir, &text, Compat::Beastx);
        req.options.insert("kde".into(), "true".into());
        let result = row(&req, &["A", "B"]);
        let fields = &result["attributes"];
        assert_eq!(fields["height_95.0%_HPD"].is_array(), n >= 10);
        assert_eq!(fields["height_KDE"].is_array(), n >= 100);
        if n >= 100 {
            assert_eq!(fields["height_KDE"].as_array().unwrap().len(), 101);
        }
        req.compat = Compat::Sophy;
        req.options.insert("kde-count".into(), "32".into());
        req.options
            .insert("hpd-intervals".into(), "0.5,0.95,0.99".into());
        let result = row(&req, &["A", "B"]);
        let fields = &result["attributes"];
        assert!(fields["height_50%_HPD"].is_array() && fields["height_99%_HPD"].is_array());
        assert_eq!(fields["height_KDE"].is_array(), n >= 200);
        if n >= 200 {
            assert_eq!(fields["height_KDE"].as_array().unwrap().len(), 33);
        }
    }
}
#[test]
fn node_edge_and_mixed_traits() {
    let dir = TempDir::new().unwrap();
    let text = "((A:1,B:1)[&flag=true,shape='a b',vec={1.1,2.0},rate=1.5]:[&rate=2.5]4,C:5);\n((A:3,B:3)[&flag=false,shape='d',vec={3.1,2.0},rate=2.5]:[&rate=3.5]2,C:5);";
    let mut r = fixture(&dir, text, Compat::Sophy);
    r.options.insert("no-hpd2d".into(), "true".into());
    let v = row(&r, &["A", "B"]);
    let f = &v["attributes"];
    assert_eq!(f["flag"], 0.5);
    assert_eq!(f["shape"], "a b+d");
    assert_eq!(f["shape.prob"], 1.0);
    assert_eq!(f["vec1"], 2.1);
    assert_eq!(f["rate"], 2.);
    assert_eq!(v["edge_attributes"]["rate"], 3.);
    r.format = Format::Native;
    let tree = sophy_io::newick::parse(&run(&r)).unwrap().remove(0);
    assert_eq!(tree.nodes.len(), 5);
    let branch = &tree.nodes[2];
    assert_eq!(branch.length, 3.);
    assert!(branch.node_attrs[0].contains("rate=2.0"));
    assert_eq!(
        branch.edge_attrs,
        ["[&rate=3.0,rate_95%_HPD={2.5,3.5},rate_median=3.0,rate_range={2.5,3.5}]"]
    );
}
#[test]
fn target_exclusive_heights_and_common_ancestor() {
    let dir = TempDir::new().unwrap();
    let mut req = fixture(&dir, "((A:1,B:1):4,(C:2,D:2):3);", Compat::Beastx);
    let target = dir.path().join("target.tree");
    std::fs::write(&target, "((A:3,C:3):2,(B:2,D:2):3);").unwrap();
    req.options.remove("topology");
    output(&mut req, "target", &target);
    for (method, expected) in [("keep", 3.), ("mean", 3.), ("median", 3.), ("ca", 5.)] {
        req.options.insert("heights".into(), method.into());
        let v = row(&req, &["A", "C"]);
        assert_eq!(v["count"], 0);
        assert_eq!(v["support"], 0.);
        assert_eq!(v["mean"], Value::Null);
        assert_eq!(v["height"], expected);
        assert_eq!(v["ca"], 5.);
    }
}
#[test]
fn common_ancestor_and_conditional_are_separate() {
    let dir = TempDir::new().unwrap();
    let mut req = fixture(
        &dir,
        include_str!("../../../tests/fixtures/inputs/all.trees"),
        Compat::Beast2,
    );
    let v = row(&req, &["A", "B"]);
    assert_eq!(v["attributes"]["height"], 2.);
    assert_eq!(v["attributes"]["CAheight_mean"], 3.2);
    assert_eq!(v["height"], 3.2);
    assert_eq!(v["support"], 0.6);
    req.options.insert("heights".into(), "mean".into());
    let v = row(&req, &["A", "B"]);
    assert_eq!(v["height"], 2.);
    assert_eq!(v["attributes"]["CAheight_mean"], Value::Null);
    req.format = Format::Native;
    let original = run(&req);
    req.options.insert("low-memory".into(), "true".into());
    req.threads = 4;
    assert_eq!(run(&req), original);
    let decoded = sophy_io::newick::parse(&original).unwrap();
    assert_eq!(decoded[0].nodes.len(), 7);
}
#[test]
fn sampled_ancestor_constraints_and_opt_out() {
    let dir = TempDir::new().unwrap();
    let mut req = fixture(&dir, "((A:0,B:1):3,C:4);((A:0,B:2):2,C:4);", Compat::Beast2);
    assert!(sophy_tree::run(&req, &Context::default(), &mut vec![]).is_err());
    req.options.insert("heights".into(), "mean".into());
    let v = row(&req, &["A", "B"]);
    assert_eq!(v["height"], 1.5);
    assert_eq!(v["sampled_ancestor"], "A");
    req.options.insert("no-sa".into(), "true".into());
    req.options.insert("heights".into(), "ca".into());
    let v = row(&req, &["A", "B"]);
    assert_eq!(v["sampled_ancestor"], Value::Null);
}
#[test]
fn sampled_identity_changes_support_even_with_equal_descendant_sets() {
    let dir = TempDir::new().unwrap();
    let text = "((A:0,B:1):4,(C:2,D:2):3);((A:1,B:0):4,(C:2,D:2):3);((A:0,B:3):2,(C:2,D:2):3);";
    for no_sa in [false, true] {
        let mut req = fixture(&dir, text, Compat::Beast2);
        req.options.insert("heights".into(), "mean".into());
        req.temp_dir = dir.path().to_owned();
        if no_sa {
            req.options.insert("no-sa".into(), "true".into());
        }
        let all: Vec<Value> = serde_json::from_str(&run(&req)).unwrap();
        let ab = all
            .iter()
            .filter(|v| v["clade"] == json!(["A", "B"]))
            .collect::<Vec<_>>();
        if no_sa {
            assert_eq!(ab.len(), 1);
            assert_eq!(ab[0]["sampled_ancestor"], Value::Null);
            assert_eq!(ab[0]["support"], 1.0);
            assert_eq!(ab[0]["mean"], 5.0 / 3.0);
        } else {
            assert_eq!(ab.len(), 2);
            for (name, count, mean, target) in [("A", 2, 2.0, true), ("B", 1, 1.0, false)] {
                let branch = ab.iter().find(|v| v["sampled_ancestor"] == name).unwrap();
                assert_eq!(branch["count"], count);
                assert_eq!(branch["support"], f64::from(count) / 3.0);
                assert_eq!(branch["mean"], mean);
                assert_eq!(branch["on_target"], target);
            }
        }
        req.format = Format::Native;
        let expected = run(&req);
        req.threads = 4;
        req.options.insert("low-memory".into(), "true".into());
        assert_eq!(run(&req), expected);
        req.options.insert("external".into(), "true".into());
        assert_eq!(run(&req), expected);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }
}

#[test]
fn posterior_limit_and_negative_edges() {
    let dir = TempDir::new().unwrap();
    let mut req = fixture(
        &dir,
        "((A:9,B:9)[&v=2.0]:1,C:10);((A:1,C:1):1,B:2);",
        Compat::Sophy,
    );
    req.options.insert("limit-frequency".into(), "0.51".into());
    let v = row(&req, &["A", "B"]);
    assert_eq!(v["support"], 0.5);
    assert_eq!(v["height"], 9.);
    assert_eq!(v["length"], -3.);
    assert_eq!(v["attributes"]["v"], Value::Null);
    assert!(
        v["warnings"].as_array().unwrap()[0]
            .as_str()
            .unwrap()
            .contains("negative")
    );
}

#[test]
fn fixed_preserves_all_heights_and_ancestry_under_permutation() {
    let dir = TempDir::new().unwrap();
    let text = "((A:1,B:1)[&rate=2.0]:3,(C:2,D:2):2);((D:3,C:3):2,(B:2,A:2)[&rate=4.0]:3);";
    for compat in [Compat::Sophy, Compat::Beast2, Compat::Beastx] {
        let mut r = fixture(&dir, text, compat);
        r.threads = 3;
        for setting in ["ca", "mean", "keep", "median"] {
            r.options.insert("heights".into(), setting.into());
            r.options.remove("fixed-topology");
            let ordinary: Value = serde_json::from_str(&run(&r)).unwrap();
            r.options.insert("fixed-topology".into(), "true".into());
            let fixed: Value = serde_json::from_str(&run(&r)).unwrap();
            assert_eq!(fixed, ordinary);
            assert_eq!(fixed[0]["attributes"]["rate"], 3.);
        }
    }
}

#[test]
fn fixed_rejects_changed_clade_polytomy_or_sampled_ancestor_with_source() {
    let dir = TempDir::new().unwrap();
    for next in ["((A:0,C:1):1,B:2);", "(A:0,B:1,C:2);", "((B:0,A:1):1,C:2);"] {
        let mut r = fixture(&dir, &format!("((A:0,B:1):1,C:2);{next}"), Compat::Beast2);
        r.options.insert("heights".into(), "mean".into());
        r.options.insert("fixed-topology".into(), "true".into());
        let mut result = Vec::new();
        let e = sophy_tree::run(&r, &Context::default(), &mut result).unwrap_err();
        let reason = format!("{e:#}");
        assert!(
            reason.contains("--fixed-topology mismatch") && reason.contains("chain 1, tree 2"),
            "{reason}"
        );
        assert!(result.is_empty());
    }
}

#[test]
fn fixed_retained_tree_uses_state_cutoff_and_original_index() {
    let d = TempDir::new().unwrap();
    let mut req = fixture(
        &d,
        "#NEXUS\nBegin trees;\ntree STATE_7=((A,B),C);\ntree STATE_13=(A,(C,B));\ntree STATE_16=((A,B),C);\ntree STATE_19=((B,C),A);\nEnd;",
        Compat::Sophy,
    );
    req.burnin = Some(Burnin::States(9));
    req.thin = 2;
    req.options.insert("fixed-topology".into(), "true".into());
    req.options.insert("compact-clades".into(), "true".into());
    let summary = d.path().join("overview.json");
    output(&mut req, "tree-summary", &summary);
    let rows: Vec<Value> = serde_json::from_str(&run(&req)).unwrap();
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0]["taxon"], "A");
    assert_eq!(rows[3]["children"], json!([2, 1]));
    assert_eq!(rows[3]["count"], 2);
    let meta: Value = serde_json::from_slice(&std::fs::read(&summary).unwrap()).unwrap();
    assert_eq!(meta["source"]["index"], 1);
    assert_eq!(meta["source"]["state"], 13);
    assert_eq!(meta["chains"][0]["last"]["state"], 19);
}

#[test]
fn external_search_recomputes_only_exact_target_draws() {
    let d = TempDir::new().unwrap();
    for topology in ["mcc", "mscc"] {
        for heights in ["mean", "median", "ca", "keep"] {
            let mut r = fixture(
                &d,
                include_str!("../../../tests/fixtures/inputs/all.trees"),
                Compat::Beast2,
            );
            r.options.insert("topology".into(), topology.into());
            r.options.insert("heights".into(), heights.into());
            r.options.insert("limit-frequency".into(), "0.7".into());
            r.temp_dir = d.path().to_owned();
            r.format = Format::Native;
            let ordinary = run(&r);
            r.options.insert("external".into(), "true".into());
            assert_eq!(ordinary, run(&r));
            r.format = Format::Json;
            let v = row(&r, &["A", "B"]);
            assert_eq!(v["count"], 3);
            assert_eq!(v["mean"], 2.);
            assert_eq!(v["ca"], 3.2);
            assert_eq!(v["attributes"]["height"], Value::Null);
            assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
        }
    }
}

#[test]
fn exact_spill_matches_single_batch_for_every_mode() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let first = "((A[&x=1.0]:[&r=0.25]1,B:1)[&v={1.0,2.0},cat='a b'][&state=true]:[&rate=4.0]2,(C:2,D:2):1);";
    let rotated =
        "((D:1,C:1):3,(B:2,A[&x=3.0]:[&r=0.5]2)[&v={3.0,2.0},cat='c'][&state=false]:[&rate=6.0]2);";
    let different = "((A[&x=0.3]:[&r=0.75]2,C:2):2,(B:3,D:3):1);";
    for compat in [Compat::Beastx, Compat::Beast2, Compat::Sophy] {
        for mode in ["fixed-topology", "external", "ordinary"] {
            let mut data = format!("{first}{rotated}");
            if mode != "fixed-topology" {
                data.push_str(different);
            }
            let mut r = fixture(&d, &data, compat);
            r.temp_dir = temp.path().to_owned();
            r.options.insert("heights".into(), "ca".into());
            if mode != "ordinary" {
                r.options.insert(mode.into(), "true".into());
            }
            for format in [Format::Native, Format::Json, Format::Tsv] {
                r.format = format;
                r.options.remove("low-memory");
                r.threads = 1;
                let expected = run(&r);
                r.options.insert("low-memory".into(), "true".into());
                r.threads = 3;
                assert_eq!(run(&r), expected);
                assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
            }
        }
    }
}

#[test]
fn spill_fails_before_partial_output_and_removes_private_files() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let text = "((A[&description='long annotation field']:1,B:1):1,C:2);".repeat(100);
    let mut r = fixture(&d, &text, Compat::Sophy);
    r.temp_dir = temp.path().to_owned();
    r.options.insert("fixed-topology".into(), "true".into());
    r.options.insert("low-memory".into(), "true".into());
    for limit in [0, 6000] {
        r.temp_limit = limit;
        let mut result = vec![];
        let err = sophy_tree::run(&r, &Context::default(), &mut result).unwrap_err();
        let reason = format!("{err:#}");
        assert!(reason.contains("--temp-limit"), "{reason}");
        assert!(result.is_empty());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}

#[test]
fn automatic_fixed_detection_and_external_fallback_are_lossless() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let summary = d.path().join("auto-fixed.json");
    let mut r = fixture(&d, "((A:1,B:1):1,C:2);(C:3,(B:2,A:2):1);", Compat::Sophy);
    r.format = Format::Native;
    output(&mut r, "tree-summary", &summary);
    let expected = run(&r);
    let meta: Value = serde_json::from_slice(&std::fs::read(&summary).unwrap()).unwrap();
    assert_eq!(meta["settings"]["fixed"], true);
    assert_eq!(meta["passes"], 3); // index + count + annotate, without rereading the winner
    r.options.remove("tree-summary");
    r.options.insert("fixed-topology".into(), "true".into());
    assert_eq!(run(&r), expected);

    let mut data = String::new();
    // A sequence of distinct caterpillars. The posterior catalogue exceeds
    // one third of this memory budget but each single tree easily fits.
    for step in 0..120 {
        let mut row = format!("T{}:1", step);
        for k in 1..120 {
            row = format!("({row},T{}:1):1", (step + k) % 120);
        }
        data.push_str(&row);
        data.push_str(";\n");
    }
    let mut r = fixture(&d, &data, Compat::Sophy);
    r.format = Format::Native;
    r.temp_dir = temp.path().to_owned();
    let expected = run(&r);
    r.memory_limit = 4 << 20;
    let summary = d.path().join("auto-external.json");
    output(&mut r, "tree-summary", &summary);
    assert_eq!(run(&r), expected);
    let meta: Value = serde_json::from_slice(&std::fs::read(&summary).unwrap()).unwrap();
    assert_eq!(meta["settings"]["external"], true);
    assert_eq!(meta["source"]["index"], 0);
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
}

#[test]
fn version_file_matches_structured_providers_not_substrings_or_comments() {
    let d = TempDir::new().unwrap();
    let path = d.path().join("version.xml");
    std::fs::write(&path,r#"<package name="BEAST.app" version="2.7.8">
      <service type="beastfx.app.treeannotator.services.TopologySettingService">
       <provider classname="beastfx.app.treeannotator.services.MCCTopologyService" />
       <!-- <provider classname="beastfx.app.treeannotator.services.MaxSumCladeCrediblityTopologyService" /> -->
       <provider classname="beastfx.app.treeannotator.services.KeepHeightsNodeHeightsService"/>
      </service>
      <service type="beastfx.app.treeannotator.services.NodeHeightSettingService">
       <provider classname="beastfx.app.treeannotator.services.MeanNodeHeightService"/>
      </service></package>"#).unwrap();
    let mut r = fixture(&d, "((A:1,B:1):2,C:3);", Compat::Beast2);
    output(&mut r, "version-file", &path);
    r.options.insert("services".into(), "true".into());
    let v: Vec<Value> = serde_json::from_str(&run(&r)).unwrap();
    assert_eq!(v.len(), 2);
    assert_eq!(v[0][1], "MCC");
    assert_eq!(v[1][1], "mean");
    r.options.remove("services");
    assert!(sophy_tree::run(&r, &Context::default(), &mut vec![]).is_err());
    r.options.insert("heights".into(), "mean".into());
    assert!(run(&r).contains("posterior"));
    std::fs::write(&path, "<package>").unwrap();
    assert!(sophy_tree::run(&r, &Context::default(), &mut vec![]).is_err());
}

#[test]
fn compatible_missing_draws_and_header_layout() {
    let d = TempDir::new().unwrap();
    for compat in [Compat::Sophy, Compat::Beastx, Compat::Beast2] {
        let mut r = fixture(
            &d,
            "((A:1,B:1)[&rate=1.25]:4,C:5);((A:2,B:2):3,C:5);((A:3,B:3):2,C:5);",
            compat,
        );
        let v = row(&r, &["A", "B"]);
        let x = &v["attributes"];
        assert_eq!(
            x["rate"],
            if compat == Compat::Sophy {
                1.25
            } else {
                1.25 / 3.
            }
        );
        assert!(x["rate_median"].is_null() && x["rate_95%_HPD"].is_null());
        assert_eq!(v["observations"]["rate"], 1);
        r.options.insert("nexus-header".into(), "true".into());
        r.format = Format::Native;
        let output = run(&r);
        assert!(output.contains("Translate"));
        assert_eq!(output.contains("Begin taxa;"), compat != Compat::Beastx);
        assert_eq!(sophy_io::newick::parse(&output).unwrap()[0].nodes.len(), 5);
    }
}

#[test]
fn x_cli_invalid_default_fraction_and_explicit_joint_level() {
    let d = TempDir::new().unwrap();
    let text = (0..50)
        .map(|i| format!("((A:1,B:1)[&loc={{{i}.3,{}.1}}]:3,C:4);\n", (i * 13) % 7))
        .collect::<String>();
    let mut r = fixture(&d, &text, Compat::Beastx);
    let omitted = row(&r, &["A", "B"]);
    assert!(omitted["attributes"]["loc_80%HPD_modality"].is_null());
    assert!(omitted["attributes"]["loc1_95%_HPD"].is_null());
    r.options.insert("hpd2d".into(), "0.8".into());
    let joint = row(&r, &["A", "B"]);
    assert!(joint["attributes"]["loc_80%HPD_modality"].is_number());
    r.options.remove("hpd2d");
    r.options.insert("no-hpd2d".into(), "true".into());
    let marginal = row(&r, &["A", "B"]);
    assert!(marginal["attributes"]["loc1_95%_HPD"].is_array());
}

#[test]
fn credibility_reports_strict_x_thresholds_and_exact_full_support() {
    let d = TempDir::new().unwrap();
    let mut r = fixture(
        &d,
        include_str!("../../../tests/fixtures/inputs/all.trees"),
        Compat::Beastx,
    );
    r.options.insert("topology".into(), "mrhipstr".into());
    let path = d.path().join("overview.json");
    output(&mut r, "tree-summary", &path);
    run(&r);
    let data: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let p = &data["target_credibility"];
    assert_eq!(p["minimum"], 0.6);
    assert_eq!(p["median"], 0.6);
    assert_eq!(p["equal_one"], 1);
    assert_eq!(
        p["strictly_above"],
        json!({"1.0":0,"0.99":1,"0.95":1,"0.5":3})
    );
    assert!((data["score"].as_f64().unwrap() - 2. * 0.6f64.ln()).abs() < 1e-12);
}

#[test]
fn cancellation_while_writing_native_topology_and_partition_cleanup() {
    struct Interrupt<'a>(&'a Context);
    impl std::io::Write for Interrupt<'_> {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.0.cancel();
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let mut r = fixture(&d, "((A:1,B:1):1,C:2);((B:2,A:2):2,C:4);", Compat::Sophy);
    r.format = Format::Native;
    r.temp_dir = temp.path().to_owned();
    r.options.insert("fixed-topology".into(), "true".into());
    r.options.insert("low-memory".into(), "true".into());
    let ctx = Context::default();
    let err = sophy_tree::run(&r, &ctx, &mut Interrupt(&ctx)).unwrap_err();
    assert!(format!("{err:#}").contains("cancelled"));
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    let path = d.path().join("partition.json");
    output(&mut r, "tree-summary", &path);
    let _ = run(&r);
    let summary: Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert_eq!(summary["selection_peak_bytes"], 0);
    assert_eq!(summary["partition_cleanup"], "removed");
    assert_eq!(summary["temp_peak_bytes"], summary["reduction_peak_bytes"]);
    assert!(summary["temp_peak_bytes"].as_u64().unwrap() > 0);
}

#[test]
fn external_selection_reports_minimum_disk_before_consuming_a_whole_posterior() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let mut r = fixture(&d, &"((A:1,B:1):1,C:2);".repeat(100), Compat::Sophy);
    r.temp_dir = temp.path().to_owned();
    r.temp_limit = 128;
    r.options.insert("external".into(), "true".into());
    let mut result = vec![];
    let err = sophy_tree::run(&r, &Context::default(), &mut result).unwrap_err();
    let diagnostic = format!("{err:#}");
    assert!(
        diagnostic.contains("at least 4000 bytes") && diagnostic.contains("--temp-limit"),
        "{diagnostic}"
    );
    assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    assert!(result.is_empty());
}

#[test]
fn large_vectors_are_partitioned_without_overcharging_sparse_nodes() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    let vector = format!("[&v={{{}}}]", vec!["0.125"; 256].join(","));
    for sparse in [true, false] {
        let x = if sparse { "" } else { &vector };
        let data = format!("((A{vector}:1,B{x}:1){x}:1,(C{x}:1,D{x}:1){x}:1){x};").repeat(100);
        let mut r = fixture(&d, &data, Compat::Sophy);
        r.temp_dir = temp.path().to_owned();
        r.format = Format::Native;
        r.options.insert("fixed-topology".into(), "true".into());
        let expected = run(&r);
        let summary = d.path().join(format!("wide-{sparse}.json"));
        output(&mut r, "tree-summary", &summary);
        r.memory_limit = 1 << 20;
        assert_eq!(run(&r), expected);
        let meta: Value = serde_json::from_slice(&std::fs::read(summary).unwrap()).unwrap();
        assert_eq!(meta["batches"].as_u64().unwrap() > 1, !sparse);
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}

#[test]
fn late_vector_width_and_duplicate_attributes_reject_with_original_record() {
    let d = TempDir::new().unwrap();
    let temp = TempDir::new().unwrap();
    for (attr, reason) in [
        (
            format!("[&v={{{}}}]", vec!["0.25"; 1024].join(",")),
            "trait reduction needs",
        ),
        ("[&v=1.0][&v=2.0]".to_owned(), "duplicate metadata key"),
        ("[&x=1,v=2,v=3]".to_owned(), "duplicate metadata key"),
    ] {
        let data = format!(
            "((A:1,B:1):1,C:2);((A{attr}:1,B:1):1,C:2);{}",
            "((A:1,B:1):1,C:2);".repeat(98)
        );
        let mut r = fixture(&d, &data, Compat::Sophy);
        r.temp_dir = temp.path().to_owned();
        r.memory_limit = 1 << 20;
        r.options.insert("fixed-topology".into(), "true".into());
        for low in ["true", "false"] {
            r.options.insert("low-memory".into(), low.into());
            let mut result = vec![];
            let err = sophy_tree::run(&r, &Context::default(), &mut result).unwrap_err();
            let message = format!("{err:#}");
            assert!(
                message.contains(reason) && message.contains("chain 1, tree 2"),
                "{message}"
            );
            assert!(result.is_empty());
            assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
        }
    }
}

#[test]
fn external_provider_registry_preserves_builtins_and_rejects_aliases() {
    let d = TempDir::new().unwrap();
    let mut r = fixture(&d, "((A:1,B:1):1,C:2);", Compat::Beast2);
    r.options.insert("services".into(), "true".into());
    let original: Vec<Value> = serde_json::from_str(&run(&r)).unwrap();
    assert_eq!(original.len(), 7);
    r.options.insert("include-plugins".into(), "true".into());
    let all: Vec<Value> = serde_json::from_str(&run(&r)).unwrap();
    assert_eq!(&all[..7], &original);
    assert_eq!(all.len(), 12);
    let file = d.path().join("ccd.xml");
    std::fs::write(
        &file,
        r#"<package name="CCD" version="1.1.0">
      <service type="beastfx.app.treeannotator.services.TopologySettingService">
        <provider classname="ccd.tools.CCD0PointEstimate"/>
        <provider classname="ccd.tools.CCD1PointEstimate"/>
      </service>
      <service type="beastfx.app.treeannotator.services.NodeHeightSettingService">
        <provider classname="ccd.tools.CCD2PointEstimate"/>
      </service></package>"#,
    )
    .unwrap();
    output(&mut r, "version-file", &file);
    let selected: Vec<Value> = serde_json::from_str(&run(&r)).unwrap();
    assert_eq!(selected, all[7..9]);
    r.options.remove("version-file");
    r.options.remove("services");
    assert!(sophy_tree::run(&r, &Context::default(), &mut Vec::new()).is_err());
    r.options.remove("include-plugins");
    for (row, description) in all[7..].iter().zip([
        "MAP (CCD0)",
        "MAP (CCD1)",
        "MAP (CCD2)",
        "MAP (Approximate CCD0)",
        "HIPSTR (CCD0 without expansion)",
    ]) {
        assert_eq!(row[0], "external-unavailable");
        for method in [
            row[1].as_str().unwrap(),
            row[2].as_str().unwrap(),
            description,
        ] {
            r.options.insert("topology".into(), method.into());
            let mut out = vec![];
            let err = sophy_tree::run(&r, &Context::default(), &mut out).unwrap_err();
            assert!(format!("{err:#}").contains("registered but unavailable"));
            assert!(out.is_empty());
        }
    }
    r.compat = Compat::Beastx;
    r.options.insert("topology".into(), "HIPSTR".into());
    assert!(run(&r).contains("posterior"));
}
