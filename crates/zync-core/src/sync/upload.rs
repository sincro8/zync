//! The upload worker (`docs/02-arquitetura.md`, "UploadWorker"; ADR 0010): runs the queued
//! operations of one account, oldest first, one at a time.
//!
//! - Operations of one node run in order; a file or folder waits for its folder to reach
//!   Drive; an upload waits until the last writer closes the file.
//! - Content goes up with resumable uploads (8 MiB requests). The session is saved, so an
//!   upload cut by a restart continues where Drive stopped.
//! - Before uploading a new version, the Drive version is compared with the one the local
//!   edits started from (`md5`). If Drive changed meanwhile, the local file is uploaded as
//!   `name (conflicted copy YYYY-MM-DD).ext` and the node goes back to Drive's version.
//! - Whatever changed while the request was out (more writes, a rename, a delete) is
//!   checked when it returns, so nothing done meanwhile is lost.

use std::collections::HashSet;
use std::fs::File as StdFile;
use std::os::unix::fs::FileExt;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Duration;

use chrono::{DateTime, Utc};
use tokio::sync::watch;

use super::SyncError;
use super::changes::{KernelCache, forget};
use crate::account::{Account, SyncEvent};
use crate::cache::FileRef;
use crate::cache::staging::marker;
use crate::dbus::{actions, codes};
use crate::drive::{DriveError, File, FilePatch, NewFile, UploadProgress, is_transient};
use crate::store::{
    ChangeEffects, LocalState, MY_DRIVE_INODE, Node, NodeKind, OpKind, OpPayload, QueuedOp,
    RemoteItem, Store, StoreError, Zone, conflict_copy_name, content_tag,
};
use crate::time::{millis, now_ms};
use crate::transfers::{Direction, TransferGuard};

const FIRST_OP_BACKOFF: Duration = Duration::from_secs(30);
/// Longest wait after network errors, so uploads resume soon after the network is back.
const MAX_OP_BACKOFF: Duration = Duration::from_secs(2 * 60);
/// Wait after errors that retrying soon will not fix (permission, quota).
const STUCK_OP_BACKOFF: Duration = Duration::from_secs(10 * 60);
/// The worker looks at the queue at least this often.
const IDLE_WAKE: Duration = Duration::from_secs(60);
/// Bound on one pass, against an operation that keeps coming back.
const MAX_PER_PASS: usize = 10_000;

/// What an upload session writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    /// A new version of the node's Drive file.
    Update,
    /// A new Drive file (a new local file, or one Drive no longer has).
    Create,
    /// A copy next to a file that changed on Drive since the local edits began.
    Conflict,
}

impl Target {
    fn as_str(self) -> &'static str {
        match self {
            Target::Update => "update",
            Target::Create => "create",
            Target::Conflict => "conflict",
        }
    }

    fn parse(value: Option<&str>) -> Self {
        match value {
            Some("create") => Target::Create,
            Some("conflict") => Target::Conflict,
            _ => Target::Update,
        }
    }
}

fn backoff(attempts: u32) -> Duration {
    let exponent = attempts.saturating_sub(1).min(10);
    FIRST_OP_BACKOFF
        .saturating_mul(1 << exponent)
        .min(MAX_OP_BACKOFF)
}

/// Runs the queue forever: whenever an operation is due, and when woken
/// ([`Account::uploads`]).
///
/// Setting `stop` ends it between operations (the daemon waits a while for the one in
/// progress before giving up on it; an interrupted upload resumes on the next start).
pub async fn run_uploads(
    account: Arc<Account>,
    kernel: Arc<dyn KernelCache>,
    mut stop: watch::Receiver<bool>,
) {
    while !*stop.borrow() {
        if let Err(err) = pass(&account, kernel.as_ref(), Some(&stop)).await {
            tracing::warn!(%err, "the upload queue failed");
        }
        let wait = next_wait(&account);
        tokio::select! {
            () = account.uploads.notified() => {}
            () = tokio::time::sleep(wait) => {}
            _ = stop.changed() => {}
        }
    }
}

/// Until the next operation that waits for its time (operations held by a writer or a
/// folder are woken by those).
fn next_wait(account: &Account) -> Duration {
    let now = now_ms();
    let next = account
        .store
        .queued_ops()
        .ok()
        .and_then(|ops| ops.iter().map(|op| op.next_at).filter(|at| *at > now).min());
    next.map_or(IDLE_WAKE, |at| {
        Duration::from_millis(u64::try_from(at - now).unwrap_or(0)).min(IDLE_WAKE)
    })
}

/// Runs every operation that is due now. Failures are recorded on the operation (it is
/// retried later); returns how many ran.
pub async fn upload_pending(
    account: &Account,
    kernel: &dyn KernelCache,
) -> Result<usize, SyncError> {
    pass(account, kernel, None).await
}

async fn pass(
    account: &Account,
    kernel: &dyn KernelCache,
    stop: Option<&watch::Receiver<bool>>,
) -> Result<usize, SyncError> {
    let mut ran = 0;
    while ran < MAX_PER_PASS && !stop.is_some_and(|stop| *stop.borrow()) {
        let Some(op) = next_ready(account)? else {
            break;
        };
        run(account, kernel, &op).await?;
        ran += 1;
    }
    Ok(ran)
}

fn next_ready(account: &Account) -> Result<Option<QueuedOp>, SyncError> {
    let store = &account.store;
    let now = now_ms();
    let mut seen = HashSet::new();
    for op in store.queued_ops()? {
        // One at a time per node, in the order they were queued.
        if !seen.insert(op.inode) || op.next_at > now {
            continue;
        }
        if op.kind == OpKind::Upload && account.writers.count(op.inode) > 0 {
            continue;
        }
        if matches!(op.kind, OpKind::Upload | OpKind::Mkdir | OpKind::Patch)
            && let Some(node) = store.node(op.inode)?
            && (op.kind != OpKind::Upload || node.drive_id.is_none())
            && store.zone(op.inode)? == Zone::Drive
            && store.desired_parent(op.inode)?.is_none()
        {
            // Its folder is not on Drive yet.
            continue;
        }
        return Ok(Some(op));
    }
    Ok(None)
}

async fn run(account: &Account, kernel: &dyn KernelCache, op: &QueuedOp) -> Result<(), SyncError> {
    let result = match op.kind {
        OpKind::Upload => upload(account, op).await,
        OpKind::Mkdir => mkdir(account, op).await,
        OpKind::Patch => patch(account, op).await,
        OpKind::Trash | OpKind::Delete => remove(account, op).await,
    };
    match result {
        Ok(effects) => {
            tracing::debug!(
                op = op.kind.as_str(),
                inode = op.inode,
                "queued operation done"
            );
            forget(account, kernel, &effects)
        }
        Err(err) => fail(account, op, &err),
    }
}

/// Records a failure on the operation; it runs again after a backoff.
fn fail(account: &Account, op: &QueuedOp, err: &SyncError) -> Result<(), SyncError> {
    let Some(mut op) = account.store.queued_op(op.id)? else {
        return Ok(());
    };
    op.attempts += 1;
    let delay = match err {
        SyncError::Drive(drive) if is_transient(drive) => backoff(op.attempts),
        SyncError::ParentPending => backoff(op.attempts),
        SyncError::Drive(DriveError::QuotaExceeded) => {
            account.quota_full.store(true, Ordering::Relaxed);
            STUCK_OP_BACKOFF
        }
        _ => STUCK_OP_BACKOFF,
    };
    op.next_at = now_ms().saturating_add(millis(delay));
    op.last_error = Some(err.to_string());
    account.store.save_op(&op)?;
    if delay == STUCK_OP_BACKOFF {
        account.emit(SyncEvent::Failed {
            action: action_of(op.kind),
            path: label(account, &op),
            code: failure_code(err),
            detail: err.to_string(),
        });
    }
    tracing::warn!(
        op = op.kind.as_str(),
        inode = op.inode,
        attempts = op.attempts,
        retry_in = delay.as_secs(),
        %err,
        "a queued operation failed"
    );
    Ok(())
}

fn action_of(kind: OpKind) -> &'static str {
    match kind {
        OpKind::Upload => actions::UPLOADED,
        OpKind::Mkdir => actions::FOLDER_CREATED,
        OpKind::Patch => actions::MOVED,
        OpKind::Trash => actions::TRASHED,
        OpKind::Delete => actions::DELETED,
    }
}

/// What to tell the user about a failure retrying soon will not fix.
fn failure_code(err: &SyncError) -> &'static str {
    match err {
        SyncError::Drive(DriveError::QuotaExceeded) => codes::QUOTA_EXCEEDED,
        SyncError::Drive(DriveError::PermissionDenied { .. }) => codes::PERMISSION_DENIED,
        SyncError::Drive(DriveError::Unauthorized | DriveError::Auth(_)) => codes::AUTH_EXPIRED,
        _ => codes::UPLOAD_FAILED,
    }
}

/// Where the item of an operation is (or was, for a deleted one).
fn label(account: &Account, op: &QueuedOp) -> String {
    op.payload
        .label
        .clone()
        .or_else(|| account.store.path_of(op.inode).ok().flatten())
        .unwrap_or_default()
}

fn done(account: &Account, action: &'static str, op: &QueuedOp) {
    account.emit(SyncEvent::Done {
        action,
        path: label(account, op),
    });
}

/// Removes the operation; the node settles if nothing else is queued for it.
fn settle_only(account: &Account, op: &QueuedOp) -> Result<ChangeEffects, SyncError> {
    Ok(account
        .store
        .settle(op.id, op.inode, None, None, account.docs_mode)?)
}

fn trash_later(account: &Account, inode: u64, drive_id: &str) -> Result<(), SyncError> {
    let payload = OpPayload {
        drive_id: Some(drive_id.to_owned()),
        ..OpPayload::default()
    };
    account
        .store
        .enqueue_op(inode, OpKind::Trash, &payload, now_ms())?;
    Ok(())
}

fn modified_time(ms: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp_millis(ms)
}

fn remote_tag(file: &File) -> String {
    let mtime = file.modified_time.map_or(0, |time| time.timestamp_millis());
    content_tag(file.md5_checksum.as_deref(), file.version, mtime)
}

async fn upload(account: &Account, op: &QueuedOp) -> Result<ChangeEffects, SyncError> {
    let store = &account.store;
    let Some(node) = store.node(op.inode)? else {
        return settle_only(account, op);
    };
    if !matches!(node.state, LocalState::Dirty | LocalState::PendingCreate) {
        return settle_only(account, op);
    }
    let source = match account.staging.open_read(op.inode) {
        Some(file) => file,
        None if node.state == LocalState::PendingCreate => {
            // The node exists here: put it on Drive as it is (empty).
            account.staging.open(op.inode, false)?;
            account
                .staging
                .open_read(op.inode)
                .ok_or(SyncError::NoSuchNode(op.inode))?
        }
        // Only metadata changed; the patch carries it.
        None => return settle_only(account, op),
    };
    let meta = source.metadata()?;
    let start_marker = marker(&meta);
    let size = meta.len();
    let modified = meta.modified().ok().map(DateTime::<Utc>::from);

    if op.payload.uploaded_marker.as_deref() == Some(start_marker.as_str()) {
        return already_uploaded(account, op, &node, size);
    }

    let mut payload = op.payload.clone();
    let resume = payload.session_uri.is_some()
        && payload.session_marker.as_deref() == Some(start_marker.as_str());
    let (session, target) = match (&payload.session_uri, resume) {
        (Some(uri), true) => (
            uri.clone(),
            Target::parse(payload.session_target.as_deref()),
        ),
        _ => {
            let target = choose_target(account, &node).await?;
            let session = open_session(account, &node, target, size, modified).await?;
            payload.session_uri = Some(session.clone());
            payload.session_target = Some(target.as_str().to_owned());
            payload.session_marker = Some(start_marker.clone());
            let saved = QueuedOp {
                payload: payload.clone(),
                ..op.clone()
            };
            store.save_op(&saved)?;
            (session, target)
        }
    };
    tracing::debug!(
        inode = op.inode,
        size,
        resume,
        target = target.as_str(),
        "uploading"
    );
    let progress = account
        .transfers
        .start(label(account, op), Direction::Up, size);
    let sent = send(account, &session, &source, size, resume, &progress).await;
    drop(progress);
    let file = match sent {
        Ok(file) => file,
        Err(SyncError::Drive(DriveError::UploadSessionExpired)) => {
            // Start a new session right away.
            if let Some(mut queued) = store.queued_op(op.id)? {
                queued.payload.session_uri = None;
                queued.payload.session_marker = None;
                queued.next_at = now_ms();
                store.save_op(&queued)?;
            }
            return Ok(ChangeEffects::default());
        }
        Err(err) => return Err(err),
    };
    let current = match (target, node.remote_id()) {
        (Target::Conflict, Some(id)) => Some(account.drive.get_file(id).await?),
        _ => None,
    };
    finish_upload(
        account,
        op,
        &node,
        target,
        &file,
        &start_marker,
        current.as_ref(),
    )
}

/// Closing a file opened for writing but left as it was: nothing to send.
fn already_uploaded(
    account: &Account,
    op: &QueuedOp,
    node: &Node,
    size: u64,
) -> Result<ChangeEffects, SyncError> {
    let writers = account.writers.lock();
    if writers.contains_key(&op.inode) {
        return Ok(ChangeEffects::default());
    }
    let effects = settle_only(account, op)?;
    adopt(account, node, node.remote_id(), size, node.content_tag());
    drop(writers);
    Ok(effects)
}

/// Keeps the uploaded bytes as the cached copy of `drive_id` (or drops the staging file).
fn adopt(account: &Account, node: &Node, drive_id: Option<&str>, size: u64, tag: String) {
    let staged = account.staging.path(node.inode);
    let adopted = match drive_id {
        Some(id) => {
            let file = FileRef {
                drive_id: id.to_owned(),
                size,
                tag,
            };
            account.content.adopt(&file, &staged).unwrap_or_else(|err| {
                tracing::warn!(%err, inode = node.inode, "could not keep the uploaded file in the cache");
                false
            })
        }
        None => false,
    };
    if !adopted {
        account.staging.remove(node.inode);
    }
}

async fn choose_target(account: &Account, node: &Node) -> Result<Target, SyncError> {
    let Some(id) = node.remote_id() else {
        return Ok(Target::Create);
    };
    match account.drive.get_file(id).await {
        Ok(remote) if !remote.trashed => Ok(if remote_tag(&remote) == node.content_tag() {
            Target::Update
        } else {
            Target::Conflict
        }),
        // Gone from Drive (or trashed there) while edited here: put the local file back.
        Ok(_) | Err(DriveError::NotFound) => Ok(Target::Create),
        Err(err) => Err(err.into()),
    }
}

async fn open_session(
    account: &Account,
    node: &Node,
    target: Target,
    size: u64,
    modified: Option<DateTime<Utc>>,
) -> Result<String, SyncError> {
    let drive = &account.drive;
    if let (Target::Update, Some(id)) = (target, node.remote_id()) {
        return Ok(drive.start_update_upload(id, modified, size).await?);
    }
    let parent = account
        .store
        .desired_parent(node.inode)?
        .ok_or(SyncError::ParentPending)?;
    let base = node.drive_name().to_owned();
    let name = if target == Target::Conflict {
        conflict_copy_name(&base, &chrono::Local::now().format("%Y-%m-%d").to_string())
    } else {
        base
    };
    let new = NewFile {
        name: &name,
        parent: &parent,
        modified,
    };
    Ok(drive.start_create_upload(&new, size).await?)
}

/// Sends the staging file from where the session stands until Drive has it all, resuming
/// after interrupted requests.
async fn send(
    account: &Account,
    session: &str,
    source: &StdFile,
    total: u64,
    resume: bool,
    meter: &TransferGuard<'_>,
) -> Result<File, SyncError> {
    let drive = &account.drive;
    let retry = drive.retry_policy();
    let chunk = drive.upload_chunk_size();
    let mut failures = 0;
    let mut next = 0;
    if resume {
        match drive.upload_status(session, total).await? {
            UploadProgress::Done(file) => return Ok(*file),
            UploadProgress::Incomplete { next: at } => next = at,
        }
        tracing::debug!(next, total, "resuming an upload");
    }
    loop {
        let len = chunk.min(total.saturating_sub(next));
        let mut data = vec![0; usize::try_from(len).unwrap_or(0)];
        source.read_exact_at(&mut data, next)?;
        let sent = {
            let _permit = drive.limiter().upload().await;
            drive.upload_chunk(session, next, data.into(), total).await
        };
        let progress = match sent {
            Ok(progress) => progress,
            Err(err) if is_transient(&err) && failures + 1 < retry.max_attempts => {
                failures += 1;
                tracing::warn!(%err, failures, "upload interrupted; resuming");
                tokio::time::sleep(retry.delay(failures)).await;
                match drive.upload_status(session, total).await {
                    Ok(progress) => progress,
                    Err(err) if is_transient(&err) => continue,
                    Err(err) => return Err(err.into()),
                }
            }
            Err(err) => return Err(err.into()),
        };
        match progress {
            UploadProgress::Done(file) => return Ok(*file),
            UploadProgress::Incomplete { next: at } if at > next || len == 0 => {
                next = at;
                failures = 0;
                meter.set_done(next);
            }
            UploadProgress::Incomplete { next: at } => {
                failures += 1;
                if failures >= retry.max_attempts {
                    return Err(DriveError::Decode("the upload made no progress".into()).into());
                }
                next = at;
            }
        }
    }
}

/// The upload finished: settle the node, unless something changed while it was out.
fn finish_upload(
    account: &Account,
    op: &QueuedOp,
    before: &Node,
    target: Target,
    file: &File,
    start_marker: &str,
    current: Option<&File>,
) -> Result<ChangeEffects, SyncError> {
    let store = &account.store;
    let docs_mode = account.docs_mode;
    let writers = account.writers.lock();
    let (Some(queued), Some(node)) = (store.queued_op(op.id)?, store.node(op.inode)?) else {
        drop(writers);
        // Deleted here while it was uploading: what was created goes to the trash.
        if target != Target::Update {
            trash_later(account, op.inode, &file.id)?;
        }
        return Ok(ChangeEffects::default());
    };
    let now_marker = account.staging.metadata(op.inode).map(|meta| marker(&meta));
    let changed = writers.contains_key(&op.inode) || now_marker.as_deref() != Some(start_marker);
    let uploaded = RemoteItem::from_file(file);

    if target == Target::Conflict {
        let keep = changed.then(|| QueuedOp {
            payload: OpPayload::default(),
            next_at: account.local_options().upload_at,
            ..queued.clone()
        });
        let original = current.map(RemoteItem::from_file);
        let mut effects =
            store.settle(op.id, op.inode, original.as_ref(), keep.as_ref(), docs_mode)?;
        if !changed {
            account.staging.remove(op.inode);
        }
        drop(writers);
        effects.inodes.push(op.inode);
        effects
            .stale_content
            .extend(node.remote_id().map(str::to_owned));
        let copy = store.apply_update(&uploaded, &file.parents, docs_mode)?;
        effects.entries.extend(copy.entries);
        effects.inodes.extend(copy.inodes);
        let path = store.path_of(op.inode)?.unwrap_or_default();
        tracing::warn!(
            inode = op.inode,
            copy = %file.name,
            "conflict: the file changed on Drive and here; the local version was saved as a copy"
        );
        account.emit(SyncEvent::Conflict {
            path,
            copy: file.name.clone(),
        });
        return Ok(effects);
    }

    if target == Target::Create && before.drive_id.is_none() {
        if let Some(adopted) = node.drive_id.as_deref()
            && adopted != file.id
        {
            // While uploading, the new file took over another Drive file (an editor's
            // atomic save): the file just created is a duplicate; send a new version.
            drop(writers);
            trash_later(account, op.inode, &file.id)?;
            let reset = QueuedOp {
                payload: OpPayload::default(),
                next_at: now_ms(),
                ..queued
            };
            store.save_op(&reset)?;
            return Ok(ChangeEffects::default());
        }
    } else if target == Target::Create {
        // Drive had lost the file: the node is the new one now.
        store.set_drive_id(op.inode, &file.id)?;
    }

    // Renamed or moved while uploading: sync the name and folder too.
    let desired_name = node.drive_name();
    let desired_parent = store.desired_parent(op.inode)?;
    let moved = desired_parent.as_ref().is_some_and(|parent| {
        !file.parents.contains(parent) && !is_root_alias(account, parent, &file.parents)
    });
    if node.target_id.is_none()
        && (file.name != desired_name || moved)
        && !store
            .ops_for(op.inode)?
            .iter()
            .any(|o| o.kind == OpKind::Patch)
    {
        let payload = OpPayload {
            from_parent: file.parents.first().cloned(),
            ..OpPayload::default()
        };
        store.enqueue_op(op.inode, OpKind::Patch, &payload, now_ms())?;
    }

    let keep = changed.then(|| QueuedOp {
        payload: OpPayload {
            uploaded_marker: Some(start_marker.to_owned()),
            ..OpPayload::default()
        },
        next_at: account.local_options().upload_at,
        ..queued.clone()
    });
    let effects = store.settle(op.id, op.inode, Some(&uploaded), keep.as_ref(), docs_mode)?;
    account.quota_full.store(false, Ordering::Relaxed);
    if !changed {
        let id = node.target_id.as_deref().unwrap_or(&file.id);
        let tag = uploaded.content_tag();
        adopt(account, &node, Some(id), uploaded.size, tag);
    }
    drop(writers);
    done(account, actions::UPLOADED, op);
    Ok(effects)
}

/// The real id of My Drive, once known.
fn my_drive_id(store: &Store) -> Result<Option<String>, StoreError> {
    Ok(store.node(MY_DRIVE_INODE)?.and_then(|node| node.drive_id))
}

/// `root` and the real id of My Drive name the same folder.
fn is_root_alias(account: &Account, parent: &str, parents: &[String]) -> bool {
    let my_drive = my_drive_id(&account.store).ok().flatten();
    parent == crate::drive::MY_DRIVE_ROOT && my_drive.is_some_and(|id| parents.contains(&id))
}

async fn mkdir(account: &Account, op: &QueuedOp) -> Result<ChangeEffects, SyncError> {
    let store = &account.store;
    let Some(node) = store.node(op.inode)? else {
        return settle_only(account, op);
    };
    if node.state != LocalState::PendingCreate
        || node.drive_id.is_some()
        || node.kind != NodeKind::Folder
    {
        return settle_only(account, op);
    }
    let parent = store
        .desired_parent(op.inode)?
        .ok_or(SyncError::ParentPending)?;
    let name = node.drive_name().to_owned();
    let mut found = None;
    if op.payload.posted {
        // An earlier attempt may have created it: take a folder of that name nobody knows.
        for file in account.drive.find_children_named(&parent, &name).await? {
            if file.is_folder() && store.nodes_with_drive_id(&file.id)?.is_empty() {
                found = Some(file);
            }
        }
    }
    let file = match found {
        Some(file) => file,
        None => {
            let posted = QueuedOp {
                payload: OpPayload {
                    posted: true,
                    ..op.payload.clone()
                },
                ..op.clone()
            };
            store.save_op(&posted)?;
            account.drive.create_folder(&name, &parent).await?
        }
    };
    let (Some(_), Some(node)) = (store.queued_op(op.id)?, store.node(op.inode)?) else {
        // Deleted here while it was being created: the new folder goes to the trash.
        trash_later(account, op.inode, &file.id)?;
        return Ok(ChangeEffects::default());
    };
    let desired_parent = store.desired_parent(op.inode)?;
    if file.name != node.drive_name() || desired_parent.as_deref() != Some(parent.as_str()) {
        let payload = OpPayload {
            from_parent: Some(parent),
            ..OpPayload::default()
        };
        store.enqueue_op(op.inode, OpKind::Patch, &payload, now_ms())?;
    }
    let item = RemoteItem::from_file(&file);
    let effects = store.settle(op.id, op.inode, Some(&item), None, account.docs_mode)?;
    done(account, actions::FOLDER_CREATED, op);
    Ok(effects)
}

async fn patch(account: &Account, op: &QueuedOp) -> Result<ChangeEffects, SyncError> {
    let store = &account.store;
    let Some(node) = store.node(op.inode)? else {
        return settle_only(account, op);
    };
    let Some(id) = node.drive_id.clone() else {
        // Not on Drive yet: its creation carries name and folder.
        return settle_only(account, op);
    };
    if store.zone(op.inode)? != Zone::Drive {
        // Moved to the desktop trash meanwhile: the trash that follows is what counts.
        return settle_only(account, op);
    }
    let my_drive = my_drive_id(store)?;
    let real = |parent: String| match (&my_drive, parent.as_str()) {
        (Some(id), crate::drive::MY_DRIVE_ROOT) => id.clone(),
        _ => parent,
    };
    let desired = real(
        store
            .desired_parent(op.inode)?
            .ok_or(SyncError::ParentPending)?,
    );
    let from = match &op.payload.from_parent {
        Some(parent) => Some(real(parent.clone())),
        None => account
            .drive
            .get_file(&id)
            .await?
            .parents
            .first()
            .cloned()
            .map(real),
    };
    let moving = from.as_ref().is_some_and(|from| *from != desired);
    let change = FilePatch {
        name: Some(node.drive_name()),
        modified: modified_time(node.mtime_ms),
        trashed: op.payload.untrash.then_some(false),
        add_parent: moving.then_some(desired.as_str()),
        remove_parent: if moving { from.as_deref() } else { None },
    };
    let file = account.drive.update_metadata(&id, &change).await?;
    if store.queued_op(op.id)?.is_none() {
        return Ok(ChangeEffects::default());
    }
    // A resolved shortcut shows its target's content: keep that.
    let item = node
        .target_id
        .is_none()
        .then(|| RemoteItem::from_file(&file));
    let effects = store.settle(op.id, op.inode, item.as_ref(), None, account.docs_mode)?;
    if op.payload.untrash && node.kind.is_dir() {
        // Its content comes back from Drive's trash too.
        store.mark_unlisted(op.inode)?;
    }
    let action = if op.payload.untrash {
        actions::RESTORED
    } else {
        actions::MOVED
    };
    done(account, action, op);
    Ok(effects)
}

async fn remove(account: &Account, op: &QueuedOp) -> Result<ChangeEffects, SyncError> {
    let id = match &op.payload.drive_id {
        Some(id) => Some(id.clone()),
        None => account.store.node(op.inode)?.and_then(|node| node.drive_id),
    };
    let Some(id) = id else {
        return settle_only(account, op);
    };
    match op.kind {
        OpKind::Delete => account.drive.delete_file(&id).await?,
        _ => account.drive.trash(&id).await?,
    }
    let effects = settle_only(account, op)?;
    done(account, action_of(op.kind), op);
    Ok(effects)
}
