//! Append-only file observer. Reader offsets include pending bytes, public cutoffs do not.
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sophy_model::Context;
use std::{
    fs::{File, Metadata},
    io::{ErrorKind, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

const PROBE: usize = 256;

fn read_observed(file: &mut File, bytes: &mut [u8]) -> Result<()> {
    match file.read_exact(bytes) {
        Err(e) if e.kind() == ErrorKind::UnexpectedEof => {
            bail!("restart: file truncated while reading")
        }
        other => Ok(other?),
    }
}

#[derive(Default, Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Boundary {
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) struct Identity(u64, u64);
#[cfg(unix)]
pub(crate) fn identity(m: &Metadata) -> Identity {
    use std::os::unix::fs::MetadataExt;
    Identity(m.dev(), m.ino())
}
#[cfg(not(unix))]
pub(crate) fn identity(m: &Metadata) -> Identity {
    let birth = m
        .created()
        .ok()
        .and_then(|x| x.duration_since(SystemTime::UNIX_EPOCH).ok())
        .unwrap_or_default();
    Identity(birth.as_secs(), birth.subsec_nanos().into())
}

pub struct Feed {
    path: PathBuf,
    id: Option<Identity>,
    pub read: u64,
    mtime: Option<SystemTime>,
    digest: Sha256,
    prefix: Vec<u8>,
    suffix: Vec<u8>,
    pub committed: Boundary,
    stop: Option<Boundary>,
}
impl Feed {
    pub fn open(path: &Path, stop: Option<Boundary>) -> Self {
        Self {
            path: path.into(),
            id: None,
            read: 0,
            mtime: None,
            digest: Sha256::new(),
            prefix: vec![],
            suffix: vec![],
            committed: Boundary {
                bytes: 0,
                sha256: format!("{:x}", Sha256::digest([])),
            },
            stop,
        }
    }
    pub fn updated(&self) -> Option<u64> {
        self.mtime
            .and_then(|s| s.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|x| x.as_secs())
    }
    pub fn poll(
        &mut self,
        c: &Context,
        budget: u64,
        mut consume: impl FnMut(&[u8]) -> Result<u64>,
    ) -> Result<bool> {
        let meta = match self.path.metadata() {
            Err(e) if e.kind() == ErrorKind::NotFound && self.id.is_some() => {
                bail!("restart: observed file disappeared")
            }
            Err(e) if e.kind() == ErrorKind::NotFound && self.stop.is_none() => return Ok(false),
            x => x?,
        };
        ensure!(meta.is_file(), "monitor requires regular files");
        let id = identity(&meta);
        if self.id.is_some_and(|old| old != id) {
            bail!("restart: file replaced")
        }
        // Open even an idle file to detect revoked access. No idle content is
        // read. Use the handle's size and time in case the writer just appended.
        let mut file = File::open(&self.path)?;
        let meta = file.metadata()?;
        ensure!(
            identity(&meta) == id,
            "restart: identity changed while opening"
        );
        let len = self.stop.as_ref().map_or(meta.len(), |x| x.bytes);
        ensure!(
            len <= meta.len() && len >= self.read,
            "restart: file truncated"
        );
        let changed = meta.modified().ok();
        if self.id.is_some() && self.read == len {
            if self.mtime != changed && self.stop.is_none() {
                // A write without growth is suspicious. Verify all bytes,
                // including any uncommitted tail, once per change of time.
                let mut digest = Sha256::new();
                let mut left = len;
                let mut buf = vec![0; 65536];
                while left > 0 {
                    c.check()?;
                    let n = left.min(buf.len() as u64) as usize;
                    read_observed(&mut file, &mut buf[..n])?;
                    digest.update(&buf[..n]);
                    left -= n as u64;
                }
                ensure!(
                    digest.finalize() == self.digest.clone().finalize(),
                    "restart: existing bytes changed"
                );
                self.mtime = changed;
            }
            return Ok(false);
        }
        if self.read > 0 {
            // Bounded probes catch truncate-and-regrow and a changed pending
            // record without parsing historical data on ordinary appends.
            let mut previous = [0u8; PROBE];
            if self.read > self.suffix.len() as u64 {
                read_observed(&mut file, &mut previous[..self.prefix.len()])?;
                ensure!(
                    previous[..self.prefix.len()] == self.prefix,
                    "restart: observed prefix changed"
                );
            }
            file.seek(SeekFrom::Start(self.read - self.suffix.len() as u64))?;
            read_observed(&mut file, &mut previous[..self.suffix.len()])?;
            ensure!(
                previous[..self.suffix.len()] == self.suffix,
                "restart: already observed suffix changed"
            );
        }
        self.id = Some(id);
        self.mtime = changed;
        let before = self.committed.bytes;
        let mut buf = vec![0; 65536];
        while self.read < len {
            c.check()?;
            let n = (len - self.read).min(buf.len() as u64) as usize;
            read_observed(&mut file, &mut buf[..n])?;
            let bytes = &buf[..n];
            // A live cutoff is a physical file position. A decompressed
            // offset cannot be reused to read back the same gzip prefix.
            let gzip = match self.read {
                0 => bytes.starts_with(&[0x1f, 0x8b]),
                1 => self.prefix == [0x1f] && bytes[0] == 0x8b,
                _ => false,
            };
            ensure!(
                !gzip,
                "live monitoring requires an uncompressed input, decompress gzip files before monitoring"
            );
            let offset = consume(bytes)?;
            let end = self.read + n as u64;
            ensure!(
                (self.committed.bytes..=end).contains(&offset),
                "invalid decoder offset"
            );
            ensure!(
                end - offset <= budget,
                "memory limit exceeded by pending record"
            );
            if offset > self.committed.bytes {
                ensure!(offset >= self.read, "decoder reported a delayed boundary");
                let mut hash = self.digest.clone();
                hash.update(&bytes[..(offset - self.read) as usize]);
                self.committed = Boundary {
                    bytes: offset,
                    sha256: format!("{:x}", hash.finalize()),
                };
            }
            self.digest.update(bytes);
            self.read = end;
            self.prefix
                .extend_from_slice(&bytes[..n.min(PROBE - self.prefix.len())]);
            if n >= PROBE {
                self.suffix.clear();
                self.suffix.extend_from_slice(&bytes[n - PROBE..]);
            } else {
                self.suffix.extend_from_slice(bytes);
                self.suffix.drain(..self.suffix.len().saturating_sub(PROBE));
            }
        }
        if let Some(stop) = &self.stop {
            ensure!(
                *stop == self.committed,
                "snapshot bytes changed or cutoff inside record"
            );
        }
        Ok(before != self.committed.bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn ignores_partial_and_replays_prefix() -> Result<()> {
        let mut f = tempfile::NamedTempFile::new()?;
        let mut src = Feed::open(f.path(), None);
        let c = Context::default();
        let mut decoder = sophy_io::LogDecoder::default();
        let mut add = |b: &[u8]| {
            decoder.push(b, |_, _| Ok(()))?;
            Ok(decoder.offset())
        };
        write!(f, "state\tx\n0\t1\n1\t2e")?;
        assert!(src.poll(&c, 100, &mut add)?);
        assert_eq!(src.committed.bytes, 12);
        let mut saved = Feed::open(f.path(), Some(src.committed.clone()));
        assert!(!src.poll(&c, 100, |_| panic!("idle read"))?);
        writeln!(f, "1")?;
        src.poll(&c, 100, &mut add)?;
        assert!(saved.poll(&c, 100, |b| Ok(b.len() as u64))?);
        f.as_file().set_len(0)?;
        assert!(src.poll(&c, 100, &mut add).is_err());
        Ok(())
    }
}
