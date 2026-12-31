//! `Lister`: lists Drive folders on demand and reconciles the store.
//!
//! A directory never listed is listed before it is used. One listed long ago is served as
//! it is and listed again in the background, so browsing never waits for the network
//! (and works offline) once a folder has been seen.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::runtime::Handle;

use super::SyncError;
use crate::config::DocsMode;
use crate::docs::doc_url;
use crate::drive::{DriveClient, File, MY_DRIVE_ROOT, mime};
use crate::store::{ListingChanges, MY_DRIVE_INODE, Node, NodeKind, RemoteItem, Store};
use crate::time::{millis, now_ms};

/// Levels walked up when looking for shortcut cycles.
const MAX_DEPTH: usize = 512;

/// A directory listed longer ago than this is listed again (in the background).
pub const LISTING_MAX_AGE: Duration = Duration::from_secs(10 * 60);

#[derive(Clone)]
pub struct Lister {
    inner: Arc<Inner>,
}

struct Inner {
    drive: DriveClient,
    store: Arc<Store>,
    docs_mode: DocsMode,
    runtime: Handle,
    /// One listing per directory at a time; latecomers wait and reuse its result.
    locks: Mutex<HashMap<u64, Arc<tokio::sync::Mutex<()>>>>,
}

impl Lister {
    /// Must be called inside a tokio runtime (background listings run on it).
    pub fn new(drive: DriveClient, store: Arc<Store>, docs_mode: DocsMode) -> Self {
        Self {
            inner: Arc::new(Inner {
                drive,
                store,
                docs_mode,
                runtime: Handle::current(),
                locks: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn docs_mode(&self) -> DocsMode {
        self.inner.docs_mode
    }

    /// Records the real id of "My Drive", which `parents` and changes refer to.
    pub async fn resolve_my_drive(&self) -> Result<(), SyncError> {
        let root = self.inner.drive.root_folder().await?;
        self.inner.store.set_drive_id(MY_DRIVE_INODE, &root.id)?;
        Ok(())
    }

    /// The directory has no listing yet: using it has to wait for Drive.
    pub fn needs_listing(&self, node: &Node) -> bool {
        lists_remotely(node) && node.listed_at.is_none()
    }

    fn is_stale(&self, node: &Node) -> bool {
        let max_age = millis(LISTING_MAX_AGE);
        lists_remotely(node)
            && node
                .listed_at
                .is_some_and(|listed| now_ms().saturating_sub(listed) >= max_age)
    }

    /// Lists an old listing again in the background (at most one at a time per folder).
    pub fn refresh_if_stale(&self, node: &Node) {
        if !self.is_stale(node) {
            return;
        }
        let lock = self.lock_for(node.inode);
        let (this, node) = (self.clone(), node.clone());
        self.inner.runtime.spawn(async move {
            let Ok(_guard) = lock.try_lock() else { return };
            if let Err(err) = this.list(&node).await {
                tracing::debug!(%err, inode = node.inode, "background listing failed");
            }
        });
    }

    /// Waits for a first listing; an old one is refreshed in the background.
    pub async fn ensure_listed(&self, inode: u64) -> Result<(), SyncError> {
        let node = self.node(inode)?;
        if !self.needs_listing(&node) {
            self.refresh_if_stale(&node);
            return Ok(());
        }
        let lock = self.lock_for(inode);
        let _guard = lock.lock().await;
        let node = self.node(inode)?;
        if self.needs_listing(&node) {
            self.list(&node).await?;
        }
        Ok(())
    }

    /// Lists the directory now and reconciles its children.
    pub async fn list(&self, node: &Node) -> Result<ListingChanges, SyncError> {
        let started = now_ms();
        let drive = &self.inner.drive;
        let items = match node.kind {
            NodeKind::Root | NodeKind::File | NodeKind::GDoc | NodeKind::Shortcut => {
                return Ok(ListingChanges::default());
            }
            NodeKind::SharedDrives => drive
                .shared_drives()
                .await?
                .into_iter()
                .map(|shared| {
                    let created = shared
                        .created_time
                        .map_or(0, |time| time.timestamp_millis());
                    RemoteItem {
                        drive_id: shared.id.clone(),
                        name: shared.name,
                        kind: NodeKind::SharedDrive,
                        mime: mime::FOLDER.into(),
                        size: 0,
                        mtime_ms: created,
                        ctime_ms: created,
                        md5: None,
                        version: None,
                        target_id: None,
                        shared_drive: Some(shared.id),
                        link: None,
                        writable: shared
                            .capabilities
                            .and_then(|caps| caps.can_add_children)
                            .unwrap_or(true),
                    }
                })
                .collect(),
            NodeKind::SharedWithMe => self.resolve_all(&drive.list_shared_with_me().await?).await,
            NodeKind::Folder | NodeKind::SharedDrive if node.remote_id().is_none() => {
                // Made here and not on Drive yet, or the desktop trash: nothing to list.
                return Ok(ListingChanges::default());
            }
            NodeKind::MyDrive | NodeKind::Folder | NodeKind::SharedDrive => {
                let id = node.remote_id().unwrap_or(MY_DRIVE_ROOT);
                let files = drive.list_folder(id, node.shared_drive.as_deref()).await?;
                let mut items = self.resolve_all(&files).await;
                self.break_cycles(node, &files, &mut items);
                items
            }
        };
        let changes =
            self.inner
                .store
                .replace_children(node.inode, &items, self.inner.docs_mode, started)?;
        tracing::debug!(
            inode = node.inode,
            items = items.len(),
            ?changes,
            "directory listed"
        );
        Ok(changes)
    }

    /// A folder shortcut to the folder being listed or to one of its ancestors would make
    /// an endless tree for `find` and indexers: it is shown as an empty file instead, like a
    /// shortcut whose target cannot be reached.
    fn break_cycles(&self, node: &Node, files: &[File], items: &mut [RemoteItem]) {
        if !items.iter().any(is_folder_shortcut) {
            return;
        }
        let mut ancestors = HashSet::new();
        self.collect_ancestors(node, &mut ancestors);
        for (item, file) in items.iter_mut().zip(files) {
            if loops_into(item, &ancestors) {
                tracing::debug!(
                    inode = node.inode,
                    "folder shortcut to an ancestor shown as a file"
                );
                *item = RemoteItem::from_file(file);
            }
        }
    }

    /// The Drive ids of `node` and of the folders above it.
    fn collect_ancestors(&self, node: &Node, ids: &mut HashSet<String>) {
        if let Some(id) = node.remote_id() {
            ids.insert(id.to_owned());
        }
        let mut parent = node.parent;
        // Bounded: a corrupt tree must not hang the listing.
        for _ in 1..MAX_DEPTH {
            let Some(at) = parent.and_then(|inode| self.inner.store.node(inode).ok().flatten())
            else {
                break;
            };
            if let Some(id) = at.remote_id() {
                ids.insert(id.to_owned());
            }
            parent = at.parent;
        }
    }

    /// [`Lister::resolve`] for an item arriving by a change: a folder shortcut to one of
    /// the file's parents or to a folder above them becomes an empty file.
    pub async fn resolve_under(&self, file: &File) -> RemoteItem {
        let item = self.resolve(file).await;
        if !is_folder_shortcut(&item) {
            return item;
        }
        let mut ancestors = HashSet::new();
        for parent in &file.parents {
            ancestors.insert(parent.clone());
            for node in self
                .inner
                .store
                .nodes_with_drive_id(parent)
                .unwrap_or_default()
            {
                self.collect_ancestors(&node, &mut ancestors);
            }
        }
        if loops_into(&item, &ancestors) {
            tracing::debug!("folder shortcut to an ancestor shown as a file");
            return RemoteItem::from_file(file);
        }
        item
    }

    async fn resolve_all(&self, files: &[File]) -> Vec<RemoteItem> {
        let mut items = Vec::with_capacity(files.len());
        for file in files {
            items.push(self.resolve(file).await);
        }
        items
    }

    /// A listed item as it should appear: a shortcut takes the kind and content of its
    /// target (folders are listed by the target id), or stays an empty file when the
    /// target cannot be reached.
    async fn resolve(&self, file: &File) -> RemoteItem {
        let item = RemoteItem::from_file(file);
        let Some(details) = file
            .shortcut_details
            .as_ref()
            .filter(|_| file.is_shortcut())
        else {
            return item;
        };
        let target_mime = details.target_mime_type.clone().unwrap_or_default();
        let target_id = details.target_id.clone();
        if target_mime == mime::FOLDER {
            return RemoteItem {
                kind: NodeKind::Folder,
                mime: target_mime,
                target_id: Some(target_id),
                ..item
            };
        }
        if mime::is_google_doc(&target_mime) {
            let link = Some(doc_url(&target_mime, &target_id));
            return RemoteItem {
                kind: NodeKind::GDoc,
                mime: target_mime,
                target_id: Some(target_id),
                link,
                ..item
            };
        }
        match self.inner.drive.get_file(&target_id).await {
            Ok(target) if !target.trashed => RemoteItem {
                kind: NodeKind::File,
                mime: target.mime_type,
                size: target.size.unwrap_or(0),
                mtime_ms: target
                    .modified_time
                    .map_or(item.mtime_ms, |time| time.timestamp_millis()),
                md5: target.md5_checksum,
                version: target.version,
                target_id: Some(target.id),
                ..item
            },
            Ok(_) => item,
            Err(err) => {
                tracing::debug!(%err, "shortcut target not reachable");
                item
            }
        }
    }

    fn lock_for(&self, inode: u64) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self
            .inner
            .locks
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        Arc::clone(locks.entry(inode).or_default())
    }

    fn node(&self, inode: u64) -> Result<Node, SyncError> {
        self.inner
            .store
            .node(inode)?
            .ok_or(SyncError::NoSuchNode(inode))
    }
}

/// A shortcut to a folder, listed as a folder by its target id.
fn is_folder_shortcut(item: &RemoteItem) -> bool {
    item.kind == NodeKind::Folder && item.target_id.is_some()
}

/// A folder shortcut whose target is one of `ancestors`: following it would never end.
fn loops_into(item: &RemoteItem, ancestors: &HashSet<String>) -> bool {
    item.kind == NodeKind::Folder
        && item
            .target_id
            .as_ref()
            .is_some_and(|target| ancestors.contains(target))
}

/// Directories whose children come from a Drive listing: not the account root, nor folders
/// that only exist here (created and not yet on Drive, or the desktop trash).
fn lists_remotely(node: &Node) -> bool {
    match node.kind {
        NodeKind::Folder | NodeKind::SharedDrive => node.remote_id().is_some(),
        kind => kind.is_listable(),
    }
}
