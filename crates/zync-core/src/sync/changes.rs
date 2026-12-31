//! Applying `changes.list` to the tree (`docs/02-arquitetura.md`, "ChangesPoller").

use crate::account::Account;
use crate::drive::Change;
use crate::store::{ChangeEffects, MY_DRIVE_INODE, SHARED_DRIVES_INODE};

use super::SyncError;

/// `sync_state` key of the changes cursor.
pub const CHANGES_TOKEN_KEY: &str = "changes_page_token";

/// What the kernel must forget after a change (implemented by the FUSE layer).
pub trait KernelCache: Send + Sync {
    /// Attributes and cached data of an inode.
    fn inval_inode(&self, inode: u64);
    /// A name in a directory (removed, renamed or moved away).
    fn inval_entry(&self, parent: u64, name: &str);
}

/// For callers without a mount (CLI, tests).
pub struct NoKernelCache;

impl KernelCache for NoKernelCache {
    fn inval_inode(&self, _inode: u64) {}
    fn inval_entry(&self, _parent: u64, _name: &str) {}
}

/// Fetches and applies every change since the saved cursor. The first call only saves a
/// cursor (listings are already current). The cursor is saved after the last page, so an
/// interrupted poll is simply repeated (applying a change twice is harmless).
pub async fn poll_changes(account: &Account, kernel: &dyn KernelCache) -> Result<usize, SyncError> {
    let store = &account.store;
    let Some(mut token) = store.sync_value(CHANGES_TOKEN_KEY)? else {
        let start = account.drive.changes_start_token().await?;
        store.set_sync_value(CHANGES_TOKEN_KEY, &start)?;
        return Ok(0);
    };
    if store
        .node(MY_DRIVE_INODE)?
        .is_some_and(|node| node.drive_id.is_none())
    {
        // Without the real id, changes at the top of My Drive would not find their folder.
        account.lister.resolve_my_drive().await?;
    }
    let mut applied = 0;
    loop {
        let page = account.drive.changes(&token).await?;
        for change in &page.changes {
            apply(account, kernel, change).await?;
            applied += 1;
        }
        match (page.next_page_token, page.new_start_page_token) {
            (Some(next), _) => token = next,
            (None, Some(start)) => {
                store.set_sync_value(CHANGES_TOKEN_KEY, &start)?;
                return Ok(applied);
            }
            (None, None) => return Ok(applied),
        }
    }
}

async fn apply(
    account: &Account,
    kernel: &dyn KernelCache,
    change: &Change,
) -> Result<(), SyncError> {
    let docs_mode = account.docs_mode;
    let effects = if change.change_type.as_deref() == Some("drive") {
        // A shared drive was added, renamed or removed: list them again on next access.
        account.store.mark_unlisted(SHARED_DRIVES_INODE)?;
        match (&change.drive_id, change.removed) {
            (Some(drive_id), true) => account.store.apply_removal(drive_id, true, docs_mode)?,
            _ => return Ok(()),
        }
    } else {
        match &change.file {
            Some(file) if !change.removed && !file.trashed => {
                let item = account.lister.resolve_under(file).await;
                account
                    .store
                    .apply_update(&item, &file.parents, docs_mode)?
            }
            _ => {
                let Some(id) = change
                    .file_id
                    .as_deref()
                    .or(change.file.as_ref().map(|f| f.id.as_str()))
                else {
                    return Ok(());
                };
                // Trashed items stay in the desktop trash; deleted ones leave it too.
                let permanent = change.removed || change.file.is_none();
                account.store.apply_removal(id, permanent, docs_mode)?
            }
        }
    };
    if !effects.is_empty() {
        tracing::debug!(?effects, "change applied");
    }
    forget(account, kernel, &effects)
}

/// Drops outdated cached bytes and tells the kernel what changed.
pub(super) fn forget(
    account: &Account,
    kernel: &dyn KernelCache,
    effects: &ChangeEffects,
) -> Result<(), SyncError> {
    for drive_id in &effects.stale_content {
        account.content.invalidate(drive_id)?;
        account.export.invalidate(drive_id);
    }
    for (parent, name) in &effects.entries {
        kernel.inval_entry(*parent, name);
    }
    for inode in &effects.inodes {
        kernel.inval_inode(*inode);
    }
    Ok(())
}
