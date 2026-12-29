//! Offline check of pre-existing outputs. Read a NUL-delimited path list.
//! This utility prints numeric source IDs, never file names or taxon labels.
use anyhow::{Result, ensure};
use sophy_io::{LogDecoder, newick::Decoder};
use sophy_model::reader;
use std::{io::BufRead, path::Path};
fn audit(path: &Path) -> Result<(usize, usize, u64, usize, usize)> {
    let mut input = reader(path)?;
    let is_tree = path.extension().is_some_and(|s| s == "trees");
    let mut tree = Decoder::default();
    let mut log = LogDecoder::default();
    let mut edges = 0;
    let mut parts = 0;
    loop {
        let chunk = input.fill_buf()?;
        if chunk.is_empty() {
            break;
        }
        if is_tree {
            tree.push(chunk, |t| {
                edges += t.nodes.iter().filter(|v| !v.edge_attrs.is_empty()).count();
                Ok(())
            })?;
        } else {
            log.push(chunk, |_, r| {
                parts = r.segment;
                Ok(())
            })?;
        }
        let n = chunk.len();
        input.consume(n);
    }
    if is_tree {
        let stats = (
            tree.count(),
            tree.names().len(),
            tree.offset(),
            tree.pending_bytes(),
            edges,
        );
        if tree.finish().is_err() {
            ensure!(tree.count() != 0, "empty tree");
            return Ok((stats.0, stats.1, stats.2, usize::MAX, stats.4));
        }
        Ok(stats)
    } else {
        log.finish_static(|_, r| {
            parts = r.segment;
            Ok(())
        })?;
        Ok((
            log.count(),
            log.names().len(),
            log.offset(),
            log.pending_bytes(),
            parts,
        ))
    }
}
fn main() -> Result<()> {
    println!("id\tkind\trows\twidth\tend\ttrailing_or_open\tannotation_or_segments");
    for (i, bytes) in std::io::stdin().lock().split(0).enumerate() {
        let bytes = bytes?;
        if bytes.is_empty() {
            continue;
        }
        let p = Path::new(std::str::from_utf8(&bytes)?);
        let kind = if p.extension().is_some_and(|s| s == "trees") {
            "tree"
        } else {
            "log"
        };
        match audit(p) {
            Ok((n, w, e, b, u)) => println!("{i}\t{kind}\t{n}\t{w}\t{e}\t{b}\t{u}"),
            Err(err) => println!("{i}\t{kind}\tERROR\t{err:#}"),
        }
    }
    Ok(())
}
