//! One `zyncd` per user: an exclusive `flock` on `$XDG_RUNTIME_DIR/zync/daemon.lock`, held
//! while the daemon runs (the kernel drops it if the process dies).

use std::fs::{File, OpenOptions};
use std::io;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use rustix::fs::{FlockOperation, flock};

#[derive(Debug, thiserror::Error)]
pub enum LockError {
    #[error("another zyncd is already running")]
    Held,
    #[error("could not open the lock file {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

/// Held until dropped.
#[derive(Debug)]
pub struct InstanceLock {
    _file: File,
}

pub fn acquire(path: &Path) -> Result<InstanceLock, LockError> {
    let io_err = |source| LockError::Io {
        path: path.to_owned(),
        source,
    };
    if let Some(dir) = path.parent() {
        zync_core::config::create_private_dir(dir).map_err(io_err)?;
    }
    let file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .map_err(io_err)?;
    match flock(&file, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(InstanceLock { _file: file }),
        Err(rustix::io::Errno::WOULDBLOCK) => Err(LockError::Held),
        Err(err) => Err(io_err(err.into())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_instance_is_refused_until_the_first_ends() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run/zync/daemon.lock");
        let first = acquire(&path).unwrap();
        assert!(matches!(acquire(&path), Err(LockError::Held)));
        drop(first);
        acquire(&path).unwrap();
    }
}
