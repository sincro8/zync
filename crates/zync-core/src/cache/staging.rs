//! Local content of new and edited files, one file per inode:
//! `~/.local/share/zync/<email>/staging/<inode>`. It lives outside the cache directory
//! (which may be wiped) because Drive does not have these bytes yet (ADR 0010).

use std::collections::HashSet;
use std::fs::{self, File as StdFile, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::{CacheError, io_err};
use crate::config::create_private_dir;
use crate::time::millis;

pub struct Staging {
    dir: PathBuf,
}

/// Identifies a version of a staging file: size, modification and change time (any
/// write, truncate or `utimes` changes it).
pub fn marker(meta: &Metadata) -> String {
    format!(
        "{}:{}.{}:{}.{}",
        meta.len(),
        meta.mtime(),
        meta.mtime_nsec(),
        meta.ctime(),
        meta.ctime_nsec()
    )
}

/// Modification time in Unix milliseconds.
pub fn mtime_ms(meta: &Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, millis)
}

impl Staging {
    pub fn new(dir: &Path) -> Result<Self, CacheError> {
        create_private_dir(dir).map_err(io_err(dir))?;
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    pub fn path(&self, inode: u64) -> PathBuf {
        self.dir.join(inode.to_string())
    }

    pub fn metadata(&self, inode: u64) -> Option<Metadata> {
        fs::metadata(self.path(inode)).ok()
    }

    /// Opens for reading and writing, creating it empty when missing.
    pub fn open(&self, inode: u64, truncate: bool) -> Result<StdFile, CacheError> {
        let path = self.path(inode);
        OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(truncate)
            .mode(0o600)
            .open(&path)
            .map_err(io_err(&path))
    }

    /// Opens for reading, if it exists.
    pub fn open_read(&self, inode: u64) -> Option<StdFile> {
        StdFile::open(self.path(inode)).ok()
    }

    /// A fresh staging file with the bytes of `from` (a complete cached file). On btrfs
    /// and XFS the copy shares extents with the cache.
    pub fn copy_from(&self, inode: u64, from: &Path) -> Result<StdFile, CacheError> {
        let path = self.path(inode);
        let partial = self.dir.join(format!("{inode}.partial"));
        fs::copy(from, &partial).map_err(io_err(&path))?;
        fs::rename(&partial, &path).map_err(io_err(&path))?;
        self.open(inode, false)
    }

    pub fn remove(&self, inode: u64) {
        match fs::remove_file(self.path(inode)) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => tracing::warn!(%err, inode, "could not remove a staging file"),
        }
    }

    /// Removes staging files of nodes that no longer need one. Returns how many.
    pub fn sweep(&self, keep: &HashSet<u64>) -> usize {
        let Ok(entries) = fs::read_dir(&self.dir) else {
            return 0;
        };
        let mut removed = 0;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else { continue };
            // A `.partial` copy is never wanted: its name does not parse.
            let wanted = name.parse::<u64>().is_ok_and(|inode| keep.contains(&inode));
            if !wanted && fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
        removed
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    #[test]
    fn markers_change_with_writes_and_sweep_keeps_what_is_wanted() {
        let dir = tempfile::tempdir().unwrap();
        let staging = Staging::new(dir.path()).unwrap();
        let mut file = staging.open(7, true).unwrap();
        let before = marker(&staging.metadata(7).unwrap());
        file.write_all(b"abc").unwrap();
        let after = marker(&staging.metadata(7).unwrap());
        assert_ne!(before, after);
        staging.open(8, true).unwrap();
        fs::write(dir.path().join("9.partial"), b"x").unwrap();
        assert_eq!(staging.sweep(&HashSet::from([7])), 2);
        assert!(staging.metadata(7).is_some());
        assert!(staging.metadata(8).is_none());
    }
}
