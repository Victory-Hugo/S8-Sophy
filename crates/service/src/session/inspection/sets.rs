//! Exact, case-sensitive parameter membership for all recognized log headers
//! on one page. Keep one bit per input and preserve first-seen parameter order.
use super::{File, PAGE, Scan};
use anyhow::Result;
use std::collections::HashMap;

type Mask = [u64; PAGE / 64];
const KEYS: usize = 131_072;
const KEY_BYTES: usize = 8 << 20;
const SHOWN: usize = 1000;
const PER_FILE: usize = 64;
const LABEL_BYTES: usize = 2 << 20;

#[derive(Default)]
pub(super) struct Sets {
    all: Mask,
    // A stable ordinal avoids depending on randomized hash-table iteration.
    keys: HashMap<String, (usize, Mask)>,
    bytes: usize,
    overflow: bool,
}

#[derive(Default)]
pub(super) struct Summary {
    pub intersection: Vec<String>,
    pub difference: Vec<String>,
    pub intersection_total: usize,
    pub difference_total: usize,
    pub complete: bool,
}

fn show(label: &str, names: &mut Vec<String>, count: usize, bytes: &mut usize) {
    // Bound escaped JSON, including quotes and separators.
    let size = 6 * label.len() + 3;
    if names.len() < count && size <= *bytes {
        *bytes -= size;
        names.push(label.to_owned());
    }
}

impl Sets {
    pub fn add(&mut self, slot: usize, names: &[String], scan: &Scan) -> Result<()> {
        if self.overflow {
            return Ok(());
        }
        let bit = 1 << (slot % 64);
        self.all[slot / 64] |= bit;
        for (i, name) in names.iter().enumerate() {
            if i.is_multiple_of(512) {
                scan.check()?;
            }
            if let Some((_, present)) = self.keys.get_mut(name) {
                present[slot / 64] |= bit;
            } else {
                self.bytes += name.len();
                if self.keys.len() >= KEYS || self.bytes > KEY_BYTES {
                    self.overflow = true;
                    self.keys.clear();
                    break;
                }
                let mut present = Mask::default();
                present[slot / 64] = bit;
                self.keys.insert(name.clone(), (self.keys.len(), present));
            }
        }
        Ok(())
    }

    pub fn finish(
        self,
        files: &mut [File],
        scan: &Scan,
        warnings: &mut Vec<&'static str>,
    ) -> Result<Summary> {
        if self.overflow {
            warnings.push("Parameter sets unavailable above 131072 distinct names or 8 MiB of names. Inspect smaller groups or page individual columns.");
            return Ok(Summary::default());
        }
        let mut summary = Summary {
            complete: true,
            ..Summary::default()
        };
        let mut keys = vec![("", Mask::default()); self.keys.len()];
        for (name, (index, mask)) in &self.keys {
            keys[*index] = (name.as_str(), *mask);
        }
        let mut bytes = LABEL_BYTES;
        for (i, &(name, present)) in keys.iter().enumerate() {
            if i.is_multiple_of(512) {
                scan.check()?;
            }
            if present == self.all {
                summary.intersection_total += 1;
                show(name, &mut summary.intersection, SHOWN, &mut bytes);
            } else {
                summary.difference_total += 1;
                show(name, &mut summary.difference, SHOWN, &mut bytes);
            }
        }
        if summary.difference_total > 0 {
            warnings
                .push("Parameter sets differ across logs. Check shared names and column order.");
            for (slot, file) in files.iter_mut().enumerate() {
                if file.kind != "log" {
                    continue;
                }
                file.missing_total = keys.len() - file.columns;
                file.extra_total = file.columns - summary.intersection_total;
                for (i, &(name, present)) in keys.iter().enumerate() {
                    if i.is_multiple_of(512) {
                        scan.check()?;
                    }
                    if bytes < 3
                        || (file.missing.len() == PER_FILE.min(file.missing_total)
                            && file.extra.len() == PER_FILE.min(file.extra_total))
                    {
                        break;
                    }
                    if present[slot / 64] & (1 << (slot % 64)) == 0 {
                        show(name, &mut file.missing, PER_FILE, &mut bytes);
                    } else if present != self.all {
                        show(name, &mut file.extra, PER_FILE, &mut bytes);
                    }
                }
            }
        }
        if summary.intersection.len() < summary.intersection_total
            || summary.difference.len() < summary.difference_total
            || files.iter().any(|file| {
                file.missing.len() < file.missing_total || file.extra.len() < file.extra_total
            })
        {
            warnings.push("Name lists are shortened. Counts remain exact. Use paged columns to see individual headers.");
        }
        Ok(summary)
    }
}
