//! Everything one mounted account needs, wired together.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::{Notify, broadcast};

use crate::Email;
use crate::cache::{CacheBudget, CacheError, ContentStore, ExportStore, Staging};
use crate::config::{DeleteMode, DocsMode};
use crate::drive::DriveClient;
use crate::paths::Paths;
use crate::store::{Node, ROOT_INODE, Store, StoreError};
use crate::sync::{Lister, SyncError};
use crate::transfers::Transfers;

/// How long after the last write a file waits before its upload starts.
pub const UPLOAD_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AccountOptions {
    pub docs_mode: DocsMode,
    pub delete_mode: DeleteMode,
    /// Debounce before an upload ([`UPLOAD_DELAY`]; tests use zero).
    pub upload_delay: Duration,
}

impl Default for AccountOptions {
    fn default() -> Self {
        Self {
            docs_mode: DocsMode::Shortcut,
            delete_mode: DeleteMode::Trash,
            upload_delay: UPLOAD_DELAY,
        }
    }
}

/// What the user should hear about; the daemon turns these into the activity list and
/// D-Bus signals. Paths are relative to the account folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncEvent {
    /// The file changed on Drive and here: the local version was saved as `copy`.
    Conflict { path: String, copy: String },
    /// A local change reached Drive, or an offline file finished downloading. `action` is
    /// a code of [`crate::dbus::actions`].
    Done { action: &'static str, path: String },
    /// A queued change failed in a way retrying soon will not fix. `code` is a code of
    /// [`crate::dbus::codes`].
    Failed {
        /// What was being done ([`crate::dbus::actions`]).
        action: &'static str,
        path: String,
        code: &'static str,
        detail: String,
    },
}

/// Files open for writing, by inode: their upload waits until the last one closes.
#[derive(Default)]
pub struct Writers {
    open: Mutex<HashMap<u64, usize>>,
}

impl Writers {
    pub fn lock(&self) -> MutexGuard<'_, HashMap<u64, usize>> {
        self.open
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn add(&self, inode: u64) {
        *self.lock().entry(inode).or_default() += 1;
    }

    /// Returns how many writers are left.
    pub fn remove(&self, inode: u64) -> usize {
        let mut open = self.lock();
        let left = open.get(&inode).map_or(0, |count| count.saturating_sub(1));
        if left == 0 {
            open.remove(&inode);
        } else {
            open.insert(inode, left);
        }
        left
    }

    pub fn count(&self, inode: u64) -> usize {
        self.lock().get(&inode).copied().unwrap_or(0)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AccountError {
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Cache(#[from] CacheError),
}

/// Why a path inside the account folder could not be resolved.
#[derive(Debug, thiserror::Error)]
pub enum PathError {
    #[error("not found: {0}")]
    NotFound(String),
    #[error("not a folder: {0}")]
    NotADirectory(String),
    #[error(transparent)]
    Sync(#[from] SyncError),
}

pub struct Account {
    pub email: Email,
    pub docs_mode: DocsMode,
    /// `delete_mode = "permanent"`; may change while mounted.
    permanent_delete: AtomicBool,
    pub upload_delay: Duration,
    pub drive: DriveClient,
    pub store: Arc<Store>,
    pub lister: Lister,
    pub content: ContentStore,
    pub export: ExportStore,
    /// Content of new and edited files until Drive has it.
    pub staging: Staging,
    pub writers: Writers,
    /// Wakes the upload worker (a writer closed, something was queued).
    pub uploads: Notify,
    /// The last upload failed because the Drive storage is full.
    pub quota_full: AtomicBool,
    pub events: broadcast::Sender<SyncEvent>,
    /// Uploads and offline downloads in progress.
    pub transfers: Transfers,
}

impl Account {
    /// Opens the account database and cache directories. Must run inside a tokio runtime.
    pub fn open(
        paths: &Paths,
        email: Email,
        drive: DriveClient,
        options: AccountOptions,
        budget: Arc<CacheBudget>,
    ) -> Result<Self, AccountError> {
        let docs_mode = options.docs_mode;
        let store = Arc::new(Store::open(&paths.meta_db(&email))?);
        let content = ContentStore::new(
            &paths.content_dir(&email),
            drive.clone(),
            Arc::clone(&store),
            budget,
        )?;
        let export = ExportStore::new(&paths.export_dir(&email), drive.clone())?;
        let staging = Staging::new(&paths.staging_dir(&email))?;
        let lister = Lister::new(drive.clone(), Arc::clone(&store), docs_mode);
        Ok(Self {
            email,
            docs_mode,
            permanent_delete: AtomicBool::new(options.delete_mode == DeleteMode::Permanent),
            upload_delay: options.upload_delay,
            drive,
            store,
            lister,
            content,
            export,
            staging,
            writers: Writers::default(),
            uploads: Notify::new(),
            quota_full: AtomicBool::new(false),
            events: broadcast::channel(256).0,
            transfers: Transfers::default(),
        })
    }

    pub fn delete_mode(&self) -> DeleteMode {
        if self.permanent_delete.load(Ordering::Relaxed) {
            DeleteMode::Permanent
        } else {
            DeleteMode::Trash
        }
    }

    pub fn set_delete_mode(&self, mode: DeleteMode) {
        self.permanent_delete
            .store(mode == DeleteMode::Permanent, Ordering::Relaxed);
    }

    /// Tells listeners (the daemon); nobody listening is fine.
    pub fn emit(&self, event: SyncEvent) {
        let _ = self.events.send(event);
    }

    /// Node at `path`, relative to the account folder (`My Drive/Projetos`), listing the
    /// folders on the way when needed.
    pub async fn resolve_path(&self, path: &str) -> Result<Node, PathError> {
        let segments: Vec<&str> = path
            .split('/')
            .filter(|part| !part.is_empty() && *part != ".")
            .collect();
        let mut node = self
            .store
            .node(ROOT_INODE)
            .map_err(SyncError::from)?
            .ok_or(SyncError::NoSuchNode(ROOT_INODE))?;
        for (index, segment) in segments.iter().enumerate() {
            if !node.kind.is_dir() {
                return Err(PathError::NotADirectory(segments[..index].join("/")));
            }
            self.lister.ensure_listed(node.inode).await?;
            node = self
                .store
                .child(node.inode, segment)
                .map_err(SyncError::from)?
                .ok_or_else(|| PathError::NotFound(segments[..=index].join("/")))?;
        }
        Ok(node)
    }
}
