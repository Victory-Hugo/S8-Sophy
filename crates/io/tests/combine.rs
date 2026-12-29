use anyhow::Result;
use sophy_io::{LogDecoder, load, newick, run};
use sophy_model::{Action, Burnin, Compat, Context, InputFormat, Request, atomic};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::tempdir;
fn req(input: &[&Path]) -> Request {
    Request {
        action: Action::Combine,
        inputs: input.iter().map(|p| p.to_path_buf()).collect(),
        burnin: Some(Burnin::Samples(0)),
        ..Request::default()
    }
}
fn with(mut r: Request, pairs: &[(&str, &str)]) -> Request {
    for (k, v) in pairs {
        r.options.insert((*k).into(), (*v).into());
    }
    r
}
fn execute(r: &Request) -> Result<String> {
    let mut out = vec![];
    run(r, &Context::default(), &mut out)?;
    Ok(String::from_utf8(out)?)
}
fn fixture(name: &str) -> PathBuf {
    Path::new("../../tests/fixtures/inputs").join(name)
}
fn table(s: &str) -> Vec<Vec<&str>> {
    s.lines().map(|line| line.split('\t').collect()).collect()
}
#[test]
fn all_burn_rows() -> Result<()> {
    let rows = fs::read_to_string(fixture("../expected-burnin.tsv"))?;
    let mut n = 0;
    for cols in table(&rows).iter().skip(1) {
        let mut r = req(&[&fixture(cols[0])]);
        r.compat = if cols[1] == "X" {
            Compat::Beastx
        } else {
            Compat::Beast2
        };
        r.burnin = Some(Burnin::Percent(cols[2].parse()?));
        let text = execute(&r)?;
        let t = table(&text);
        let count: usize = cols[5].parse()?;
        let skip: usize = cols[4].parse()?;
        assert_eq!(t.len() - 1, count);
        for (i, row) in t.iter().skip(1).enumerate() {
            assert_eq!(row[0].parse::<usize>()?, i * 1000);
            assert_eq!(sophy_io::parse_state(row[1])?, (skip + i) as i128);
        }
        let preview = execute(&with(r, &[("preview", "true")]))?;
        let v: serde_json::Value = serde_json::from_str(&preview)?;
        let chain = &v["chains"][0];
        for (key, expected) in [
            ("input", 3),
            ("burned", 4),
            ("retained", 5),
            ("first_state", 6),
        ] {
            assert_eq!(chain[key], cols[expected].parse::<u64>()?);
        }
        n += 1;
    }
    assert_eq!(n, 6);
    Ok(())
}
#[test]
fn per_chain_and_map() -> Result<()> {
    for (profile, retained, removed) in [(Compat::Beastx, 103, 2), (Compat::Beast2, 104, 1)] {
        let dir = tempdir()?;
        let map = dir.path().join("mapping.tsv");
        let mut r = req(&[&fixture("burn15.log"), &fixture("burn100.log")]);
        r.compat = profile;
        r.burnin = Some(Burnin::Percent(10));
        let text = execute(&with(
            r,
            &[("mapping", map.to_str().unwrap()), ("renumber", "true")],
        ))?;
        let data = table(&text);
        let meta = fs::read_to_string(map)?;
        let provenance = table(&meta);
        assert_eq!(data.len(), retained + 1);
        assert_eq!(data.len(), provenance.len());
        for (i, (row, line)) in data.iter().zip(&provenance).skip(1).enumerate() {
            let chain = if i < 15 - removed { 1 } else { 2 };
            let index = if chain == 1 {
                i + removed
            } else {
                i - (15 - removed) + 10
            };
            assert_eq!(row[0], i.to_string());
            assert_eq!(row[1], format!("{index}.0"));
            assert_eq!(line[1], chain.to_string());
            assert_eq!(line[2], index.to_string());
            assert_eq!(line[3], (index * 1000).to_string());
        }
    }
    Ok(())
}
#[test]
fn translated_tree_roundtrip() -> Result<()> {
    let full = fs::read_to_string(fixture("all.trees"))?;
    let baseline = newick::parse(&full)?;
    let mut r = req(&[&fixture("part1.trees"), &fixture("part2.trees")]);
    for compat in [Compat::Sophy, Compat::Beastx, Compat::Beast2] {
        r.compat = compat;
        let out = execute(&r)?;
        let trees = newick::parse(&out)?;
        assert_eq!(format!("{trees:?}"), format!("{baseline:?}"));
    }
    Ok(())
}
#[test]
fn lossless_gzip_and_tree_edits() -> Result<()> {
    let dir = tempdir()?;
    let raw = "\u{feff}#NEXUS\r\nBegin trees; Translate 1 'A ; B', 2 'C''D';\r\ntree STATE_2 [&lnP=4] = [&R] (1[&n=2]:[&mutations={X,0}]1.250E-2,2:0)[&q={{1,2},{3,4}}];End;";
    let path = dir.path().join("spec.gz");
    atomic(&path, |w| Ok(w.write_all(raw.as_bytes())?))?;
    let r = req(&[&path]);
    assert_eq!(execute(&with(r.clone(), &[("lossless", "true")]))?, raw);
    let out = execute(&with(r.clone(), &[("renumber", "true"), ("scale", "2")]))?;
    assert!(out.contains("tree STATE_0 [&lnP=4]"));
    let t = newick::parse(&out)?.pop().unwrap();
    assert_eq!(t.nodes[0].label, "A ; B");
    assert_eq!(t.nodes[1].label, "C'D");
    assert_eq!(t.nodes[0].length, 0.025);
    assert_eq!(t.nodes[0].node_attrs, ["[&n=2]"]);
    assert_eq!(t.nodes[0].edge_attrs, ["[&mutations={X,0}]"]);
    let mut x = r.clone();
    x.compat = Compat::Beastx;
    let out = execute(&with(x.clone(), &[("scale", "2")]))?;
    assert!(out.contains("1.250E-2"));
    let stripped = execute(&with(x, &[("strip", "true")]))?;
    assert!(
        stripped.contains("[&lnP=4]")
            && !stripped.contains("mutations")
            && !stripped.contains("[&n")
    );
    assert_eq!(newick::parse(&stripped)?[0].nodes[0].length, 0.0125);
    let naked = dir.path().join("raw.nwk");
    fs::write(&naked, "[&R] ('A,one':1,'B two':0);('B two':1,'A,one':2);")?;
    let output = execute(&req(&[&naked]))?;
    assert_eq!(newick::parse(&output)?.len(), 2);
    Ok(())
}
#[test]
fn log_layout_and_exact_spelling() -> Result<()> {
    let dir = tempdir()?;
    let a = dir.path().join("left");
    let b = dir.path().join("right");
    let text = "\u{feff}# source\r\nstate\tx\tlabel\ty\tz\tbool\r\n9007199254740993\t1.234567890123456789E-2\t\"A B\"\t\t2020-02-29\ttrue\r\n9007199254740995\t2.0\tsecond\tNA\t2023-12-01\tfalse";
    fs::write(&a, text)?;
    fs::write(
        &b,
        "Sample,bool,label,x,z,y\n100,true,\"third, label\",1.10,2020-01-01,0\n102,false,other,1.12,2020-01-02,2",
    )?;
    assert_eq!(execute(&with(req(&[&a]), &[("lossless", "true")]))?, text);
    let r = with(req(&[&a, &b]), &[("renumber", "true"), ("decimal", "true")]);
    let output = execute(&r)?;
    let path = dir.path().join("out.gz");
    atomic(&path, |w| Ok(w.write_all(output.as_bytes())?))?;
    let t = load(&path, &Context::default())?;
    assert_eq!(t.rows.len(), 4);
    assert_eq!(
        t.rows[0].values,
        [
            "0",
            "0.01234567890123456789",
            "A B",
            "",
            "2020-02-29",
            "true"
        ]
    );
    assert_eq!(
        t.rows[2].values,
        ["2", "1.10", "third, label", "0", "2020-01-01", "true"]
    );
    Ok(())
}
#[test]
fn column_units_follow_projection_and_reordered_inputs() -> Result<()> {
    let dir = tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let c = dir.path().join("reread");
    fs::write(
        &a,
        "# source A\n# units\tsteps\tyears\tper-year\nstate\tx\ty\n0\t1\t2\n1\t2\t3\n",
    )?;
    fs::write(
        &b,
        "# source B\n# units\tsteps\tper-year\tyears\nSample\ty\tx\n0\t4\t5\n1\t6\t7\n",
    )?;
    let mut r = with(req(&[&a, &b]), &[("renumber", "true")]);
    for selected in [vec![], vec!["y"], vec!["y", "x"]] {
        r.columns = selected.iter().copied().map(str::to_owned).collect();
        let result = execute(&r)?;
        assert_eq!(result.matches("# units").count(), 1);
        assert!(result.contains("# source A") && result.contains("# source B"));
        let header = match selected.len() {
            0 => "# units\tsteps\tyears\tper-year\nstate\tx\ty",
            1 => "# units\tsteps\tper-year\nstate\ty",
            _ => "# units\tsteps\tper-year\tyears\nstate\ty\tx",
        };
        assert!(result.contains(header), "{result}");
        fs::write(&c, &result)?;
        assert_eq!(execute(&req(&[&c]))?, result);
    }
    for metadata in [
        "",
        "# units\tsteps\tyears\tper-year\n",
        "# units\tsteps\tdays\tyears\n",
        "# units\tsteps\tper-year\tyears\textra\n",
        "# units\tsteps\t\tyears\n",
        "# units: years\n# units: days\n",
    ] {
        fs::write(&b, format!("{metadata}Sample\ty\tx\n0\t4\t5\n1\t6\t7\n"))?;
        assert!(execute(&r).is_err(), "{metadata:?}");
    }
    for (p, sep) in [(&a, ": "), (&b, "=")] {
        fs::write(
            p,
            format!("# units{sep}years\nstate\tx\ty\n0\t1\t2\n1\t2\t3\n"),
        )?;
    }
    let result = execute(&r)?;
    assert!(result.starts_with("# units: years\nstate\ty\tx\n"));
    assert_eq!(result.matches("units").count(), 1);
    Ok(())
}
#[test]
fn preview_maps_output_positions_back_to_original_columns_and_taxa() -> Result<()> {
    use serde_json::{Value, json};
    use sophy_model::Format;
    let dir = tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let base = with(req(&[&a, &b]), &[("preview", "true"), ("renumber", "true")]);
    fs::write(
        &a,
        "state\tnumMuts\tlikelihood_really_logG\tage(root)\tother\n0\t2\t-5\t2020\tX\n",
    )?;
    fs::write(
        &b,
        "state\tother\tage(root)\tnumMuts\tlikelihood_really_logG\n10\tY\t2021\t1\t-4\n",
    )?;
    let mut request = base.clone();
    request.columns = vec!["age(root)".into(), "likelihood_really_logG".into()];
    let preview: Value = serde_json::from_str(&execute(&request)?)?;
    let chains = &preview["chains"];
    for (row, wanted) in [(0, [0, 3, 2]), (1, [0, 2, 4])] {
        assert_eq!(chains[row]["source_width"], 5);
        assert_eq!(chains[row]["width"], 3);
        assert_eq!(chains[row]["order"], json!(wanted));
        assert_eq!(
            chains[row]["delphy_columns"],
            json!(["state", "calendar_year", "log_g"])
        );
    }
    request.format = Format::Tsv;
    let text = execute(&request)?;
    let t = table(&text);
    for row in 0..2 {
        assert_eq!(t[row + 1].len(), t[0].len());
        for field in ["width", "order", "source_width", "delphy_columns"] {
            let index = t[0].iter().position(|&x| x == field).unwrap();
            let value: Value = serde_json::from_str(t[row + 1][index])?;
            assert_eq!(value, chains[row][field]);
        }
    }
    request.options.remove("preview");
    request.format = Format::Native;
    assert_eq!(
        execute(&request)?,
        "state\tage(root)\tlikelihood_really_logG\n0\t2020\t-5\n1\t2021\t-4\n"
    );

    // An asymmetric cycle distinguishes the map from its inverse. The
    // second trees block changes codes, but not source label ordinals.
    fs::write(
        &a,
        "#NEXUS Begin trees;Translate 1 A, 2 B, 3 C;tree STATE_1=(1,(2,3));End;",
    )?;
    fs::write(
        &b,
        "#NEXUS Begin trees;Translate 1 B, 2 C, 3 A;tree STATE_2=(3,(1,2));End;\
         Begin trees;Translate 1 C, 2 A, 3 B;tree STATE_3=(2,(3,1));End;",
    )?;
    let preview: Value = serde_json::from_str(&execute(&base)?)?;
    let chains = &preview["chains"];
    assert_eq!(chains[0]["order"], json!([0, 1, 2]));
    assert_eq!(chains[1]["order"], json!([2, 0, 1]));
    assert_eq!(chains[1]["source_width"], 3);
    assert_eq!(chains[1]["width"], 3);
    assert!(chains[1].get("delphy_columns").is_none());
    let mut request = base;
    request.options.remove("preview");
    let merged = newick::parse(&execute(&request)?)?;
    assert_eq!(merged.len(), 3);
    for tree in merged {
        let leaves: Vec<_> = tree
            .nodes
            .iter()
            .filter(|node| node.children.is_empty())
            .map(|node| node.label.as_str())
            .collect();
        assert_eq!(leaves, ["A", "B", "C"]);
    }
    Ok(())
}

#[test]
fn tabs_inside_quoted_states_are_not_column_separators() -> Result<()> {
    let dir = tempdir()?;
    let input = dir.path().join("in");
    let output = dir.path().join("out");
    fs::write(&input, "state\tp\n\"\t7\"\t1\n\"8\t\"\t2\n")?;
    for renumber in [false, true] {
        let mut r = req(&[&input]);
        if renumber {
            r = with(r, &[("renumber", "true")]);
        }
        fs::write(&output, execute(&r)?)?;
        let t = load(&output, &Context::default())?;
        assert_eq!(t.rows[0].state, if renumber { 0 } else { 7 });
        assert_eq!(t.rows[1].state, if renumber { 1 } else { 8 });
        assert_eq!(t.rows[0].values[1], "1");
        assert_eq!(t.rows[1].values[1], "2");
    }
    Ok(())
}
#[test]
fn profile_specific_stepping_and_scaling() -> Result<()> {
    let dir = tempdir()?;
    let p = dir.path().join("timing");
    let mut source =
        "state\tclock.rate\tskyline.popSize1\ttreeModel.rootHeight\tuntouched\n".to_owned();
    for i in 1..=7 {
        source.push_str(&format!("{}\t1.250E-3\t-4.0\t2.0\t1.23E-4\n", i * 1000));
    }
    fs::write(&p, source)?;
    let mut r = req(&[&p]);
    r.compat = Compat::Beastx;
    let x = execute(&with(r.clone(), &[("scale", "2"), ("decimal", "true")]))?;
    assert_eq!(table(&x)[1], ["0", "0.000625", "-2", "4", "1.23E-4"]);
    for (profile, opts, want) in [
        (Compat::Beastx, vec![("resample", "2000")], 4),
        (Compat::Beast2, vec![("resample", "2000")], 3),
        (Compat::Beast2, vec![("include-every", "2")], 4),
        (
            Compat::Beast2,
            vec![("include-every", "2"), ("renumber", "true")],
            7,
        ),
        (Compat::Beast2, vec![("resample", "1200")], 1),
    ] {
        r.compat = profile;
        assert_eq!(table(&execute(&with(r.clone(), &opts))?).len(), want + 1)
    }
    r.compat = Compat::Beastx;
    r.burnin = None;
    assert_eq!(
        table(&execute(&with(r.clone(), &[("x-burnin-percent", "14.5")]))?).len(),
        7
    );
    assert!(execute(&with(r.clone(), &[("resample", "1200")])).is_err());
    Ok(())
}
#[test]
fn thinned_chains_join_on_the_retained_grid() -> Result<()> {
    let dir = tempdir()?;
    let a = dir.path().join("chain-a");
    let b = dir.path().join("chain-b");
    let out = dir.path().join("out");
    let input = "state\tx\n0\t0\n6\t1\n12\t2\n18\t3\n24\t4\n30\t5\n36\t6\n";
    for path in [&a, &b] {
        fs::write(path, input)?;
    }
    for (profile, thin, options, step, positions) in [
        (Compat::Sophy, 2, vec![], 12, vec![0, 2, 4, 6]),
        (
            Compat::Sophy,
            2,
            vec![("thin-offset", "1")],
            12,
            vec![1, 3, 5],
        ),
        (
            Compat::Sophy,
            1,
            vec![("include-every", "3")],
            18,
            vec![0, 3, 6],
        ),
        (Compat::Sophy, 1, vec![("resample", "9")], 18, vec![0, 3, 6]),
        (
            Compat::Sophy,
            1,
            vec![("resample", "4"), ("resample-start", "2")],
            12,
            vec![1, 3, 5],
        ),
        (Compat::Beastx, 2, vec![], 12, vec![0, 2, 4, 6]),
        (Compat::Beast2, 2, vec![], 12, vec![0, 2, 4, 6]),
    ] {
        let mut r = with(req(&[&a, &b]), &options);
        r.compat = profile;
        r.thin = thin;
        fs::write(&out, execute(&r)?)?;
        let rows = load(&out, &Context::default())?.rows;
        assert_eq!(rows.len(), 2 * positions.len());
        for (i, row) in rows.iter().enumerate() {
            assert_eq!(row.state, i as i128 * step);
            assert_eq!(row.values[1], positions[i % positions.len()].to_string());
        }
    }
    for path in [&a, &b] {
        fs::write(path, format!("state\tx\n0\t0\n{}\t1\n", i128::MAX))?;
    }
    let mut r = req(&[&a, &b]);
    r.thin = 2;
    let error = execute(&r).unwrap_err();
    assert!(format!("{error:#}").contains("retained interval overflow"));
    assert_eq!(
        execute(&with(r, &[("renumber", "true")]))?,
        "state\tx\n0\t0\n1\t0\n"
    );
    Ok(())
}
#[test]
fn invalid_and_no_clobber() -> Result<()> {
    let dir = tempdir()?;
    let p = dir.path().join("bad.log");
    for text in [
        "state\tx\tx\n1\t2\t3\n",
        "state\tx\n0\t2\n2\t3\n2\t4",
        "state\tx\n0\t2\n2\t3\n3\t4",
        "state\tx\n0\t1e-",
        "state x y\n0 1",
    ] {
        fs::write(&p, text)?;
        assert!(execute(&req(&[&p])).is_err(), "{text:?}");
    }
    fs::write(&p, "state\tx\n0\t1\n1\t2\n0\t3\n")?;
    let map = dir.path().join("map");
    let good = with(
        req(&[&p]),
        &[
            ("renumber", "true"),
            ("split-restarts", "true"),
            ("audit", map.to_str().unwrap()),
        ],
    );
    let text = execute(&good)?;
    assert_eq!(table(&text)[3][0], "2");
    assert_eq!(table(&fs::read_to_string(&map)?)[3][5], "2");
    assert!(execute(&good).is_err());
    let link = dir.path().join("hard");
    fs::hard_link(&p, &link)?;
    assert!(execute(&with(req(&[&p]), &[("mapping", link.to_str().unwrap())])).is_err());
    let mut bad = req(&[&p]);
    bad.input_format = InputFormat::Delphy;
    assert!(execute(&bad).is_err());
    Ok(())
}
#[test]
fn particle_and_discovery() -> Result<()> {
    let dir = tempdir()?;
    for i in 0..3 {
        let particle = dir.path().join(format!("particle{i}"));
        fs::create_dir(&particle)?;
        fs::write(
            particle.join("chain.log"),
            format!("state v\n0 {i}\n1 {i}\n"),
        )?;
    }
    let p = with(
        req(&[Path::new("chain.log")]),
        &[
            ("particle-dir", dir.path().to_str().unwrap()),
            ("particles", "3"),
            ("renumber", "true"),
        ],
    );
    let d = with(
        req(&[dir.path()]),
        &[("discover", "true"), ("renumber", "true")],
    );
    let output = execute(&p)?;
    assert_eq!(output, execute(&d)?);
    let mut decoder = LogDecoder::default();
    decoder.push(output.as_bytes(), |_, row| {
        assert_eq!(row.state, row.index as i128);
        assert_eq!(row.values[1], (row.index / 2).to_string());
        Ok(())
    })?;
    assert_eq!(decoder.count(), 6);
    Ok(())
}

#[test]
fn meter_counts_processed_instead_of_retained() -> Result<()> {
    let mut r = req(&[&fixture("burn10005.log"), &fixture("burn15.log")]);
    r.burnin = Some(Burnin::Percent(10));
    r.thin = 2;
    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    let c = Context {
        progress: Some(tx),
        ..Context::default()
    };
    run(&r, &c, &mut std::io::sink())?;
    let events: Vec<_> = rx.try_iter().map(|p| (p.stage, p.done, p.total)).collect();
    assert!(events.contains(&("index records".into(), 8192, None)));
    assert!(events.contains(&("combine records".into(), 8192, Some(10020))));
    assert_eq!(
        events.last(),
        Some(&("combine records".into(), 10020, Some(10020)))
    );
    r.burnin = Some(Burnin::Samples(0));
    run(&r, &c, &mut std::io::sink())?;
    let events: Vec<_> = rx.try_iter().map(|p| (p.stage, p.done, p.total)).collect();
    assert_eq!(events[0], ("combine records".into(), 8192, None));
    assert_eq!(events.len(), 2);
    Ok(())
}

#[test]
fn gui_checkbox_and_cli_renumber_are_distinct() -> Result<()> {
    let mut r = req(&[&fixture("burn15.log")]);
    r.compat = Compat::Beast2;
    let ui = with(
        r.clone(),
        &[("fx-gui-renumber", "true"), ("resample", "2000")],
    );
    let cli = with(r.clone(), &[("renumber", "true"), ("resample", "2000")]);
    assert_eq!(table(&execute(&ui)?)[2][0], "2000");
    assert_eq!(table(&execute(&cli)?)[2][0], "1");
    assert!(execute(&with(cli, &[("fx-gui-renumber", "true")])).is_err());
    Ok(())
}

#[test]
fn fx_particle_count_without_directory_is_ignored() -> Result<()> {
    let mut r = req(&[&fixture("burn15.log")]);
    r.compat = Compat::Beast2;
    let a = execute(&r)?;
    let b = execute(&with(r.clone(), &[("particles", "8")]))?;
    assert_eq!(a, b);
    let summary = execute(&with(r, &[("particles", "8"), ("preview", "true")]))?;
    assert!(summary.contains("ignores the particle count"));
    Ok(())
}

#[test]
fn indexed_trees_match_serial_and_unsafe_rows_never_escape_validation() -> Result<()> {
    use std::io::Write;
    let dir = tempdir()?;
    let paths: Vec<_> = (0..4)
        .map(|i| dir.path().join(format!("{i}.trees")))
        .collect();
    let source = |chain: usize| {
        let translation = if chain == 2 { "1 B,2 A" } else { "1 A,2 B" };
        let mut text = format!("#NEXUS\nBegin trees; Translate {translation};\n");
        for i in 0..70 {
            let label = if chain == 3 { "A" } else { "1" };
            let pad = if chain == 0 && i == 67 {
                // Forces both reader-buffer crossing and a coordinator retry
                // when each index worker receives only a one MiB share.
                "p".repeat((1 << 20) + 32)
            } else {
                format!("c{chain}-{i}")
            };
            text += &format!(
                "[before {i}] tree STATE_{} [&lnP=-{i}] = [&R] ({label}[&info='{pad};x']:0,2:[&mutations={{X,0}}]1e-10)[&a={{{{1}},{{2}}}}];\n",
                i * 1000
            );
        }
        text + "End;\n"
    };
    for (k, p) in paths.iter().enumerate() {
        if k == 1 {
            let mut gz =
                flate2::write::GzEncoder::new(fs::File::create(p)?, flate2::Compression::fast());
            gz.write_all(source(k).as_bytes())?;
            gz.finish()?;
        } else {
            fs::write(p, source(k))?;
        }
    }
    let mut r = with(
        req(&paths.iter().map(PathBuf::as_path).collect::<Vec<_>>()),
        &[("renumber", "true")],
    );
    r.burnin = Some(Burnin::Percent(10));
    r.thin = 2;
    for profile in [Compat::Sophy, Compat::Beast2, Compat::Beastx] {
        r.compat = profile;
        let mut expected = None;
        for (workers, bytes) in [(1, 32 << 20), (4, 64 << 20), (4, 16 << 20)] {
            r.threads = workers;
            r.memory_limit = bytes;
            let map = dir.path().join(format!("m-{profile}-{workers}-{bytes}"));
            r.options
                .insert("audit".into(), map.to_str().unwrap().into());
            let (tx, rx) = std::sync::mpsc::sync_channel(512);
            let context = Context {
                progress: Some(tx),
                ..Default::default()
            };
            let mut bytes = vec![];
            run(&r, &context, &mut bytes)?;
            let events: Vec<_> = rx.try_iter().map(|e| (e.stage, e.done, e.total)).collect();
            for stage in ["index records", "combine records"] {
                let messages: Vec<_> = events.iter().filter(|(name, _, _)| name == stage).collect();
                assert!(messages.windows(2).all(|win| win[0].1 <= win[1].1));
                assert_eq!(messages.last().unwrap().2, Some(280));
            }
            let result = (bytes, fs::read(map)?);
            if let Some(reference) = &expected {
                assert_eq!(&result, reference)
            } else {
                assert_eq!(
                    newick::parse(std::str::from_utf8(&result.0)?)?.len(),
                    4 * 32
                );
                expected = Some(result)
            }
        }
    }
    r.options.remove("audit");
    r.memory_limit = 64 << 20;
    let broken = source(0).replacen("2:[&mutations", "1:[&mutations", 1);
    fs::write(&paths[0], broken)?;
    for workers in [1, 4] {
        r.threads = workers;
        let error = execute(&r).unwrap_err();
        assert!(format!("{error:#}").contains("duplicate leaf"));
    }
    Ok(())
}

#[test]
fn validated_index_checks_file_identity_before_second_pass() -> Result<()> {
    struct ReplaceOnWrite(PathBuf);
    impl std::io::Write for ReplaceOnWrite {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            if !self.0.as_os_str().is_empty() {
                fs::write(&self.0, b"changed")?;
                self.0.clear();
            }
            Ok(data.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let dir = tempdir()?;
    let a = dir.path().join("a");
    let b = dir.path().join("b");
    let data = "#NEXUS\nBegin trees; Translate 1 A,2 B;tree STATE_0=(1:0,2:1);End;";
    fs::write(&a, data)?;
    fs::write(&b, data)?;
    let mut request = req(&[&a, &b]);
    request.threads = 2;
    request.burnin = Some(Burnin::Percent(10));
    let error = run(&request, &Context::default(), &mut ReplaceOnWrite(b)).unwrap_err();
    assert!(format!("{error:#}").contains("changed between passes"));
    Ok(())
}

#[test]
fn trailing_log_tabs_never_create_a_phantom_column_or_erase_missing_data() -> Result<()> {
    let dir = tempdir()?;
    for state in ["state", "Sample"] {
        let a = dir.path().join("delphy.log");
        let b = dir.path().join("other.log");
        let names = format!("{state}\tnumMuts\tlikelihood_really_logG\tx");
        fs::write(
            &a,
            format!(
                "{names}\t\r\n0\t10\t-0.31\t1\t\r\n1\t11\t-0.4\t\t\r\n2\t12\t-0.5\t\r\n3\t13\t-0.6\t2\n"
            ),
        )?;
        fs::write(&b, format!("{names}\n4\t14\t-0.7\t\n5\t15\t-0.8\t3"))?;
        let mut r = with(req(&[&a, &b]), &[("renumber", "true")]);
        r.input_format = InputFormat::Delphy;
        for compat in [Compat::Sophy, Compat::Beastx, Compat::Beast2] {
            r.compat = compat;
            let text = execute(&r)?;
            let mut decoder = LogDecoder::default();
            let expected = ["1", "", "", "2", "", "3"];
            decoder.push(text.as_bytes(), |header, row| {
                assert_eq!(header.len(), 4);
                assert_eq!(row.values[3], expected[row.index]);
                Ok(())
            })?;
            decoder.finish()?;
            assert_eq!(decoder.count(), 6);
        }
    }
    assert!(
        LogDecoder::default()
            .push(b"state\t\"\"\n0\t1\n", |_, _| Ok(()))
            .is_err()
    );
    Ok(())
}

#[test]
fn rounding_is_per_chain_never_on_the_pool() -> Result<()> {
    for (compat, retained) in [
        (Compat::Beastx, 26),
        (Compat::Beast2, 28),
        (Compat::Sophy, 28),
    ] {
        let mut r = req(&[&fixture("burn15.log"), &fixture("burn15.log")]);
        r.compat = compat;
        r.burnin = Some(Burnin::Percent(10));
        let merged = execute(&r)?;
        assert_eq!(table(&merged).len() - 1, retained);
        assert_ne!(retained, 27);
    }
    Ok(())
}

#[test]
fn verified_numeric_rows_match_the_general_decoder_and_keep_provenance() -> Result<()> {
    use std::io::Write;
    let dir = tempdir()?;
    let a = dir.path().join("a.log");
    let b = dir.path().join("b.log.gz");
    let c = dir.path().join("c.log");
    let d = dir.path().join("d.log");
    let header = "state\tx\ty\tz\r\n";
    let mut number = header.to_owned();
    let mut other = header.replace("state", "Sample");
    let begin = 9_007_199_254_740_993i128;
    for i in 0..101i128 {
        number.push_str(&format!(
            "{}\t-{i}.\t.{i}\t+{i}.1234567890123456789\r\n",
            begin + i * 413
        ));
        other.push_str(&format!(
            "{}\t+{i}\t-{i}.12\t0.1234567891234567890\n",
            i * 413
        ));
    }
    fs::write(&a, number.trim_end())?;
    let mut zip = flate2::write::GzEncoder::new(fs::File::create(&b)?, flate2::Compression::fast());
    zip.write_all(other.as_bytes())?;
    zip.finish()?;
    // Reordered values and uncommon records must take the generic path.
    fs::write(&c, "state\tz\ty\tx\n0\t1\t2\t3\n413\t5\t6\t7\n")?;
    fs::write(
        &d,
        "state\tx\ty\tz\n0\t-1e-3\tNA\t+3\n# split\nstate\tx\ty\tz\n413\t\t0.5\t2\n",
    )?;
    for compat in [Compat::Sophy, Compat::Beastx, Compat::Beast2] {
        let mut r = with(req(&[&a, &b, &c, &d]), &[("renumber", "true")]);
        r.burnin = Some(Burnin::Percent(15));
        r.compat = compat;
        r.thin = 3;
        let mut reference = None;
        for threads in [1, 2, 4] {
            let m = dir.path().join(format!("{compat}-{threads}.tsv"));
            r.threads = threads;
            r.options.insert("audit".into(), m.to_str().unwrap().into());
            let out = execute(&r)?;
            let data = (out, fs::read(m)?);
            if let Some(first) = &reference {
                assert_eq!(&data, first)
            } else {
                reference = Some(data)
            }
        }
    }
    let mut invalid = req(&[&a, &d]);
    invalid.burnin = Some(Burnin::Percent(15));
    for bad in [
        "0\t1\t1\tlabel\n",
        "0\t1.0\t2.0\n",
        "99999999999999999999999999999999999999999\t1\t2\t3\n",
        "0\t1\t2\t3\n0\t1\t2\t3\n",
    ] {
        fs::write(&d, format!("{header}{bad}"))?;
        for n in [1, 2] {
            invalid.threads = n;
            assert!(execute(&invalid).is_err());
        }
    }
    Ok(())
}

#[test]
fn log_worker_oversize_retry_does_not_duplicate_progress() -> Result<()> {
    let d = tempdir()?;
    let a = d.path().join("wide.log");
    let mut data = String::from("state\tx\n");
    for i in 0..8193 {
        data.push_str(&format!("{i}\t{i}.0\n"))
    }
    data.push_str(&format!("8193\t0.{}\n", "0".repeat((2 << 20) + 1)));
    fs::write(&a, data)?;
    let mut r = with(req(&[&a, &a]), &[("renumber", "true")]);
    r.threads = 2;
    r.burnin = Some(Burnin::Percent(10));
    r.memory_limit = 16 << 20;
    let (tx, rx) = std::sync::mpsc::sync_channel(32);
    let c = Context {
        progress: Some(tx),
        ..Context::default()
    };
    let mut parallel = vec![];
    run(&r, &c, &mut parallel)?;
    let calls: Vec<_> = rx
        .try_iter()
        .filter(|e| e.stage == "index records")
        .map(|e| e.done)
        .collect();
    assert_eq!(calls, [8192, 16384, 16388]);
    r.threads = 1;
    assert_eq!(execute(&r)?.as_bytes(), parallel);
    Ok(())
}

#[test]
fn lossless_preview_emits_only_the_full_validated_plan() -> Result<()> {
    let dir = tempdir()?;
    for (kind, data) in [
        (
            "log",
            "# sensitive marker\r\nstate\tx\r\n50\t1.250\r\n100\t2.00",
        ),
        (
            "tree",
            "#NEXUS\nBegin trees; Translate 1 A,2 B;\ntree STATE_50=[&R](1,2)[sensitive marker];\ntree STATE_100=(1,2);End;",
        ),
    ] {
        let path = dir.path().join(kind);
        fs::write(&path, data)?;
        let mut r = with(req(&[&path]), &[("lossless", "true"), ("preview", "true")]);
        r.burnin = None;
        let preview = execute(&r)?;
        assert!(!preview.contains("sensitive marker"));
        let result: serde_json::Value = serde_json::from_str(&preview)?;
        assert_eq!(result["kind"], kind);
        assert_eq!(result["total"], 2);
        let chain = &result["chains"][0];
        assert_eq!(chain["input"], 2);
        assert_eq!(chain["retained"], 2);
        assert_eq!(chain["first_state"], 50);
        assert_eq!(chain["last_state"], 100);
        r.options.remove("preview");
        assert_eq!(execute(&r)?, data);
        fs::write(&path, format!("{data}\ninvalid row"))?;
        r.options.insert("preview".into(), "true".into());
        assert!(execute(&r).is_err());
    }
    Ok(())
}
