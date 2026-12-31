//! Writing through the mount (M4, ADR 0010): the file system calls these, they change the
//! tree and the staging files at once and queue what Drive needs; the upload worker
//! (`sync::upload`) sends it.

use std::fs::File as StdFile;
use std::io;
use std::sync::atomic::Ordering;
use std::time::{Duration, UNIX_EPOCH};

use crate::account::Account;
use crate::cache::staging::{marker, mtime_ms};
use crate::cache::{CacheError, FileRef};
use crate::store::{LocalError, LocalOptions, LocalState, Node, StoreError, Zone};
use crate::sync::SyncError;
use crate::time::{millis, now_ms};

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    #[error(transparent)]
    Local(#[from] LocalError),
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error(transparent)]
    Sync(#[from] SyncError),
    #[error("local file error: {0}")]
    Io(#[from] io::Error),
    #[error("the Drive storage is full")]
    QuotaExceeded,
}

impl From<StoreError> for WriteError {
    fn from(err: StoreError) -> Self {
        WriteError::Local(LocalError::Store(err))
    }
}

/// A new or edited file whose content may live in a staging file.
fn may_have_staging(node: &Node) -> bool {
    node.state.may_be_staged() && !node.kind.is_dir()
}

impl Account {
    pub fn local_options(&self) -> LocalOptions {
        let now = now_ms();
        let delay = millis(self.upload_delay);
        LocalOptions {
            docs_mode: self.docs_mode,
            delete_mode: self.delete_mode(),
            now_ms: now,
            upload_at: now.saturating_add(delay),
        }
    }

    /// New content for Drive is refused while the storage is known to be full.
    fn check_quota(&self, inode: u64) -> Result<(), WriteError> {
        if self.quota_full.load(Ordering::Relaxed) && self.store.zone(inode)? == Zone::Drive {
            return Err(WriteError::QuotaExceeded);
        }
        Ok(())
    }

    /// `create(2)`: the new file and its staging file, open for writing. The caller must
    /// call [`Account::release_writer`] when the handle closes.
    pub fn create_file(
        &self,
        parent: u64,
        name: &str,
        uid: u32,
    ) -> Result<(Node, StdFile), WriteError> {
        self.check_quota(parent)?;
        let node = self
            .store
            .create_node(parent, name, false, uid, &self.local_options())?;
        self.writers.add(node.inode);
        match self.staging.open(node.inode, true) {
            Ok(file) => Ok((node, file)),
            Err(err) => {
                self.release_writer(node.inode);
                Err(err.into())
            }
        }
    }

    /// "Tentar novamente": the failed changes waiting for their next attempt go now.
    pub fn retry_uploads(&self) -> Result<usize, StoreError> {
        let changed = self.store.retry_failed_ops(now_ms())?;
        self.uploads.notify_one();
        Ok(changed)
    }

    /// `mkdir(2)`.
    pub fn make_dir(&self, parent: u64, name: &str, uid: u32) -> Result<Node, WriteError> {
        let node = self
            .store
            .create_node(parent, name, true, uid, &self.local_options())?;
        self.uploads.notify_one();
        Ok(node)
    }

    /// Opens an existing file for writing. Unless `truncate`, a file not yet edited here
    /// is downloaded whole and copied to its staging file first. The caller must call
    /// [`Account::release_writer`] when the handle closes.
    pub async fn open_for_write(&self, inode: u64, truncate: bool) -> Result<StdFile, WriteError> {
        self.check_quota(inode)?;
        let before = self.store.begin_write(inode, &self.local_options())?;
        self.writers.add(inode);
        let prepared = self.prepare_staging(&before, truncate).await;
        if prepared.is_err() {
            self.release_writer(inode);
        }
        prepared
    }

    async fn prepare_staging(&self, before: &Node, truncate: bool) -> Result<StdFile, WriteError> {
        let inode = before.inode;
        let reuse = match before.state {
            LocalState::PendingCreate | LocalState::Local => true,
            LocalState::Dirty => self.staging.metadata(inode).is_some(),
            _ => false,
        };
        if reuse || truncate {
            return Ok(self.staging.open(inode, truncate)?);
        }
        let Some(file) = FileRef::of(before) else {
            return Ok(self.staging.open(inode, true)?);
        };
        // Held open so the cached copy cannot be evicted while it is copied.
        self.content.open(&file)?;
        let copied = async {
            self.content.ensure_complete(&file).await?;
            let source = self
                .content
                .complete_path(&file)?
                .ok_or(CacheError::ShortBody)?;
            self.staging.copy_from(inode, &source)
        }
        .await;
        self.content.release(&file.drive_id);
        let staged = copied?;
        // Drive already has exactly these bytes: closing without a write uploads nothing.
        self.store
            .set_uploaded_marker(inode, &marker(&staged.metadata()?))?;
        Ok(staged)
    }

    /// A handle opened for writing closed: the upload waits [`Account::upload_delay`] from
    /// now (or for the last writer).
    pub fn release_writer(&self, inode: u64) {
        self.writers.remove(inode);
        self.release_writer_meta(inode);
    }

    /// `truncate(2)` without an open handle.
    pub async fn truncate(&self, inode: u64, size: u64) -> Result<(), WriteError> {
        let file = self.open_for_write(inode, size == 0).await?;
        let result = file.set_len(size);
        drop(file);
        self.release_writer(inode);
        Ok(result?)
    }

    /// `utimes(2)`: a file with local content gets the time on its staging file (sent with
    /// the upload); any other only on Drive's `modifiedTime`.
    pub fn set_mtime(&self, inode: u64, mtime_ms_value: i64) -> Result<(), WriteError> {
        let node = self.store.node(inode)?.ok_or(LocalError::NotFound)?;
        if may_have_staging(&node) && self.staging.metadata(inode).is_some() {
            let file = self.staging.open(inode, false)?;
            let millis = u64::try_from(mtime_ms_value).unwrap_or(0);
            file.set_modified(UNIX_EPOCH + Duration::from_millis(millis))?;
            if node.state != LocalState::Local {
                self.store.begin_write(inode, &self.local_options())?;
            }
            self.release_writer_meta(inode);
        } else {
            self.store
                .set_mtime(inode, mtime_ms_value, &self.local_options())?;
            self.uploads.notify_one();
        }
        Ok(())
    }

    /// Records size and time of a staging file without a writer having been counted.
    fn release_writer_meta(&self, inode: u64) {
        if let Some(meta) = self.staging.metadata(inode)
            && let Err(err) = self.store.finish_write(
                inode,
                meta.len(),
                mtime_ms(&meta),
                self.local_options().upload_at,
            )
        {
            tracing::warn!(%err, inode, "could not record a write");
        }
        self.uploads.notify_one();
    }

    /// `rename(2)`.
    pub fn rename(
        &self,
        parent: u64,
        name: &str,
        new_parent: u64,
        new_name: &str,
        no_replace: bool,
    ) -> Result<(), WriteError> {
        let outcome = self.store.rename_node(
            parent,
            name,
            new_parent,
            new_name,
            no_replace,
            &self.local_options(),
        )?;
        self.discard_staging(outcome.discard);
        Ok(())
    }

    /// `unlink(2)`. An open handle keeps working on what it had.
    pub fn unlink(&self, parent: u64, name: &str) -> Result<(), WriteError> {
        let outcome = self
            .store
            .unlink_node(parent, name, false, &self.local_options())?;
        self.discard_staging(outcome.discard);
        Ok(())
    }

    /// `rmdir(2)`: a Drive folder never listed is listed first, to know it is empty.
    pub async fn rmdir(&self, parent: u64, name: &str) -> Result<(), WriteError> {
        if let Some(dir) = self.store.child(parent, name)?
            && self.lister.needs_listing(&dir)
            && dir.remote_id().is_some()
        {
            self.lister.ensure_listed(dir.inode).await?;
        }
        let outcome = self
            .store
            .unlink_node(parent, name, true, &self.local_options())?;
        self.discard_staging(outcome.discard);
        Ok(())
    }

    /// Removes the staging files a change made useless and wakes the upload worker.
    fn discard_staging(&self, inodes: Vec<u64>) {
        for inode in inodes {
            self.staging.remove(inode);
        }
        self.uploads.notify_one();
    }

    /// The local content of a new or edited file, for reading.
    pub fn staged_file(&self, node: &Node) -> Option<StdFile> {
        if may_have_staging(node) {
            self.staging.open_read(node.inode)
        } else {
            None
        }
    }

    /// Size and modification time (Unix ms) of a file with local content.
    pub fn staged_attr(&self, node: &Node) -> Option<(u64, i64)> {
        if !may_have_staging(node) {
            return None;
        }
        let meta = self.staging.metadata(node.inode)?;
        Some((meta.len(), mtime_ms(&meta)))
    }

    /// Removes staging files nothing refers to (left by a crash). Run before mounting.
    pub fn sweep_staging(&self) -> Result<usize, StoreError> {
        let keep = self.store.staged_inodes()?;
        Ok(self.staging.sweep(&keep))
    }
}
