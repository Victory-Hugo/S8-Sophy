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
