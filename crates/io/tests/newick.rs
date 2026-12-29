use anyhow::Result;
use sophy_io::newick::{Decoder, Tree, parse};
use sophy_model::Context;
use std::path::Path;

const COMPLEX: &str = r#"#NEXUS
# Invocation: a ; b ; don't parse [this
Begin taxa;
dimensions ntax=3;
taxlabels 'A,;B' 'M''N' '3';
End;
Begin trees;
Translate 1 'M''N', 2 '3', 3 'A,;B';
tree STATE_9007199254740993 [&lnP=1] = [&R] (1:[&mutations={X1,0,X2,3}]0.0,(2:2,3:2)[&v={{1,2},{3,4}},note="a];b",nested=[q]]:1)[&root="值"]:0;
End; Begin trees; Translate 1 '3', 3 'M''N', 2 'A,;B'; tree STATE_9007199254740994 = (3:0,(1:2,2:2):1); End;"#;
fn names(t: &Tree) -> Vec<&str> {
    t.nodes
        .iter()
        .filter(|n| n.children.is_empty())
        .map(|n| n.label.as_str())
        .collect()
}
#[test]
fn all_chunk_boundaries() -> Result<()> {
    for step in 1..=COMPLEX.len() {
        let mut d = Decoder::default();
        let mut observed = 0;
        for part in COMPLEX.as_bytes().chunks(step) {
            d.push(part, |tree| {
                assert_eq!(tree.state, 9007199254740993 + observed);
                assert_eq!(names(&tree), ["M'N", "3", "A,;B"]);
                if observed == 0 {
                    assert_eq!(tree.nodes[0].edge_attrs, ["[&mutations={X1,0,X2,3}]"]);
                    assert!(tree.nodes[0].node_attrs.is_empty());
                    assert_eq!(
                        tree.nodes[3].node_attrs,
                        [r#"[&v={{1,2},{3,4}},note="a];b",nested=[q]]"#]
                    );
                    assert_eq!(tree.nodes[4].node_attrs, ["[&root=\"值\"]"]);
                }
                observed += 1;
                Ok(())
            })?;
        }
        d.finish()?;
        assert_eq!(observed, 2);
    }
    Ok(())
}
#[test]
fn nexus_magic_and_bom_are_tokens_across_chunk_boundaries() -> Result<()> {
    for start in [
        "#NEXUS ",
        "#nExUs[pre;amble]",
        "#NEXUS;",
        "\u{feff}#nexus\t",
        "\u{feff}# Invocation: don't parse me; [[[ \r\n#NEXUS ",
        "#NEXUS-extra ignore this ; [\n#nexus\r\n",
    ] {
        let input = format!(
            "{start}Begin trees;Translate 1 A, +1 B, 01 C;tree * STATE_7 = [&R] (+1:0,01:1,1:2);End;"
        );
        for size in 1..=input.len() {
            let mut decoder = Decoder::default();
            for chunk in input.as_bytes().chunks(size) {
                decoder.push(chunk, |tree| {
                    assert_eq!(tree.state, 7);
                    assert_eq!(names(&tree), ["B", "C", "A"]);
                    Ok(())
                })?;
            }
            decoder.finish()?;
            assert_eq!(decoder.count(), 1);
            assert_eq!(decoder.offset(), input.len() as u64);
        }
    }
    Ok(())
}
#[test]
fn same_translated_shards() -> Result<()> {
    let p = Path::new("../../tests/fixtures/inputs");
    let ctx = Context::default();
    let mut a = vec![];
    let mut b = vec![];
    for (paths, result) in [
        (&["all.trees"][..], &mut a),
        (&["part1.trees", "part2.trees"], &mut b),
    ] {
        for file in paths {
            let mut states = vec![];
            let count = sophy_io::newick::scan(&p.join(file), &ctx, |_, s| {
                states.push(s);
                Ok(())
            })?;
            let actual = sophy_io::newick::visit(&p.join(file), &ctx, |i, t| {
                assert_eq!(t.state, states[i]);
                result.push(format!("{t:?}"));
                Ok(())
            })?;
            assert_eq!(count, actual);
        }
    }
    assert_eq!(a, b);
    assert_eq!(a.len(), 5);
    Ok(())
}
#[test]
fn invalid_input() {
    for s in [
        "",
        "([&U]a,b);",
        "[&U](A,B);",
        "[ &u ] tree x=(A,B);",
        "tree [&U] x=(A,B);",
        "tree * [ &U ] x=(A,B);",
        "tree x [ &u ] = [&R](A,B);",
        "tree x = [&R] [ &u ] (A,B);",
        "utree x=(1,2);",
        "(A,A);",
        "(A,B);(A,C);",
        "(A,B);(A);",
        "((A,B);",
        "(A,B)",
        "(A,B);tail",
        "(A,B):;",
        "(A,,B);",
        "(A[&x={1],B);",
        "(A:NaN,B);",
        "(A:1e,B);",
        "(A,B,);",
        "(A,B));",
        "#NEXUS\nBegin trees; tree STATE_1=(A,B);",
        "Begin trees;Translate 1 A, 2 A; tree t=(1,2);End;",
    ] {
        assert!(parse(s).is_err(), "{s}");
    }
}
#[test]
fn deep_comb() -> Result<()> {
    use std::fmt::Write;
    const N: usize = 100_000;
    let mut s = "(".repeat(N - 1);
    s.push_str("0:1");
    for i in 1..N {
        write!(&mut s, ",{i}:1)")?;
    }
    s.push(';');
    let t = parse(&s)?.pop().unwrap();
    assert_eq!(t.nodes.len(), 2 * N - 1);
    for (i, n) in t.nodes.iter().enumerate() {
        assert!(n.children.iter().all(|j| *j < i));
    }
    Ok(())
}

#[test]
fn ordered_parallel() -> Result<()> {
    use sophy_io::newick::{visit_parallel, visit_topologies};
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("t");
    for input in [COMPLEX, "('A',B,C);(C,(B,A));(B,C,A);"] {
        std::fs::write(&p, input)?;
        let expected = parse(input)?;
        for threads in [1, 2, 4] {
            let n = visit_parallel(&p, &Context::default(), threads, 1 << 20, |i, t| {
                assert_eq!(format!("{t:?}"), format!("{:?}", expected[i]));
                Ok(())
            })?;
            assert_eq!(n, expected.len());
            visit_topologies(&p, &Context::default(), threads, 1 << 20, |i, t| {
                assert_eq!(names(&t), names(&expected[i]));
                for (node, reference) in t.nodes.iter().zip(&expected[i].nodes) {
                    assert_eq!(node.length, reference.length);
                    assert_eq!(node.children, reference.children);
                    assert!(node.node_attrs.is_empty() && node.edge_attrs.is_empty());
                }
                Ok(())
            })?;
        }
        assert!(visit_parallel(&p, &Context::default(), 2, 10, |_, _| Ok(())).is_err());
    }
    Ok(())
}

#[test]
fn explicit_state_required_for_joins() -> Result<()> {
    use sophy_io::newick::visit_identified;
    let d = tempfile::tempdir()?;
    let p = d.path().join("tree");
    for s in ["(A,B);", "tree t=(A,B);"] {
        std::fs::write(&p, s)?;
        assert_eq!(parse(s)?[0].state, 0);
        assert!(visit_identified(&p, &Context::default(), |_, _| Ok(())).is_err());
        assert!(
            Decoder::default()
                .push_identified(s.as_bytes(), |_| Ok(()))
                .is_err()
        );
    }
    std::fs::write(&p, "tree STATE_0=(A,B); tree 1=(B,A);")?;
    assert_eq!(
        visit_identified(&p, &Context::default(), |i, t| {
            assert_eq!(i as i128, t.state);
            Ok(())
        })?,
        2
    );
    Ok(())
}

#[test]
fn logical_seek_retains_translation_and_stops_early() -> Result<()> {
    use sophy_io::newick::read_at;
    let d = tempfile::tempdir()?;
    let p = d.path().join("records");
    std::fs::write(&p, format!("{COMPLEX} ]broken"))?;
    let expected = parse(COMPLEX)?;
    for (i, t) in expected.iter().enumerate() {
        let next = read_at(&p, &Context::default(), i, 65536)?;
        assert_eq!(format!("{t:?}"), format!("{next:?}"));
    }
    assert!(read_at(&p, &Context::default(), 0, 8).is_err());
    std::fs::write(&p, COMPLEX)?;
    assert!(read_at(&p, &Context::default(), 2, 65536).is_err());
    Ok(())
}

#[test]
fn snapshot_distinguishes_open_block_from_partial_record() -> anyhow::Result<()> {
    let start = "#NEXUS\nBegin trees; tree STATE_0=(A:0,B:1);\n";
    for (tail, expected) in [
        ("", Some(true)),
        ("End;", Some(false)),
        ("tree STATE_1=(A:", None),
        ("[&unclosed", None),
        ("'partial", None),
    ] {
        let mut decoder = sophy_io::newick::Decoder::default();
        decoder.push(format!("{start}{tail}").as_bytes(), |_| Ok(()))?;
        assert_eq!(decoder.finish_snapshot().ok(), expected);
        assert_eq!(decoder.finish().is_ok(), expected == Some(false));
    }
    Ok(())
}

#[test]
fn borrowed_visitor_matches_owned_postorder() -> anyhow::Result<()> {
    use sophy_io::newick;
    let dir = tempfile::tempdir()?;
    for (index,text) in [
        "#NEXUS\nBegin trees;Translate 1 'A;B', 2 C;tree STATE_12=[&R] (1[&a=1]:[&e=1]0,2:0.1)'N''Q'[&root=1];tree STATE_18=(2:1,1:2)R;End;",
        "[&z=0](a:1,b:2); [pre](b:2, [mid]a:1)[post]:0[edge];",
    ].iter().enumerate(){
        let path=dir.path().join(index.to_string());
        std::fs::write(&path,text)?;
        let owned=newick::parse(text)?;
        for threads in [1,3] {
            for attrs in [false,true] {
                let count=newick::visit_packed(&path,&Default::default(),threads,1<<20,attrs,|i,t| {
                    assert_eq!(t.state,owned[i].state);
                    assert_eq!(t.nodes.len(),owned[i].nodes.len());
                    for (j,node) in owned[i].nodes.iter().enumerate(){
                        assert_eq!(t.nodes[j].length,node.length);
                        assert_eq!(t.children(j),node.children);
                        if attrs || node.children.is_empty(){assert_eq!(t.label(j),node.label)} else {assert!(t.label(j).is_empty())}
                        if attrs {
                            assert!(t.node_attrs(j).eq(node.node_attrs.iter()));
                            assert!(t.edge_attrs(j).eq(node.edge_attrs.iter()));
                        } else {
                            assert_eq!(t.node_attrs(j).len()+t.edge_attrs(j).len(),0);
                        }
                    }
                    Ok(())
                })?;
                assert_eq!(count,owned.len());
            }
        }
    }
    Ok(())
}

#[test]
fn recycled_jobs_keep_namespace_attributes_and_call_order() -> anyhow::Result<()> {
    use sophy_io::newick;
    use std::cell::Cell;
    use std::rc::Rc;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("several.trees");
    let mut text = String::from("#NEXUS\n");
    for block in 0..7 {
        let dictionary = if block % 2 == 0 {
            "1 'A; tip',2 B,3 C"
        } else {
            "1 C,2 B,3 'A; tip'"
        };
        text.push_str(&format!("Begin trees; Translate {dictionary};\n"));
        for i in 0..19 {
            let state = block * 19 + i;
            text.push_str(&format!("tree STATE_{state} = [&R][pre{state}]([c]([lead]1[&r={i}]:[&mutations={{a,0}}]1e-3[post],2:0)'N''Q'[n]:2,[tip]3:1)[&root={{1,2}}];\n"));
        }
        text.push_str("End;\n");
    }
    std::fs::write(&path, &text)?;
    let expected = newick::parse(&text)?;
    for (threads, limit) in [
        (1, 1 << 20),
        (2, 1 << 20),
        (4, 8192),
        (6, 1 << 20),
        (3, 2048),
    ] {
        for include in [true, false] {
            let position = Rc::new(Cell::new(0));
            let count = newick::visit_packed(
                &path,
                &Default::default(),
                threads,
                limit,
                include,
                |i, t| {
                    assert_eq!(i, position.get());
                    position.set(i + 1);
                    let owned = &expected[i];
                    assert_eq!(t.state, owned.state);
                    assert_eq!(t.nodes.len(), owned.nodes.len());
                    for (j, n) in owned.nodes.iter().enumerate() {
                        assert_eq!(n.length, t.nodes[j].length);
                        assert_eq!(n.children, t.children(j));
                        if include || n.children.is_empty() {
                            assert_eq!(n.label, t.label(j));
                        } else {
                            assert_eq!("", t.label(j));
                        }
                        let a = t.node_attrs(j);
                        let b = t.edge_attrs(j);
                        if include {
                            assert_eq!(a.clone().len(), n.node_attrs.len());
                            assert_eq!(b.clone().len(), n.edge_attrs.len());
                            assert!(a.eq(n.node_attrs.iter()));
                            assert!(b.eq(n.edge_attrs.iter()));
                        } else {
                            assert_eq!(a.len() + b.len(), 0);
                        }
                    }
                    Ok(())
                },
            )?;
            assert_eq!(position.get(), expected.len());
            assert_eq!(count, expected.len());
        }
    }
    Ok(())
}

#[test]
fn packed_workers_stop_in_order_and_join_on_error() -> anyhow::Result<()> {
    use sophy_io::newick;
    use sophy_model::Context;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("cancel.trees");
    std::fs::write(&path, "(a,b);".repeat(500))?;
    for threads in [1, 4] {
        for cancel in [false, true] {
            let c = Context::default();
            let mut calls = 0;
            let e = newick::visit_packed(&path, &c, threads, 1 << 20, true, |i, _| {
                assert_eq!(i, calls);
                calls += 1;
                if i == 5 {
                    if cancel {
                        c.cancel()
                    } else {
                        anyhow::bail!("callback stopped")
                    }
                }
                Ok(())
            })
            .unwrap_err();
            assert!(format!("{e:#}").contains(if cancel {
                "cancelled"
            } else {
                "callback stopped"
            }));
            assert_eq!(calls, 6);
        }
        let mut called = false;
        assert!(
            newick::visit_packed(&path, &Default::default(), threads, 16, true, |_, _| {
                called = true;
                Ok(())
            })
            .is_err()
        );
        assert!(!called);
    }
    std::fs::write(
        &path,
        "#NEXUS\nBegin trees;Translate 1 A,2 B;tree STATE_0=(1,1);tree STATE_bad=(1,2);End;",
    )?;
    let e = newick::visit_packed(&path, &Default::default(), 4, 1 << 20, true, |_, _| Ok(()))
        .unwrap_err();
    assert!(format!("{e:#}").contains("duplicate leaf"));
    Ok(())
}

#[test]
fn metadata_states_validate_records_without_assigning_anonymous_numbers() -> Result<()> {
    let mut decoder = Decoder::default();
    let mut states = Vec::new();
    for chunk in COMPLEX.as_bytes().chunks(3) {
        decoder.push_states(chunk, |state| {
            states.push(state);
            Ok(())
        })?;
    }
    decoder.finish()?;
    assert_eq!(states, [Some(9007199254740993), Some(9007199254740994)]);
    let mut anonymous = Decoder::default();
    anonymous.push_states(b"(a:1,b:1);", |state| {
        assert!(state.is_none());
        Ok(())
    })?;
    assert!(anonymous.push_states(b"(b:1,b:1);", |_| Ok(())).is_err());
    Ok(())
}
