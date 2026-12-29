//! Encode each completed summary once. Keeping one BTreeMap per trait
//! and node is particularly expensive on very large fixed trees. Native
//! output therefore stores the final attribute syntax directly. The row
//! index stays resident and only the overflow goes to a private scratch file.
use crate::traits::Summary;
use anyhow::{Context as _, Result, ensure};
use sophy_model::{Format, Request, Reservation, TempBudget};
use std::borrow::Cow;
use std::cell::RefCell;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use tempfile::tempfile_in;

enum Entry {
    Inline(Box<[u8]>),
    Disk { offset: u64, bytes: usize },
}
pub(crate) struct Builder<'a> {
    req: &'a Request,
    available: usize,
    entries: Vec<Entry>,
    file: Option<BufWriter<File>>,
    reserved: Reservation,
    pub native: bool,
}
pub(crate) struct Summaries {
    pub native: bool,
    entries: Vec<Entry>,
    file: Option<RefCell<(BufReader<File>, u64)>>,
    _reserved: Reservation,
}
impl<'a> Builder<'a> {
    pub fn new(req: &'a Request, n: usize, budget: &TempBudget) -> Result<Self> {
        let native = req.format == Format::Native && req.opt("clade-report").is_none();
        Ok(Self {
            req,
            available: (req.memory_limit / 12).min(256 << 20) as usize,
            entries: Vec::with_capacity(n),
            file: None,
            reserved: budget.reserve(0)?,
            native,
        })
    }
    pub fn push(&mut self, data: Vec<u8>) -> Result<()> {
        if data.len() + 16 <= self.available {
            self.available -= data.len() + 16;
            self.entries.push(Entry::Inline(data.into_boxed_slice()));
        } else {
            let offset = self.reserved.bytes();
            self.reserved.grow(data.len() as u64).context(
                "spooling reduced tree annotations; increase --temp-limit or --memory-limit",
            )?;
            if self.file.is_none() {
                self.file = Some(BufWriter::with_capacity(
                    128 << 10,
                    tempfile_in(&self.req.temp_dir)?,
                ));
            }
            self.file.as_mut().unwrap().write_all(&data)?;
            self.entries.push(Entry::Disk {
                offset,
                bytes: data.len(),
            });
        }
        Ok(())
    }
    pub fn finish(mut self) -> Result<Summaries> {
        let file = if let Some(writer) = self.file.take() {
            let mut f = writer.into_inner()?;
            f.rewind()?;
            Some(RefCell::new((BufReader::with_capacity(128 << 10, f), 0)))
        } else {
            None
        };
        Ok(Summaries {
            native: self.native,
            entries: self.entries,
            file,
            _reserved: self.reserved,
        })
    }
}
impl Summaries {
    pub fn bytes(&self, i: usize) -> Result<Cow<'_, [u8]>> {
        match &self.entries[i] {
            Entry::Inline(v) => Ok(Cow::Borrowed(v)),
            &Entry::Disk { offset, bytes } => {
                let mut file = self
                    .file
                    .as_ref()
                    .context("missing annotation scratch file")?
                    .borrow_mut();
                let (reader, at) = &mut *file;
                if *at != offset {
                    reader.seek(SeekFrom::Start(offset))?;
                }
                let mut data = vec![0; bytes];
                reader.read_exact(&mut data)?;
                *at = offset + bytes as u64;
                Ok(Cow::Owned(data))
            }
        }
    }
    pub fn summary(&self, i: usize) -> Result<Summary> {
        ensure!(!self.native, "typed annotation query on native-only output");
        Ok(serde_json::from_slice(&self.bytes(i)?)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;
    #[test]
    fn random_access_and_early_release() -> Result<()> {
        let temp = TempDir::new()?;
        let req = Request {
            temp_dir: temp.path().to_owned(),
            memory_limit: 1024,
            temp_limit: 1000,
            ..Default::default()
        };
        let budget = TempBudget::new(&req)?;
        let mut writer = Builder::new(&req, 4, &budget)?;
        for (len, byte) in [(10, 1), (200, 2), (2, 3), (500, 4)] {
            writer.push(vec![byte; len])?;
        }
        assert_eq!(budget.used(), 700);
        let reader = writer.finish()?;
        assert_eq!(reader.bytes(3)?.as_ref(), vec![4; 500]);
        assert_eq!(reader.bytes(1)?.as_ref(), vec![2; 200]);
        assert_eq!(reader.bytes(2)?.as_ref(), [3; 2]);
        assert_eq!(reader.bytes(0)?.as_ref(), [1; 10]);
        drop(reader);
        assert_eq!(budget.used(), 0);
        assert_eq!(std::fs::read_dir(temp.path())?.count(), 0);
        Ok(())
    }
}
