//! Reproducible generated examples. Expected rows and clades are assembled
//! directly from source counters and set operations, independently of Sophy.
use anyhow::Result;
use flate2::{Compression, write::GzEncoder};
use sophy_io::{
    LogDecoder,
    newick::{self, Tree},
};
use sophy_model::{Action, Burnin, Compat, Context, Request};
use std::{fs, io::Write, path::Path};

const CASES: usize = 1_000;
struct Random(u64);
impl Random {
    fn draw(&mut self, n: usize) -> usize {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 32) as usize % n
    }
    fn shuffle<T>(&mut self, x: &mut [T]) {
        for i in (1..x.len()).rev() {
            let j = self.draw(i + 1);
            x.swap(i, j)
        }
    }
}
fn write(path: &Path, text: &str, gzip: bool) -> Result<()> {
    if gzip {
        let mut wrapper = GzEncoder::new(fs::File::create(path)?, Compression::fast());
        wrapper.write_all(text.as_bytes())?;
        wrapper.finish()?;
    } else {
        fs::write(path, text)?
    }
    Ok(())
}
fn make_request(paths: &[&Path], profile: Compat, burnin: Burnin) -> Request {
    Request {
        action: Action::Combine,
        compat: profile,
        inputs: paths.iter().map(|p| p.to_path_buf()).collect(),
        burnin: Some(burnin),
        options: [("renumber".to_owned(), "true".to_owned())].into(),
        memory_limit: 65536,
        threads: 1,
        ..Default::default()
    }
}

#[test]
fn generated_log_chunks_and_layouts() -> Result<()> {
    let mut rng = Random(20261229);
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("log");
    for case in 0..CASES {
        let delimiter = ["\t", ",", ";", "  "][rng.draw(4)];
        let line = ["\r\n", "\n"][rng.draw(2)];
        let head = ["Sample", "state"][rng.draw(2)];
        let names = [head, "posterior", "group", "point"];
        let n = 3 + rng.draw(23);
        let t0 = (1i128 << 53) + rng.draw(999) as i128;
        let dt = (1 + rng.draw(4001)) as i128;
        let header = names.join(delimiter) + line;
        let mut s = format!("\u{feff}# synthetic{line}{header}");
        let mut expected = Vec::new();
        for i in 0..n {
            if i == 2 {
                s += &header
            }
            let state = t0 + dt * i as i128;
            let x = format!("-{}.{:09}e-3", rng.draw(1000), rng.draw(1_000_000_000));
            let group = format!("g,; 甲\"{}", rng.draw(7));
            let y = if delimiter == "  " || rng.draw(4) != 0 {
                "true"
            } else {
                ""
            };
            let raw = [
                state.to_string(),
                x.clone(),
                format!("\"{}\"", group.replace('"', "\"\"")),
                y.to_string(),
            ]
            .join(delimiter);
            s += &raw;
            if i != n - 1 || case % 2 == 0 {
                s += line
            }
            expected.push((state, vec![state.to_string(), x, group, y.to_string()]));
        }
        let mut decoder = LogDecoder::default();
        let mut offset = 0;
        let mut pos = 0;
        while offset < s.len() {
            let end = (offset + rng.draw(48) + 1).min(s.len());
            decoder.push(&s.as_bytes()[offset..end], |header, row| {
                assert_eq!(header, names);
                assert_eq!(row.state, expected[pos].0);
                assert_eq!(row.values, expected[pos].1);
                assert_eq!(row.index, pos);
                assert_eq!(row.segment, 1);
                pos += 1;
                Ok(())
            })?;
            offset = end;
        }
        decoder.finish_static(|_, row| {
            assert_eq!(row.values, expected[pos].1);
            pos += 1;
            Ok(())
        })?;
        assert_eq!(pos, n);
        assert_eq!(decoder.offset(), s.len() as u64);
        write(&p, &s, case % 2 == 0)?;
        let result = sophy_io::load(&p, &Context::default())?;
        for (raw, row) in expected.iter().zip(&result.rows) {
            assert_eq!(row.state, raw.0);
            assert_eq!(row.values, raw.1)
        }
        assert_eq!(result.rows.len(), n);
    }
    Ok(())
}
#[test]
fn generated_selection_and_column_permutations() -> Result<()> {
    let mut rng = Random(20261230);
    let dir = tempfile::tempdir()?;
    let first = dir.path().join("first");
    let second = dir.path().join("second");
    for case in 0..CASES {
        let profile = [Compat::Sophy, Compat::Beastx, Compat::Beast2][rng.draw(3)];
        let percent = rng.draw(80);
        let thin = rng.draw(4) + 1;
        let mut r = make_request(&[&first, &second], profile, Burnin::Percent(percent as u8));
        r.thin = thin;
        let mut expected = vec![];
        let mut offset = 0;
        for (source, path) in [&first, &second].iter().enumerate() {
            let n = 5 + rng.draw(36);
            let origin = (rng.draw(15) + 1) * 1000;
            let step = (1 + rng.draw(99)) * 10;
            let fraction = percent * n;
            let mut skip = if profile == Compat::Beastx {
                // Match Java's binary evaluation order at a half-sample tie.
                ((n as f64 * (percent as f64 / 100.)) + 0.5).floor() as usize
            } else {
                fraction / 100
            };
            if source == 1 {
                match rng.draw(3) {
                    0 => {
                        skip = rng.draw(n);
                        r.chain_burnin.insert(2, Burnin::Samples(skip));
                    }
                    1 => {
                        let threshold = origin + step * rng.draw(n - 1) + 1;
                        skip = (threshold - origin).div_ceil(step);
                        r.chain_burnin.insert(2, Burnin::States(threshold as i128));
                    }
                    _ => {}
                };
            }
            let mut s = if source == 0 {
                "state\tx\ty\n".to_owned()
            } else {
                "state\ty\tx\n".to_owned()
            };
            for i in 0..n {
                let state = origin + i * step;
                let x = i + offset;
                if source == 0 {
                    s += &format!("{state}\t{x}\t{}\n", x + 1000)
                } else {
                    s += &format!("{state}\t{}\t{x}\n", x + 1000)
                }
                if i >= skip && (i - skip) % thin == 0 {
                    expected.push((expected.len(), x, x + 1000))
                }
            }
            write(path, &s, rng.draw(2) == 0)?;
            offset += n;
        }
        let mut output = vec![];
        sophy_io::run(&r, &Context::default(), &mut output)?;
        let out = std::str::from_utf8(&output)?;
        let actual: Vec<_> = out
            .lines()
            .skip(1)
            .map(|line| {
                let mut tokens = line.split_whitespace().map(|s| s.parse::<usize>().unwrap());
                (
                    tokens.next().unwrap(),
                    tokens.next().unwrap(),
                    tokens.next().unwrap(),
                )
            })
            .collect();
        assert_eq!(actual, expected, "selection case {case}");
        r.threads = 4;
        r.memory_limit = 1 << 30;
        let mut rerun = vec![];
        sophy_io::run(&r, &Context::default(), &mut rerun)?;
        assert_eq!(rerun, output);
    }
    Ok(())
}

struct Shape {
    text: String,
    expected: Vec<(u64, f64)>,
    names: Vec<String>,
}
impl Shape {
    fn make(rng: &mut Random, n: usize, state: usize) -> Self {
        let names: Vec<_> = (0..n)
            .map(|i| match i % 3 {
                0 => format!("{i}"),
                1 => format!("α'{i} ;"),
                _ => format!("A,{i}"),
            })
            .collect();
        let mut codes: Vec<_> = (1..=n).collect();
        rng.shuffle(&mut codes);
        let mut decl = Vec::new();
        let mut pool = Vec::new();
        let mut expected = vec![];
        for (i, name) in names.iter().enumerate() {
            let code = codes[i];
            decl.push(format!("{code} '{}'", name.replace('\'', "''")));
            let id = 1u64 << i;
            let len = rng.draw(50) as f64 * 0.125;
            pool.push((id, format!("{code}:[&mutations={{m,{i}}}]{len}")));
            expected.push((id, len));
        }
        while pool.len() > 1 {
            let left = pool.swap_remove(rng.draw(pool.len()));
            let right = pool.swap_remove(rng.draw(pool.len()));
            let len = rng.draw(50) as f64 * 0.125;
            let id = left.0 | right.0;
            pool.push((
                id,
                format!("({},{})[&id={id},v={{1,2}}]:{len}", left.1, right.1),
            ));
            expected.push((id, len));
        }
        expected.sort_unstable_by_key(|x| x.0);
        let text = format!(
            "#NEXUS\nBegin trees;Translate {};tree STATE_{state} = [&R] {};End;",
            decl.join(",\n"),
            pool[0].1
        );
        Shape {
            text,
            expected,
            names,
        }
    }
    fn verify(&self, t: &Tree) {
        let mut clades = Vec::new();
        for node in &t.nodes {
            let id = if node.children.is_empty() {
                let id = self.names.iter().position(|s| s == &node.label).unwrap();
                assert_eq!(node.edge_attrs, [format!("[&mutations={{m,{id}}}]")]);
                1u64 << id
            } else {
                let mut group = 0u64;
                for &j in &node.children {
                    let (id, _) = clades[j];
                    assert_eq!(group & id, 0);
                    group |= id;
                }
                assert_eq!(node.node_attrs, [format!("[&id={group},v={{1,2}}]")]);
                group
            };
            clades.push((id, node.length));
        }
        clades.sort_unstable_by_key(|v| v.0);
        assert_eq!(clades, self.expected);
    }
}
#[test]
fn generated_tree_chunks_and_namespaces() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let p = dir.path().join("p");
    let q = dir.path().join("q");
    let mut rng = Random(20261231);
    for case in 0..CASES {
        let n = 3 + rng.draw(17);
        let a = Shape::make(&mut rng, n, 100);
        let b = Shape::make(&mut rng, n, 200);
        for (shape, file) in [(&a, &p), (&b, &q)] {
            let mut d = newick::Decoder::default();
            for bytes in shape.text.as_bytes().chunks(rng.draw(83) + 1) {
                d.push(bytes, |t| {
                    shape.verify(&t);
                    Ok(())
                })?
            }
            d.finish()?;
            assert_eq!(d.count(), 1);
            write(file, &shape.text, case % 2 != 0)?;
        }
        let r = make_request(&[&p, &q], Compat::Sophy, Burnin::Samples(0));
        let mut out = vec![];
        sophy_io::run(&r, &Context::default(), &mut out)?;
        let text = std::str::from_utf8(&out)?;
        let merged = newick::parse(text)?;
        assert_eq!(merged.len(), 2);
        a.verify(&merged[0]);
        b.verify(&merged[1]);
        assert_eq!([merged[0].state, merged[1].state], [0, 1]);
        write(&p, text, case % 2 == 0 || case % 25 == 0)?;
        let workers = if case % 25 == 0 { 3 } else { 1 };
        let count = newick::visit_packed(
            &p,
            &Context::default(),
            workers,
            65536,
            true,
            |index, packed| {
                let owned = &merged[index];
                assert_eq!(packed.state, owned.state);
                assert_eq!(packed.nodes.len(), owned.nodes.len());
                for (i, node) in owned.nodes.iter().enumerate() {
                    assert_eq!(packed.children(i), node.children);
                    assert_eq!(packed.label(i), node.label);
                    assert_eq!(packed.nodes[i].length.to_bits(), node.length.to_bits());
                    assert!(
                        packed
                            .node_attrs(i)
                            .eq(node.node_attrs.iter().map(String::as_str))
                    );
                    assert!(
                        packed
                            .edge_attrs(i)
                            .eq(node.edge_attrs.iter().map(String::as_str))
                    );
                }
                Ok(())
            },
        )?;
        assert_eq!(count, merged.len());
        if case % 25 == 0 {
            newick::visit_parallel(&p, &Context::default(), 3, 65536, |i, t| {
                [&a, &b][i].verify(&t);
                Ok(())
            })?;
        }
    }
    Ok(())
}
