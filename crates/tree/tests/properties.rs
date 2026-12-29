//! Independent exhaustive clade and MRCA oracle for four-taxon posterior
//! samples. The leaf names, topology indices and heights here are generated
//! before any reader or summary code is called.
use serde_json::Value;
use sophy_model::{Action, Burnin, Context, Request};

#[test]
fn one_thousand_permuted_chain_selections() {
    let mut state = 0x1200_3427_e92f_7131u64;
    let mut pick = |n: usize| {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 32) as usize) % n
    };
    let d = tempfile::TempDir::new().unwrap();
    let temp = tempfile::TempDir::new().unwrap();
    let inputs = vec![d.path().join("first.trees"), d.path().join("second.trees")];
    let groups = [[[0, 1], [2, 3]], [[0, 2], [1, 3]], [[0, 3], [1, 2]]];
    let labels = ["A", "B", "C", "D"];
    for case in 0..1000 {
        let mut r = Request {
            action: Action::Annotate,
            threads: 1,
            inputs: inputs.clone(),
            thin: 1 + pick(3),
            temp_dir: temp.path().into(),
            ..Default::default()
        };
        let mut samples = vec![];
        for (chain, path) in inputs.iter().enumerate() {
            let n = 3 + pick(11);
            let skip = pick(n);
            r.chain_burnin.insert(chain + 1, Burnin::Samples(skip));
            let mut ids = [1, 2, 3, 4];
            for k in 0..3 {
                ids.swap(k, k + pick(4 - k));
            }
            let mut text = String::from("#NEXUS\nBegin trees;\nTranslate ");
            let mapping = labels
                .iter()
                .enumerate()
                .map(|(j, name)| format!("{} {}", ids[j], name))
                .collect::<Vec<_>>();
            text.push_str(&mapping.join(", "));
            text.push_str(";\n");
            for j in 0..n {
                let topology = pick(3);
                let height = 1 + pick(3);
                let mut pair = groups[topology];
                if pick(2) == 0 {
                    pair.reverse();
                }
                for leaves in &mut pair {
                    if pick(2) == 0 {
                        leaves.reverse();
                    }
                }
                let group = |[a, b]: [usize; 2]| {
                    format!("({}:{height},{}:{height}):{}", ids[a], ids[b], 5 - height)
                };
                text.push_str(&format!(
                    "tree STATE_{} = [&R] ({},{});\n",
                    17 + 7 * j,
                    group(pair[0]),
                    group(pair[1])
                ));
                if j >= skip && (j - skip).is_multiple_of(r.thin) {
                    samples.push((topology, height));
                }
            }
            text.push_str("End;\n");
            std::fs::write(path, text).unwrap();
        }
        let method = ["mcc", "mscc", "majority", "hipstr", "mrhipstr"][case % 5];
        r.options.insert("topology".into(), method.into());
        r.options.insert("heights".into(), "ca".into());
        let mut data = vec![];
        sophy_tree::run(&r, &Context::default(), &mut data).unwrap();
        let rows: Vec<Value> = serde_json::from_slice(&data).unwrap();
        let n = samples.len();
        let count = |t: usize| samples.iter().filter(|(k, _)| *k == t).count();
        let highest = (0..3).map(count).max().unwrap();
        let winner = samples
            .iter()
            .find(|(k, _)| count(*k) == highest)
            .unwrap()
            .0;
        assert_eq!(rows.len(), 1 + 2 * (0..3).filter(|&k| count(k) > 0).count());
        for (k, groups) in groups.iter().enumerate() {
            let observed = count(k);
            if observed == 0 {
                continue;
            }
            let sum = samples
                .iter()
                .filter(|(t, _)| *t == k)
                .map(|s| s.1)
                .sum::<usize>();
            for &[a, b] in groups {
                let names = serde_json::json!([labels[a], labels[b]]);
                let row = rows.iter().find(|x| x["clade"] == names).unwrap();
                assert_eq!(row["count"], observed);
                assert_eq!(row["support"], observed as f64 / n as f64);
                assert_eq!(row["mean"], sum as f64 / observed as f64);
                assert_eq!(row["ca"], (sum + 5 * (n - observed)) as f64 / n as f64);
                if matches!(method, "mcc" | "mscc") {
                    assert_eq!(row["on_target"], k == winner);
                }
                if method == "majority" {
                    assert_eq!(row["on_target"], observed * 2 > n);
                }
            }
        }
        r.options.insert("low-memory".into(), "true".into());
        let mut low = vec![];
        sophy_tree::run(&r, &Context::default(), &mut low).unwrap();
        assert_eq!(low, data, "partitioned draw difference in case {case}");
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }
}
