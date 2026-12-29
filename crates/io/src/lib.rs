use anyhow::{Result, ensure};
use sophy_model::*;
use std::{io::Write, path::Path};
pub mod delphy;
mod log;
pub mod newick;
pub use log::{LogDecoder, LogRecord, Row, Table, load, parse_state, visit_log};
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
