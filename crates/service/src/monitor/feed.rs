//! Append-only file observer. Reader offsets include pending bytes, public cutoffs do not.
use anyhow::{Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sophy_model::Context;
use std::{
    fs::{File, Metadata},
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::SystemTime,
};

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
            Err(e)
                if e.kind() == std::io::ErrorKind::NotFound
                    && self.id.is_none()
                    && self.stop.is_none() =>
            {
                return Ok(false);
            }
            x => x?,
        };
        ensure!(meta.is_file(), "monitor requires regular files");
        let id = identity(&meta);
        if self.id.is_some_and(|old| old != id) {
            bail!("restart: file replaced")
        }
        let len = self.stop.as_ref().map_or(meta.len(), |x| x.bytes);
        ensure!(
            len <= meta.len() && len >= self.read,
            "restart: file truncated"
        );
        let changed = meta.modified().ok();
        if self.id.is_some() && self.read == len && (self.mtime == changed || self.stop.is_some()) {
            return Ok(false);
        }
        let mut file = File::open(&self.path)?;
        ensure!(
            identity(&file.metadata()?) == id,
            "restart: identity changed while opening"
        );
        if self.read > 0 {
            let mut previous = vec![0; self.suffix.len()];
            file.seek(SeekFrom::Start(self.read - self.suffix.len() as u64))?;
            file.read_exact(&mut previous)?;
            ensure!(
                previous == self.suffix,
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
            file.read_exact(&mut buf[..n])?;
            let bytes = &buf[..n];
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
            if n >= 64 {
                self.suffix.clear();
                self.suffix.extend_from_slice(&bytes[n - 64..]);
            } else {
                self.suffix.extend_from_slice(bytes);
                self.suffix.drain(..self.suffix.len().saturating_sub(64));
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
