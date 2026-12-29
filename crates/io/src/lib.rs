use anyhow::{Context as _, Result, ensure};
use sophy_model::*;
use std::{
    io::{BufRead, Write},
    path::Path,
};
pub mod newick;

#[derive(Debug, Clone)]
pub struct Row {
    pub index: usize,
    pub state: i128,
    pub values: Vec<String>,
}
#[derive(Debug)]
pub struct Table {
    pub names: Vec<String>,
    pub rows: Vec<Row>,
}
pub fn load(path: &Path, ctx: &Context) -> Result<Table> {
    let mut it = reader(path)?.lines().enumerate();
    let mut names = vec![];
    let mut rows = vec![];
    for (i, line) in &mut it {
        ctx.check()?;
        let line = line?;
        let s = line.trim_start_matches('\u{feff}');
        if s.trim().is_empty() || s.trim_start().starts_with('#') {
            continue;
        }
        let fields: Vec<_> = if s.contains('\t') {
            s.split('\t').map(str::to_owned).collect()
        } else {
            s.split_whitespace().map(str::to_owned).collect()
        };
        if names.is_empty() {
            ensure!(
                matches!(fields[0].to_lowercase().as_str(), "sample" | "state"),
                "expected Sample or state"
            );
            names = fields;
            continue;
        }
        if fields == names {
            continue;
        }
        ensure!(
            fields.len() == names.len(),
            "wrong field count at line {}",
            i + 1
        );
        let state = fields[0]
            .parse()
            .with_context(|| format!("invalid state at line {}", i + 1))?;
        rows.push(Row {
            index: rows.len(),
            state,
            values: fields,
        });
    }
    ensure!(!rows.is_empty(), "no records");
    Ok(Table { names, rows })
}
pub const SPECS: &[Spec] = &[
    Spec::new("renumber", "", "Number output samples from zero"),
    Spec::new("mapping", "PATH", "Write source index and state"),
];
pub fn run(r: &Request, c: &Context, w: &mut dyn Write) -> Result<()> {
    let mut n = 0;
    let mut map = String::from("output\tchain\tindex\tstate\n");
    let mut header = vec![];
    for (i, p) in r.inputs.iter().enumerate() {
        let t = load(p, c)?;
        if i == 0 {
            header = t.names.clone();
            writeln!(w, "{}", header.join("\t"))?;
        }
        ensure!(t.names == header, "incompatible header");
        for row in &t.rows {
            if r.keep(i + 1, row.index, t.rows.len(), row.state) {
                if r.opt("mapping").is_some() {
                    map.push_str(&format!("{n}\t{}\t{}\t{}\n", i + 1, row.index, row.state));
                }
                let state = if r.flag("renumber") {
                    n.to_string()
                } else {
                    row.values[0].clone()
                };
                writeln!(w, "{}\t{}", state, row.values[1..].join("\t"))?;
                n += 1;
            }
        }
    }
    ensure!(n > 0, "no retained rows");
    if let Some(path) = r.opt("mapping") {
        atomic(Path::new(path), |w| Ok(w.write_all(map.as_bytes())?))?
    }
    Ok(())
}
