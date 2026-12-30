//! Stable identity for input checks. Compare length and last write time
//! separately: a valid append changes both while keeping the same identity.
use std::{
    fs::{File, Metadata},
    io,
    path::Path,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputIdentity(u64, u64);

/// Obtain the metadata and identity from the same file or stat call.
/// No handle is retained per cached log, tree file or completed job.
pub fn input_metadata(path: &Path) -> io::Result<(Metadata, InputIdentity)> {
    #[cfg(windows)]
    {
        opened_metadata(&File::open(path)?)
    }
    #[cfg(not(windows))]
    {
        Ok(identify(path.metadata()?))
    }
}

pub fn opened_metadata(file: &File) -> io::Result<(Metadata, InputIdentity)> {
    #[cfg(windows)]
    {
        // WSL shares may synthesize creation time from the oldest of the
        // file's timestamps. Even a read then changes it. The file index
        // returned for the actual handle is stable across that first read.
        let info = winapi_util::file::information(file)?;
        let volume = info.volume_serial_number();
        let index = info.file_index();
        let id = if index == 0 {
            // Some network providers do not supply an index. Keep their
            // previous birth-time check instead of treating all files alike.
            InputIdentity(volume, info.creation_time().unwrap_or_default())
        } else {
            InputIdentity(volume, index)
        };
        Ok((file.metadata()?, id))
    }
    #[cfg(not(windows))]
    {
        Ok(identify(file.metadata()?))
    }
}

#[cfg(unix)]
fn identify(meta: Metadata) -> (Metadata, InputIdentity) {
    use std::os::unix::fs::MetadataExt;
    let id = InputIdentity(meta.dev(), meta.ino());
    (meta, id)
}

#[cfg(not(any(windows, unix)))]
fn identify(meta: Metadata) -> (Metadata, InputIdentity) {
    let birth = meta
        .created()
        .ok()
        .and_then(|x| x.duration_since(std::time::SystemTime::UNIX_EPOCH).ok())
        .unwrap_or_default();
    (
        meta,
        InputIdentity(birth.as_secs(), birth.subsec_nanos().into()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn read_and_append_preserve_identity_but_equal_size_replacement_does_not() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("history.trees");
        let old = dir.path().join("saved.trees");
        fs::write(&path, b"one")?;
        let (_, original) = input_metadata(&path)?;
        assert_eq!(fs::read(&path)?, b"one");
        assert_eq!(opened_metadata(&File::open(&path)?)?.1, original);
        assert_eq!(input_metadata(&path)?.1, original);
        use std::io::Write;
        File::options().append(true).open(&path)?.write_all(b"!")?;
        assert_eq!(input_metadata(&path)?.1, original);
        fs::rename(&path, &old)?;
        fs::write(&path, b"two!")?;
        assert_eq!(input_metadata(&old)?.1, original);
        assert_ne!(input_metadata(&path)?.1, original);
        Ok(())
    }
}
