//! Offline folders (`pins`): everything under a pinned folder is downloaded and kept, and
//! new files that show up there follow. Driven by the `pins` table, so the CLI (and the
//! D-Bus interface in M5) only has to record the wish.

use std::collections::HashSet;
use std::time::Duration;

use crate::account::{Account, SyncEvent};
use crate::cache::{CHUNK_SIZE, CacheError, FileRef};
use crate::dbus::actions;
use crate::docs::is_exported;
use crate::store::NodeKind;
use crate::transfers::Direction;

/// How often the progress of an offline download is sampled.
const PROGRESS_TICK: Duration = Duration::from_millis(500);

use super::SyncError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PinReport {
    /// Files under pinned folders.
    pub files: usize,
    /// Of those, fully on disk.
    pub complete: usize,
    /// Bytes of those files.
    pub bytes: u64,
}

/// Walks every pinned folder, downloads what is missing and leaves exactly the files under
/// pins marked as pinned in the cache. Folders never listed are listed on the way.
pub async fn reconcile_pins(account: &Account) -> Result<PinReport, SyncError> {
    let store = &account.store;
    let mut report = PinReport::default();
    let mut wanted = HashSet::new();
    for pin in store.pins()? {
        let mut queue = vec![pin];
        while let Some(inode) = queue.pop() {
            let Some(node) = store.node(inode)? else {
                continue;
            };
            if node.kind.is_dir() {
                if let Err(err) = account.lister.ensure_listed(inode).await {
                    tracing::warn!(%err, inode, "could not list a pinned folder");
                    continue;
                }
                queue.extend(store.children(inode)?.into_iter().map(|child| child.inode));
                continue;
            }
            if node.kind == NodeKind::GDoc && is_exported(&node, account.docs_mode) {
                if let (Some(id), Some(mime)) = (node.remote_id(), node.mime.as_deref())
                    && let Err(err) = account.export.ensure(id, mime, &node.content_tag()).await
                {
                    tracing::warn!(%err, inode, "could not export a pinned document");
                }
                continue;
            }
            let Some(file) = FileRef::of(&node) else {
                continue;
            };
            report.files += 1;
            report.bytes += file.size;
            if !wanted.insert(file.drive_id.clone()) {
                continue;
            }
            account.content.pin(&file)?;
            let (cached, chunks) = account.content.cached_chunks(&file)?;
            let result = if cached < chunks {
                let path = store.path_of(inode)?.unwrap_or_default();
                let result = download(account, &file, path.clone()).await;
                if result.is_ok() {
                    account.emit(SyncEvent::Done {
                        action: actions::DOWNLOADED,
                        path,
                    });
                }
                result
            } else {
                Ok(())
            };
            match result {
                Ok(()) => report.complete += 1,
                Err(err) => tracing::warn!(%err, inode, "could not download a pinned file"),
            }
            account.content.close_idle(&file.drive_id);
        }
    }
    store.set_pinned_set(&wanted)?;
    Ok(report)
}

/// Downloads what is missing of an offline file, listed as a transfer meanwhile.
async fn download(account: &Account, file: &FileRef, path: String) -> Result<(), CacheError> {
    let progress = account.transfers.start(path, Direction::Down, file.size);
    let downloading = account.content.ensure_complete(file);
    tokio::pin!(downloading);
    let mut tick = tokio::time::interval(PROGRESS_TICK);
    loop {
        tokio::select! {
            result = &mut downloading => return result,
            _ = tick.tick() => {
                if let Ok((cached, _)) = account.content.cached_chunks(file) {
                    progress.set_done((cached * CHUNK_SIZE).min(file.size));
                }
            }
        }
    }
}
