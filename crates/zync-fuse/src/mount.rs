//! Mounting and unmounting.
//!
//! No `auto_unmount`: in `fuser` 0.18 it needs `allow_other`, which the architecture rules
//! out (and `/etc/fuse.conf` does not allow by default). The daemon unmounts on exit
//! (`fusermount3 -u -z`), and a mount left behind by a crash is cleared before mounting.

use std::ffi::OsStr;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, OnceLock, mpsc};
use std::thread;
use std::time::Duration;

use fuser::{BackgroundSession, Config, INodeNo, MountOption, Notifier, SessionACL};
use tokio::runtime::Handle;
use zync_core::account::Account;
use zync_core::mounts::is_mount_point;
use zync_core::sync::KernelCache;

use crate::DriveFs;

/// Threads reading requests from `/dev/fuse` (network work runs on tokio anyway).
const FUSE_THREADS: usize = 4;
/// How long unmounting waits for the FUSE threads. A lazy unmount frees the path at once,
/// but the threads keep serving whoever still uses the mount (a shell sitting inside);
/// past this, the daemon goes on and its exit aborts the connection.
const JOIN_TIMEOUT: Duration = Duration::from_secs(2);

/// Messages leave the path out: it contains the account e-mail, which stays out of
/// logs at `info` and above (`docs/08-convencoes.md`).
#[derive(Debug, thiserror::Error)]
pub enum MountError {
    #[error("the mount point is already in use")]
    Busy(PathBuf),
    #[error("could not prepare the mount point: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("could not mount: {source}")]
    Mount { path: PathBuf, source: io::Error },
}

/// Tells the kernel to forget cached names, attributes and data after remote changes.
#[derive(Default)]
pub struct FuseKernelCache {
    notifier: OnceLock<Notifier>,
}

impl KernelCache for FuseKernelCache {
    fn inval_inode(&self, inode: u64) {
        if let Some(notifier) = self.notifier.get()
            && let Err(err) = notifier.inval_inode(INodeNo(inode), 0, 0)
        {
            // ENOENT: the kernel had nothing cached for it.
            tracing::trace!(%err, inode, "inval_inode");
        }
    }

    fn inval_entry(&self, parent: u64, name: &str) {
        if let Some(notifier) = self.notifier.get()
            && let Err(err) = notifier.inval_entry(INodeNo(parent), OsStr::new(name))
        {
            tracing::trace!(%err, parent, "inval_entry");
        }
    }
}

/// A mounted account. Dropping it unmounts too; prefer [`Mounted::unmount`] to see errors.
pub struct Mounted {
    session: Option<BackgroundSession>,
    mount_point: PathBuf,
    kernel: Arc<FuseKernelCache>,
}

impl Mounted {
    pub fn mount_point(&self) -> &Path {
        &self.mount_point
    }

    /// Kernel cache invalidation, for the changes poller.
    pub fn kernel_cache(&self) -> Arc<FuseKernelCache> {
        Arc::clone(&self.kernel)
    }

    /// Unmounts lazily (`fusermount3 -u -z`) and waits up to [`JOIN_TIMEOUT`] for the
    /// FUSE threads. Blocking: from async code use `spawn_blocking`.
    pub fn unmount(mut self) -> io::Result<()> {
        match self.session.take() {
            Some(session) => unmount_session(session),
            None => Ok(()),
        }
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        if let Some(session) = self.session.take()
            && let Err(err) = unmount_session(session)
        {
            tracing::warn!(%err, "unmount failed");
        }
    }
}

fn unmount_session(session: BackgroundSession) -> io::Result<()> {
    let (done_tx, done_rx) = mpsc::channel();
    thread::Builder::new()
        .name("zync-unmount".into())
        .spawn(move || {
            let _ = done_tx.send(session.umount_and_join());
        })?;
    match done_rx.recv_timeout(JOIN_TIMEOUT) {
        Ok(result) => result,
        Err(_) => {
            tracing::warn!(
                "the mount is still in use; it was detached and closes when the daemon exits"
            );
            Ok(())
        }
    }
}

/// Mounts `account` at `mount_point` (created if missing).
pub fn mount(
    account: Arc<Account>,
    mount_point: &Path,
    runtime: Handle,
) -> Result<Mounted, MountError> {
    let io_err = |source| MountError::Io {
        path: mount_point.to_owned(),
        source,
    };
    clean_stale_mount(mount_point).map_err(io_err)?;
    fs::create_dir_all(mount_point).map_err(io_err)?;
    if is_mount_point(mount_point).map_err(io_err)? {
        return Err(MountError::Busy(mount_point.to_owned()));
    }
    let mut config = Config::default();
    config.mount_options = vec![
        MountOption::FSName("zync".into()),
        MountOption::Subtype("zync".into()),
        MountOption::DefaultPermissions,
        MountOption::NoAtime,
    ];
    config.acl = SessionACL::Owner;
    config.n_threads = Some(FUSE_THREADS);
    let session = fuser::spawn_mount(DriveFs::new(account, runtime), mount_point, &config)
        .map_err(|source| MountError::Mount {
            path: mount_point.to_owned(),
            source,
        })?;
    let kernel = Arc::new(FuseKernelCache::default());
    let _ = kernel.notifier.set(session.notifier());
    Ok(Mounted {
        session: Some(session),
        mount_point: mount_point.to_owned(),
        kernel,
    })
}

/// A FUSE mount whose process died answers `ENOTCONN`; detach it so the path is usable.
pub fn clean_stale_mount(mount_point: &Path) -> io::Result<()> {
    let not_connected = rustix::io::Errno::NOTCONN.raw_os_error();
    match fs::metadata(mount_point) {
        Err(err) if err.raw_os_error() == Some(not_connected) => {
            tracing::warn!("clearing a mount left behind by a previous run");
            let status = Command::new("fusermount3")
                .arg("-u")
                .arg("-z")
                .arg(mount_point)
                .status()?;
            if status.success() {
                Ok(())
            } else {
                Err(io::Error::other(format!(
                    "fusermount3 -u -z exited with {status}"
                )))
            }
        }
        _ => Ok(()),
    }
}
