//! Optional table-level declarations and tab-separated per-column units.
//! A positional declaration is attached to column names before comparison
//! so an otherwise valid reordering cannot exchange parameter units.
use anyhow::{Context as _, Result, ensure};
use std::{collections::HashMap, io::Write};

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Units {
    Table(String),
    Columns {
        state: Option<String>,
        by_name: HashMap<String, String>,
    },
}

/// Keep the separator to distinguish a scalar declaration from a list
/// containing only one parameter.
pub(super) fn declaration(line: &str) -> Option<&str> {
    let comment = line.strip_prefix('#')?.trim_start();
    (comment.get(..5)?.eq_ignore_ascii_case("units")
        && matches!(comment.as_bytes().get(5), Some(b':' | b'=' | b'\t')))
    .then_some(&comment[5..])
}

impl Units {
    pub(super) fn parse(raw: &str, names: &[String]) -> Result<Self> {
        let value = raw[1..].trim_matches(' ');
        ensure!(!value.is_empty(), "empty units declaration");
        if !raw.starts_with('\t') && !value.contains('\t') {
            return Ok(Self::Table(value.to_owned()));
        }
        let mut cells: Vec<_> = value.split('\t').map(str::trim).collect();
        ensure!(cells.iter().all(|s| !s.is_empty()), "empty column unit");
        let state = (cells.len() == names.len()).then(|| cells.remove(0).to_owned());
        ensure!(
            cells.len() + 1 == names.len(),
            "unit count differs from column count"
        );
        let by_name = names[1..]
            .iter()
            .cloned()
            .zip(cells.into_iter().map(str::to_owned))
            .collect();
        Ok(Self::Columns { state, by_name })
    }

    pub(super) fn projection(&self, columns: &[String], w: &mut dyn Write) -> Result<()> {
        match self {
            Self::Table(value) => writeln!(w, "# units: {value}")?,
            Self::Columns { state, by_name } => {
                write!(w, "# units")?;
                if let Some(unit) = state {
                    write!(w, "\t{unit}")?;
                }
                for name in columns {
                    let unit = by_name.get(name).context("missing selected column unit")?;
                    write!(w, "\t{unit}")?;
                }
                writeln!(w)?;
            }
        }
        Ok(())
    }
}
