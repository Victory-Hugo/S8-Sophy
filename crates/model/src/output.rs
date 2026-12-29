//! Stage every result next to its final name and publish only after the
//! whole request succeeds. A single directory entry appears atomically.
//! Several paths on separate filesystems cannot form a crash-atomic set.
use crate::Context;
use anyhow::{Context as _, Result, bail, ensure};
use same_file::Handle;
use std::{
    collections::HashSet,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;

fn parent(path: &Path) -> &Path {
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."))
}

/// Check each output before opening any large input. Canonicalize parents
/// only, never follow an existing destination, including a dangling symlink.
pub fn validate_destinations<'a>(paths: impl IntoIterator<Item = &'a Path>) -> Result<()> {
    let mut names = HashSet::new();
    for path in paths {
        match path.symlink_metadata() {
            Ok(_) => bail!("output exists, refusing overwrite"),
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let name = path.file_name().context("missing output filename")?;
        let canonical = parent(path)
            .canonicalize()
            .context("missing output directory")?;
        ensure!(canonical.is_dir(), "output parent is not a directory");
        ensure!(
            names.insert(canonical.join(name)),
            "duplicate output destination"
        );
    }
    Ok(())
}
struct Staged {
    file: NamedTempFile,
    path: PathBuf,
}
impl Staged {
    fn write(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<()>) -> Result<Self> {
        validate_destinations([path])?;
        let mut file = NamedTempFile::new_in(parent(path))?;
        {
            let mut w = io::BufWriter::with_capacity(262144, &mut file);
            if path.extension().is_some_and(|s| s == "gz") {
                let mut z = flate2::write::GzEncoder::new(&mut w, flate2::Compression::fast());
                write(&mut z)?;
                z.finish()?;
            } else {
                write(&mut w)?;
            }
            w.flush()?;
        }
        file.as_file().sync_all()?;
        Ok(Self {
            file,
            path: path.to_path_buf(),
        })
    }
}

#[derive(Clone, Default)]
pub struct OutputBatch(Arc<Mutex<Vec<Staged>>>);
impl OutputBatch {
    pub fn publish(&self) -> Result<()> {
        let pending = std::mem::take(&mut *self.0.lock().unwrap_or_else(|e| e.into_inner()));
        validate_destinations(pending.iter().map(|v| v.path.as_path()))?;
        let mut installed: Vec<(PathBuf, Handle)> = Vec::with_capacity(pending.len());
        for stage in pending {
            // Capture identity before moving the directory entry. In the event
            // of a concurrent name collision, leave unrelated files alone.
            let put = || -> Result<(PathBuf, Handle)> {
                let handle = Handle::from_file(stage.file.as_file().try_clone()?)?;
                // PersistError also owns the temporary file. Release it immediately,
                // even if the caller keeps the diagnostic alive for a long time.
                stage
                    .file
                    .persist_noclobber(&stage.path)
                    .map_err(|e| e.error)?;
                Ok((stage.path, handle))
            };
            match put() {
                Ok(record) => installed.push(record),
                Err(e) => {
                    for (path, id) in installed {
                        if path.symlink_metadata().is_ok_and(|m| m.is_file())
                            && Handle::from_path(&path).is_ok_and(|got| got == id)
                        {
                            fs::remove_file(path)
                                .context("failed to roll back result after output conflict")?;
                        }
                    }
                    return Err(e);
                }
            }
        }
        Ok(())
    }
}
impl Context {
    pub fn atomic(
        &self,
        path: &Path,
        write: impl FnOnce(&mut dyn Write) -> Result<()>,
    ) -> Result<()> {
        self.check()?;
        if let Some(batch) = &self.outputs {
            let staged = Staged::write(path, write)?;
            self.check()?;
            batch
                .0
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .push(staged);
            Ok(())
        } else {
            atomic(path, write)
        }
    }
}
pub fn atomic(path: &Path, write: impl FnOnce(&mut dyn Write) -> Result<()>) -> Result<()> {
    let staged = Staged::write(path, write)?;
    staged.file.persist_noclobber(path).map_err(|e| e.error)?;
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn late_output_collision_keeps_the_unrelated_file() -> Result<()> {
        let d = tempfile::tempdir()?;
        let a = d.path().join("a");
        let b = d.path().join("b");
        let batch = OutputBatch::default();
        let c = Context {
            outputs: Some(batch.clone()),
            ..Default::default()
        };
        c.atomic(&a, |w| Ok(w.write_all(b"first")?))?;
        c.atomic(&b, |w| Ok(w.write_all(b"second")?))?;
        assert!(!a.exists() && !b.exists());
        fs::write(&b, b"concurrent")?;
        let error = batch.publish().unwrap_err();
        assert_eq!(fs::read(&b)?, b"concurrent");
        assert!(!a.exists());
        assert_eq!(d.path().read_dir()?.count(), 1);
        drop(error);
        fs::remove_file(&b)?;
        let error = atomic(&b, |w| {
            w.write_all(b"owned")?;
            fs::write(&b, b"other")?;
            Ok(())
        })
        .unwrap_err();
        assert_eq!(d.path().read_dir()?.count(), 1);
        assert_eq!(fs::read(&b)?, b"other");
        drop(error);
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn refuse_dangling_links_and_directory_aliases() -> Result<()> {
        let root = tempfile::tempdir()?;
        let original = root.path().join("real");
        let alias = root.path().join("alias");
        fs::create_dir(&original)?;
        std::os::unix::fs::symlink(&original, &alias)?;
        assert!(
            validate_destinations([
                original.join("file").as_path(),
                alias.join("file").as_path()
            ])
            .is_err()
        );
        let missing = original.join("missing");
        let link = original.join("link");
        std::os::unix::fs::symlink(&missing, &link)?;
        assert!(atomic(&link, |_| Ok(())).is_err());
        assert!(link.is_symlink() && !missing.exists());
        Ok(())
    }
}
