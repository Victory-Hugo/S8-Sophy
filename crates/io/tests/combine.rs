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
