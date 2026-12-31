//! Local changes to the tree (M4, ADR 0010): what the file system does before Drive knows,
//! and the queue that tells Drive (`upload_queue`).
//!
//! Every change runs in one transaction with the operations it queues, so a crash never
//! leaves a node changed without the work that syncs it (or the reverse).
//!
//! - `My Drive` and shared drives ([`Zone::Drive`]) are written to Drive.
//! - `.Trash-$UID` at the account root ([`Zone::Trash`]) is the desktop trash (freedesktop
//!   spec, used by Dolphin): it lives only here. Moving a Drive item into it trashes the item
//!   on Drive, moving it out restores it, and deleting inside it only forgets it locally (the
//!   item stays in Drive's trash).
//! - `Shared drives/` itself and `Shared with me/` are read-only ([`Zone::ReadOnly`]).
//! - Scratch files of editors ([`is_local_only`]) are created local even in Drive folders;
//!   renamed to a real name they are uploaded, and over a Drive file they become its new
//!   version (a GTK atomic save).

use std::collections::HashSet;

use rusqlite::{Connection, OptionalExtension, Transaction, params};
use serde::{Deserialize, Serialize};

use super::tree::renumber;
use super::{
    ChangeEffects, LocalState, MAX_NAME_BYTES, MY_DRIVE_INODE, NODE_COLUMNS, Node, NodeKind,
    ROOT_INODE, RemoteItem, SHARED_DRIVES_INODE, SHARED_WITH_ME_INODE, Store, StoreError,
    is_local_only, node_from_row, remote_name_for, to_i64, to_u64,
};
use crate::config::{DeleteMode, DocsMode};
use crate::drive::{MY_DRIVE_ROOT, mime};
use crate::time::now_ms;

/// Where a node lives, which decides what may be done to it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zone {
    /// The account folder itself (synthetic).
    Root,
    /// Under `My Drive` or a shared drive: changes go to Drive.
    Drive,
    /// `Shared drives/` itself and everything under `Shared with me/` (read-only in v1).
    ReadOnly,
    /// Under `.Trash-$UID`: local only.
    Trash,
}

/// The desktop trash of user `uid` at the top of a mount (freedesktop trash spec).
pub fn is_trash_dir_name(name: &str, uid: u32) -> bool {
    name.strip_prefix(".Trash-")
        .is_some_and(|rest| rest == uid.to_string())
}

/// Settings and clock for one local change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalOptions {
    pub docs_mode: DocsMode,
    pub delete_mode: DeleteMode,
    /// Unix ms.
    pub now_ms: i64,
    /// When the upload of a file written now may start (debounce), Unix ms.
    pub upload_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OpKind {
    /// Send the content (create the file, or a new version of it).
    Upload,
    Mkdir,
    /// Send name, parent and `modifiedTime` (and restore from the trash).
    Patch,
    Trash,
    Delete,
}

impl OpKind {
    pub fn as_str(self) -> &'static str {
        match self {
            OpKind::Upload => "upload",
            OpKind::Mkdir => "mkdir",
            OpKind::Patch => "patch",
            OpKind::Trash => "trash",
            OpKind::Delete => "delete",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "upload" => OpKind::Upload,
            "mkdir" => OpKind::Mkdir,
            "patch" => OpKind::Patch,
            "trash" => OpKind::Trash,
            "delete" => OpKind::Delete,
            _ => return None,
        })
    }
}

/// Details of a queued operation (`upload_queue.payload`, JSON).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpPayload {
    /// `trash`/`delete`: the item, which outlives the node.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub drive_id: Option<String>,
    /// `patch`: the Drive parent before the move; `None` asks Drive.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from_parent: Option<String>,
    /// `patch`: take the item out of Drive's trash.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub untrash: bool,
    /// `upload`: resumable session, kept across restarts.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_uri: Option<String>,
    /// `upload`: what the session writes (`update`, `create` or `conflict`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_target: Option<String>,
    /// `upload`: staging file state the session was opened for.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session_marker: Option<String>,
    /// `upload`: staging file state that Drive already has (nothing to send).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploaded_marker: Option<String>,
    /// `mkdir`: the request may have reached Drive (look for the folder before retrying).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub posted: bool,
    /// `trash`/`delete`: where the item was, for the activity list (the node is hidden).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueuedOp {
    pub id: i64,
    pub inode: u64,
    pub kind: OpKind,
    pub payload: OpPayload,
    pub attempts: u32,
    /// Unix ms.
    pub next_at: i64,
    pub created_at: i64,
    pub last_error: Option<String>,
}

/// Why a local change was refused (the file system turns these into errno values).
#[derive(Debug, thiserror::Error)]
pub enum LocalError {
    #[error("no such file or folder")]
    NotFound,
    #[error("the name is taken")]
    Exists,
    #[error("the folder is not empty")]
    NotEmpty,
    #[error("is a folder")]
    IsDir,
    #[error("is not a folder")]
    NotDir,
    #[error("read-only")]
    ReadOnly,
    #[error("items cannot move between drives")]
    CrossDevice,
    #[error("invalid operation")]
    Invalid,
    #[error("the name is too long")]
    NameTooLong,
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl From<rusqlite::Error> for LocalError {
    fn from(err: rusqlite::Error) -> Self {
        LocalError::Store(StoreError::Sqlite(err))
    }
}

/// Staging files (`inode`s) a change made useless; the caller removes them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RenameOutcome {
    pub discard: Vec<u64>,
    /// The source took over the destination's Drive file (an editor's atomic save): its
    /// upload becomes a new version of that file.
    pub adopted: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UnlinkOutcome {
    pub discard: Vec<u64>,
}

const QUEUE_COLUMNS: &str = "id, inode, op, payload, attempts, next_at, created_at, last_error";

fn op_from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<QueuedOp> {
    let kind: String = row.get(2)?;
    let kind = OpKind::parse(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            format!("op {kind:?}").into(),
        )
    })?;
    let payload: Option<String> = row.get(3)?;
    let payload = payload
        .as_deref()
        .and_then(|text| serde_json::from_str(text).ok())
        .unwrap_or_default();
    Ok(QueuedOp {
        id: row.get(0)?,
        inode: to_u64(row.get(1)?),
        kind,
        payload,
        attempts: row.get(4)?,
        next_at: row.get(5)?,
        created_at: row.get(6)?,
        last_error: row.get(7)?,
    })
}

fn payload_json(payload: &OpPayload) -> String {
    serde_json::to_string(payload).unwrap_or_else(|_| "{}".into())
}

pub(super) fn node_q(conn: &Connection, inode: u64) -> Result<Option<Node>, StoreError> {
    let sql = format!("SELECT {NODE_COLUMNS} FROM nodes WHERE inode = ?1");
    Ok(conn
        .query_row(&sql, [to_i64(inode)], node_from_row)
        .optional()?)
}

pub(super) fn child_q(
    conn: &Connection,
    parent: u64,
    name: &str,
) -> Result<Option<Node>, StoreError> {
    let sql = format!(
        "SELECT {NODE_COLUMNS} FROM nodes
         WHERE parent_inode = ?1 AND name = ?2 AND local_state != 'pending_delete'"
    );
    Ok(conn
        .query_row(&sql, params![to_i64(parent), name], node_from_row)
        .optional()?)
}

/// Path from the account root (`My Drive/Projetos/a.pdf`); `None` for the root itself and
/// for unknown nodes.
pub(super) fn path_q(conn: &Connection, inode: u64) -> Result<Option<String>, StoreError> {
    let mut stmt = conn.prepare(
        "WITH RECURSIVE up(inode, parent, name, depth) AS (
             SELECT inode, parent_inode, name, 0 FROM nodes WHERE inode = ?1
             UNION ALL SELECT n.inode, n.parent_inode, n.name, up.depth + 1
             FROM nodes n JOIN up ON n.inode = up.parent)
         SELECT name, inode FROM up ORDER BY depth DESC",
    )?;
    let rows = stmt.query_map([to_i64(inode)], |row| {
        Ok((row.get::<_, String>(0)?, to_u64(row.get(1)?)))
    })?;
    let mut parts = Vec::new();
    for row in rows {
        let (name, node) = row?;
        if node != ROOT_INODE {
            parts.push(name);
        }
    }
    Ok((!parts.is_empty()).then(|| parts.join("/")))
}

fn has_children(conn: &Connection, inode: u64) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM nodes
                        WHERE parent_inode = ?1 AND local_state != 'pending_delete')",
        [to_i64(inode)],
        |row| row.get(0),
    )?)
}

fn zone_q(conn: &Connection, inode: u64) -> Result<Zone, StoreError> {
    if inode == ROOT_INODE {
        return Ok(Zone::Root);
    }
    let top: Option<i64> = conn
        .query_row(
            "WITH RECURSIVE up(inode, parent) AS (
                 SELECT inode, parent_inode FROM nodes WHERE inode = ?1
                 UNION ALL SELECT n.inode, n.parent_inode FROM nodes n JOIN up ON n.inode = up.parent)
             SELECT inode FROM up WHERE parent = ?2",
            params![to_i64(inode), to_i64(ROOT_INODE)],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match top.map(to_u64) {
        Some(MY_DRIVE_INODE) => Zone::Drive,
        Some(SHARED_DRIVES_INODE) if inode != SHARED_DRIVES_INODE => Zone::Drive,
        Some(SHARED_DRIVES_INODE | SHARED_WITH_ME_INODE) | None => Zone::ReadOnly,
        Some(_) => Zone::Trash,
    })
}

/// `ancestor` is `inode` or one of its parents.
fn is_ancestor(conn: &Connection, ancestor: u64, inode: u64) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "WITH RECURSIVE up(inode, parent) AS (
             SELECT inode, parent_inode FROM nodes WHERE inode = ?1
             UNION ALL SELECT n.inode, n.parent_inode FROM nodes n JOIN up ON n.inode = up.parent)
         SELECT EXISTS (SELECT 1 FROM up WHERE inode = ?2)",
        params![to_i64(inode), to_i64(ancestor)],
        |row| row.get(0),
    )?)
}

/// Nodes the user cannot rename or delete: the synthetic folders and shared drives.
fn is_fixed(node: &Node) -> bool {
    node.inode <= SHARED_WITH_ME_INODE
        || matches!(
            node.kind,
            NodeKind::Root
                | NodeKind::MyDrive
                | NodeKind::SharedDrives
                | NodeKind::SharedWithMe
                | NodeKind::SharedDrive
        )
}

/// Id of a folder as Drive's `parents` know it (`root` for My Drive before it is resolved).
pub(crate) fn folder_remote_id(node: &Node) -> Option<String> {
    match (node.remote_id(), node.kind) {
        (Some(id), _) => Some(id.to_owned()),
        (None, NodeKind::MyDrive) => Some(MY_DRIVE_ROOT.to_owned()),
        _ => None,
    }
}

/// Drive id of the node's folder, as [`folder_remote_id`] gives it.
fn parent_folder_id(conn: &Connection, node: &Node) -> Result<Option<String>, StoreError> {
    let Some(parent) = node.parent else {
        return Ok(None);
    };
    Ok(node_q(conn, parent)?.as_ref().and_then(folder_remote_id))
}

/// The drive a folder's children belong to (`None`: My Drive).
fn drive_of_folder(node: &Node) -> Option<String> {
    node.shared_drive.clone()
}

fn check_name(name: &str) -> Result<(), LocalError> {
    if name.len() > MAX_NAME_BYTES {
        return Err(LocalError::NameTooLong);
    }
    if name.is_empty() || name == "." || name == ".." || name.contains('/') {
        return Err(LocalError::Invalid);
    }
    Ok(())
}

fn set_state(tx: &Transaction<'_>, inode: u64, state: LocalState) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE nodes SET local_state = ?2 WHERE inode = ?1",
        params![to_i64(inode), state.as_str()],
    )?;
    Ok(())
}

fn enqueue(
    tx: &Transaction<'_>,
    inode: u64,
    kind: OpKind,
    payload: &OpPayload,
    next_at: i64,
    now_ms: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO upload_queue (inode, op, payload, attempts, next_at, created_at)
         VALUES (?1, ?2, ?3, 0, ?4, ?5)",
        params![
            to_i64(inode),
            kind.as_str(),
            payload_json(payload),
            next_at,
            now_ms
        ],
    )?;
    Ok(())
}

/// Queues an operation due now.
fn enqueue_now(
    tx: &Transaction<'_>,
    inode: u64,
    kind: OpKind,
    payload: &OpPayload,
    options: &LocalOptions,
) -> Result<(), StoreError> {
    enqueue(tx, inode, kind, payload, options.now_ms, options.now_ms)
}

fn ops_q(conn: &Connection, inode: u64) -> Result<Vec<QueuedOp>, StoreError> {
    let sql = format!("SELECT {QUEUE_COLUMNS} FROM upload_queue WHERE inode = ?1 ORDER BY id");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([to_i64(inode)], op_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn has_op(conn: &Connection, inode: u64, kind: OpKind) -> Result<bool, StoreError> {
    Ok(conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM upload_queue WHERE inode = ?1 AND op = ?2)",
        params![to_i64(inode), kind.as_str()],
        |row| row.get(0),
    )?)
}

/// Drops the queued operations of `kinds` for `inode`.
fn cancel(tx: &Transaction<'_>, inode: u64, kinds: &[OpKind]) -> Result<(), StoreError> {
    for kind in kinds {
        tx.execute(
            "DELETE FROM upload_queue WHERE inode = ?1 AND op = ?2",
            params![to_i64(inode), kind.as_str()],
        )?;
    }
    Ok(())
}

/// Content and metadata work: what stops mattering once a node is deleted. Trash and delete
/// operations carry their Drive id and still run.
const NODE_WORK: [OpKind; 3] = [OpKind::Upload, OpKind::Mkdir, OpKind::Patch];

/// The node and its subtree, parents first.
fn subtree(tx: &Transaction<'_>, inode: u64) -> Result<Vec<Node>, StoreError> {
    let sql = format!(
        "WITH RECURSIVE sub(inode, depth) AS (
             SELECT ?1, 0
             UNION ALL SELECT n.inode, sub.depth + 1 FROM nodes n JOIN sub ON n.parent_inode = sub.inode)
         SELECT {NODE_COLUMNS} FROM nodes JOIN sub USING (inode) ORDER BY sub.depth, inode"
    );
    let mut stmt = tx.prepare(&sql)?;
    let rows = stmt.query_map([to_i64(inode)], node_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Deletes a node (and its subtree), dropping their content and metadata work.
fn delete_subtree(
    tx: &Transaction<'_>,
    inode: u64,
    discard: &mut Vec<u64>,
) -> Result<(), StoreError> {
    for node in subtree(tx, inode)? {
        cancel(tx, node.inode, &NODE_WORK)?;
        discard.push(node.inode);
    }
    tx.execute("DELETE FROM nodes WHERE inode = ?1", [to_i64(inode)])?;
    Ok(())
}

/// Hides the node until Drive confirms the trash (or delete) of its item.
fn tombstone(
    tx: &Transaction<'_>,
    node: &Node,
    kind: OpKind,
    options: &LocalOptions,
    discard: &mut Vec<u64>,
) -> Result<(), StoreError> {
    cancel(tx, node.inode, &NODE_WORK)?;
    let label = path_q(tx, node.inode)?;
    tx.execute(
        "UPDATE nodes SET local_state = 'pending_delete', name = '/deleted/' || inode
         WHERE inode = ?1",
        [to_i64(node.inode)],
    )?;
    let payload = OpPayload {
        drive_id: node.drive_id.clone(),
        label,
        ..OpPayload::default()
    };
    enqueue_now(tx, node.inode, kind, &payload, options)?;
    discard.push(node.inode);
    Ok(())
}

/// A node with a Drive item now has local work: it is owned until the queue settles.
fn ensure_dirty(tx: &Transaction<'_>, node: &Node) -> Result<(), StoreError> {
    if node.state != LocalState::PendingCreate {
        set_state(tx, node.inode, LocalState::Dirty)?;
    }
    Ok(())
}

/// Queues a metadata sync unless one is queued already (it keeps the first `from_parent`,
/// which is where the item still is on Drive).
fn ensure_patch(
    tx: &Transaction<'_>,
    node: &Node,
    from_parent: Option<String>,
    options: &LocalOptions,
) -> Result<(), StoreError> {
    if node.drive_id.is_none() || has_op(tx, node.inode, OpKind::Patch)? {
        return Ok(());
    }
    ensure_dirty(tx, node)?;
    let payload = OpPayload {
        from_parent,
        ..OpPayload::default()
    };
    enqueue_now(tx, node.inode, OpKind::Patch, &payload, options)
}

/// A file not on Drive yet follows its new name: a scratch file renamed to a real name is
/// uploaded (and may then take over a Drive file it replaces); a new file renamed to a
/// scratch name stays local.
fn local_only_by_name(
    tx: &Transaction<'_>,
    src: &Node,
    new_name: &str,
    options: &LocalOptions,
) -> Result<(), StoreError> {
    if src.kind.is_dir() || src.drive_id.is_some() {
        return Ok(());
    }
    match (src.state, is_local_only(new_name)) {
        (LocalState::Local, false) => {
            set_state(tx, src.inode, LocalState::PendingCreate)?;
            enqueue(
                tx,
                src.inode,
                OpKind::Upload,
                &OpPayload::default(),
                options.upload_at,
                options.now_ms,
            )
        }
        (LocalState::PendingCreate, true) => {
            cancel(tx, src.inode, &NODE_WORK)?;
            set_state(tx, src.inode, LocalState::Local)
        }
        _ => Ok(()),
    }
}

/// Moving into the desktop trash: what was never on Drive becomes local only.
fn subtree_to_local(tx: &Transaction<'_>, inode: u64) -> Result<(), StoreError> {
    for node in subtree(tx, inode)? {
        if node.state == LocalState::PendingCreate {
            cancel(tx, node.inode, &NODE_WORK)?;
            set_state(tx, node.inode, LocalState::Local)?;
        }
    }
    Ok(())
}

/// Moving out of the desktop trash into `drive`: local files and folders are created on
/// Drive, parents first.
fn subtree_to_drive(
    tx: &Transaction<'_>,
    inode: u64,
    drive: Option<&str>,
    options: &LocalOptions,
) -> Result<(), StoreError> {
    for node in subtree(tx, inode)? {
        if node.state != LocalState::Local || (!node.kind.is_dir() && is_local_only(&node.name)) {
            continue;
        }
        tx.execute(
            "UPDATE nodes SET local_state = 'pending_create', shared_drive = ?2,
                              remote_name = coalesce(remote_name, name)
             WHERE inode = ?1",
            params![to_i64(node.inode), drive],
        )?;
        let kind = if node.kind.is_dir() {
            OpKind::Mkdir
        } else {
            OpKind::Upload
        };
        enqueue_now(tx, node.inode, kind, &OpPayload::default(), options)?;
    }
    Ok(())
}

impl Store {
    pub fn zone(&self, inode: u64) -> Result<Zone, StoreError> {
        zone_q(&self.lock(), inode)
    }

    /// Creates a file or folder named `name` in `parent`. In Drive folders its creation is
    /// queued (a file's upload waits until [`LocalOptions::upload_at`]); in the desktop trash
    /// it stays local. At the account root only `.Trash-$uid` may be created.
    pub fn create_node(
        &self,
        parent: u64,
        name: &str,
        dir: bool,
        uid: u32,
        options: &LocalOptions,
    ) -> Result<Node, LocalError> {
        check_name(name)?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let folder = node_q(&tx, parent)?.ok_or(LocalError::NotFound)?;
        if !folder.kind.is_dir() {
            return Err(LocalError::NotDir);
        }
        let (state, op) = match zone_q(&tx, parent)? {
            Zone::Root if dir && is_trash_dir_name(name, uid) => (LocalState::Local, None),
            Zone::Root | Zone::ReadOnly => return Err(LocalError::ReadOnly),
            Zone::Trash => (LocalState::Local, None),
            Zone::Drive if !folder.kind.is_drive_folder() || !folder.writable => {
                return Err(LocalError::ReadOnly);
            }
            Zone::Drive if dir => (LocalState::PendingCreate, Some(OpKind::Mkdir)),
            Zone::Drive if is_local_only(name) => (LocalState::Local, None),
            Zone::Drive => (LocalState::PendingCreate, Some(OpKind::Upload)),
        };
        if child_q(&tx, parent, name)?.is_some() {
            return Err(LocalError::Exists);
        }
        let (kind, mime_type) = if dir {
            (NodeKind::Folder, Some(mime::FOLDER))
        } else {
            (NodeKind::File, None)
        };
        tx.execute(
            "INSERT INTO nodes (parent_inode, name, remote_name, kind, mime, size, mtime, ctime,
                                local_state, shared_drive, writable, listed_at)
             VALUES (?1, ?2, ?2, ?3, ?4, 0, ?5, ?5, ?6, ?7, 1, ?8)",
            params![
                to_i64(parent),
                name,
                kind.as_str(),
                mime_type,
                options.now_ms,
                state.as_str(),
                drive_of_folder(&folder),
                // A new folder is known to be empty: never list it.
                dir.then_some(options.now_ms),
            ],
        )?;
        let inode = to_u64(tx.last_insert_rowid());
        if let Some(op) = op {
            let next_at = if op == OpKind::Upload {
                options.upload_at
            } else {
                options.now_ms
            };
            enqueue(
                &tx,
                inode,
                op,
                &OpPayload::default(),
                next_at,
                options.now_ms,
            )?;
        }
        let node = node_q(&tx, inode)?.ok_or(LocalError::NotFound)?;
        tx.commit()?;
        Ok(node)
    }

    /// An existing file is opened for writing (or truncated, or its time set while it has
    /// a staging file): its upload is queued. Returns the node as it was before.
    pub fn begin_write(&self, inode: u64, options: &LocalOptions) -> Result<Node, LocalError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let node = node_q(&tx, inode)?.ok_or(LocalError::NotFound)?;
        if node.kind.is_dir() {
            return Err(LocalError::IsDir);
        }
        let allowed = match zone_q(&tx, inode)? {
            Zone::Drive => node.kind == NodeKind::File && node.writable,
            Zone::Trash => node.state == LocalState::Local,
            Zone::Root | Zone::ReadOnly => false,
        };
        if !allowed {
            return Err(LocalError::ReadOnly);
        }
        match node.state {
            LocalState::Clean | LocalState::Dirty | LocalState::PendingCreate => {
                ensure_dirty(&tx, &node)?;
                if !has_op(&tx, inode, OpKind::Upload)? {
                    enqueue(
                        &tx,
                        inode,
                        OpKind::Upload,
                        &OpPayload::default(),
                        options.upload_at,
                        options.now_ms,
                    )?;
                }
            }
            LocalState::Local => {}
            LocalState::PendingDelete | LocalState::Trashed => return Err(LocalError::ReadOnly),
        }
        tx.commit()?;
        Ok(node)
    }

    /// A writer closed: records size and time, and the upload waits until `upload_at`.
    pub fn finish_write(
        &self,
        inode: u64,
        size: u64,
        mtime_ms: i64,
        upload_at: i64,
    ) -> Result<(), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE nodes SET size = ?2, mtime = ?3 WHERE inode = ?1",
            params![to_i64(inode), to_i64(size), mtime_ms],
        )?;
        tx.execute(
            "UPDATE upload_queue SET next_at = max(next_at, ?2) WHERE inode = ?1 AND op = 'upload'",
            params![to_i64(inode), upload_at],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// The staging file was just copied from the cache: Drive already has these bytes.
    pub fn set_uploaded_marker(&self, inode: u64, marker: &str) -> Result<(), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        for mut op in ops_q(&tx, inode)?
            .into_iter()
            .filter(|op| op.kind == OpKind::Upload)
        {
            op.payload.uploaded_marker = Some(marker.to_owned());
            tx.execute(
                "UPDATE upload_queue SET payload = ?2 WHERE id = ?1",
                params![op.id, payload_json(&op.payload)],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The modification time of a file without local content changed (`touch`): Drive gets
    /// the new `modifiedTime`.
    pub fn set_mtime(
        &self,
        inode: u64,
        mtime_ms: i64,
        options: &LocalOptions,
    ) -> Result<Node, LocalError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let node = node_q(&tx, inode)?.ok_or(LocalError::NotFound)?;
        match zone_q(&tx, inode)? {
            Zone::Drive if !is_fixed(&node) && node.writable => {}
            Zone::Trash => {}
            _ => return Err(LocalError::ReadOnly),
        }
        tx.execute(
            "UPDATE nodes SET mtime = ?2 WHERE inode = ?1",
            params![to_i64(inode), mtime_ms],
        )?;
        if matches!(node.state, LocalState::Clean | LocalState::Dirty) {
            let from_parent = parent_folder_id(&tx, &node).ok().flatten();
            ensure_patch(&tx, &node, from_parent, options)?;
        }
        let node = node_q(&tx, inode)?.ok_or(LocalError::NotFound)?;
        tx.commit()?;
        Ok(node)
    }

    /// `rename(2)`: moves and renames locally and queues what Drive needs. Replacing a Drive
    /// file with a new local file (an editor's atomic save) uploads it as a new version of
    /// that file; replacing anything else trashes what was there.
    pub fn rename_node(
        &self,
        parent: u64,
        name: &str,
        new_parent: u64,
        new_name: &str,
        no_replace: bool,
        options: &LocalOptions,
    ) -> Result<RenameOutcome, LocalError> {
        check_name(new_name)?;
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let src = child_q(&tx, parent, name)?.ok_or(LocalError::NotFound)?;
        if is_fixed(&src) {
            return Err(LocalError::ReadOnly);
        }
        let folder = node_q(&tx, new_parent)?.ok_or(LocalError::NotFound)?;
        if !folder.kind.is_dir() {
            return Err(LocalError::NotDir);
        }
        let from = zone_q(&tx, src.inode)?;
        let to = zone_q(&tx, new_parent)?;
        if !matches!(from, Zone::Drive | Zone::Trash) || !matches!(to, Zone::Drive | Zone::Trash) {
            return Err(LocalError::ReadOnly);
        }
        // A Drive item a mirror of the trash cannot be renamed there (only restored).
        if to == Zone::Drive {
            if !folder.kind.is_drive_folder() || !folder.writable {
                return Err(LocalError::ReadOnly);
            }
            let crosses = src.shared_drive != drive_of_folder(&folder);
            if crosses && (from == Zone::Drive || src.drive_id.is_some()) {
                return Err(LocalError::CrossDevice);
            }
        }
        if is_ancestor(&tx, src.inode, new_parent)? {
            return Err(LocalError::Invalid);
        }
        let existing = child_q(&tx, new_parent, new_name)?;
        if existing
            .as_ref()
            .is_some_and(|dest| dest.inode == src.inode)
        {
            return Ok(RenameOutcome::default());
        }

        if from == Zone::Drive && to == Zone::Drive {
            local_only_by_name(&tx, &src, new_name, options)?;
        }
        let src = node_q(&tx, src.inode)?.ok_or(LocalError::NotFound)?;

        let mut outcome = RenameOutcome::default();
        if let Some(dest) = existing {
            if no_replace {
                return Err(LocalError::Exists);
            }
            if is_fixed(&dest) {
                return Err(LocalError::ReadOnly);
            }
            match (src.kind.is_dir(), dest.kind.is_dir()) {
                (false, true) => return Err(LocalError::IsDir),
                (true, false) => return Err(LocalError::NotDir),
                (true, true) if has_children(&tx, dest.inode)? => {
                    return Err(LocalError::NotEmpty);
                }
                _ => {}
            }
            outcome.adopted = replace(&tx, &src, &dest, to, options, &mut outcome.discard)?;
        }

        let src = node_q(&tx, src.inode)?.ok_or(LocalError::NotFound)?;
        let remote_name = if new_name == src.name {
            src.remote_name
                .clone()
                .unwrap_or_else(|| new_name.to_owned())
        } else {
            remote_name_for(
                new_name,
                src.mime.as_deref().unwrap_or_default(),
                options.docs_mode,
            )
        };
        let from_parent = parent_folder_id(&tx, &src).ok().flatten();
        let old_path = path_q(&tx, src.inode)?;
        tx.execute(
            "UPDATE nodes SET parent_inode = ?2, name = ?3, remote_name = ?4 WHERE inode = ?1",
            params![to_i64(src.inode), to_i64(new_parent), new_name, remote_name],
        )?;
        match (from, to) {
            (Zone::Drive, Zone::Drive) => {
                if !outcome.adopted {
                    ensure_patch(&tx, &src, from_parent, options)?;
                }
            }
            (Zone::Drive, Zone::Trash) => {
                if let Some(drive_id) = &src.drive_id {
                    ensure_dirty(&tx, &src)?;
                    cancel(&tx, src.inode, &[OpKind::Patch])?;
                    let payload = OpPayload {
                        drive_id: Some(drive_id.clone()),
                        label: old_path,
                        ..OpPayload::default()
                    };
                    enqueue_now(&tx, src.inode, OpKind::Trash, &payload, options)?;
                }
                subtree_to_local(&tx, src.inode)?;
            }
            (Zone::Trash, Zone::Drive) => {
                if src.drive_id.is_some() {
                    ensure_dirty(&tx, &src)?;
                    let payload = OpPayload {
                        untrash: true,
                        ..OpPayload::default()
                    };
                    enqueue_now(&tx, src.inode, OpKind::Patch, &payload, options)?;
                }
                subtree_to_drive(&tx, src.inode, drive_of_folder(&folder).as_deref(), options)?;
            }
            _ => {}
        }
        tx.commit()?;
        Ok(outcome)
    }

    /// `unlink(2)`/`rmdir(2)`. In Drive folders the item is trashed (or deleted, with
    /// `delete_mode = "permanent"`) and hidden at once; in the desktop trash it is only
    /// forgotten. `rmdir` needs a listed, empty folder.
    pub fn unlink_node(
        &self,
        parent: u64,
        name: &str,
        dir: bool,
        options: &LocalOptions,
    ) -> Result<UnlinkOutcome, LocalError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let node = child_q(&tx, parent, name)?.ok_or(LocalError::NotFound)?;
        if is_fixed(&node) {
            return Err(LocalError::ReadOnly);
        }
        match (dir, node.kind.is_dir()) {
            (true, false) => return Err(LocalError::NotDir),
            (false, true) => return Err(LocalError::IsDir),
            _ => {}
        }
        let zone = zone_q(&tx, node.inode)?;
        if !matches!(zone, Zone::Drive | Zone::Trash) {
            return Err(LocalError::ReadOnly);
        }
        if dir && has_children(&tx, node.inode)? {
            return Err(LocalError::NotEmpty);
        }
        let mut outcome = UnlinkOutcome::default();
        let on_drive = node.drive_id.is_some() && node.state != LocalState::PendingCreate;
        if zone == Zone::Drive && on_drive {
            let kind = match options.delete_mode {
                DeleteMode::Trash => OpKind::Trash,
                DeleteMode::Permanent => OpKind::Delete,
            };
            tombstone(&tx, &node, kind, options, &mut outcome.discard)?;
        } else {
            delete_subtree(&tx, node.inode, &mut outcome.discard)?;
        }
        tx.commit()?;
        Ok(outcome)
    }

    // --- the queue ---

    /// Every queued operation, oldest first.
    pub fn queued_ops(&self) -> Result<Vec<QueuedOp>, StoreError> {
        let conn = self.lock();
        let sql = format!("SELECT {QUEUE_COLUMNS} FROM upload_queue ORDER BY id");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], op_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn queued_op(&self, id: i64) -> Result<Option<QueuedOp>, StoreError> {
        let conn = self.lock();
        let sql = format!("SELECT {QUEUE_COLUMNS} FROM upload_queue WHERE id = ?1");
        Ok(conn.query_row(&sql, [id], op_from_row).optional()?)
    }

    pub fn ops_for(&self, inode: u64) -> Result<Vec<QueuedOp>, StoreError> {
        ops_q(&self.lock(), inode)
    }

    pub fn enqueue_op(
        &self,
        inode: u64,
        kind: OpKind,
        payload: &OpPayload,
        next_at: i64,
    ) -> Result<(), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        enqueue(&tx, inode, kind, payload, next_at, now_ms())?;
        tx.commit()?;
        Ok(())
    }

    /// Makes the operations that failed before due at `now` ("Tentar novamente"); those
    /// that never ran keep their time. Returns how many changed.
    pub fn retry_failed_ops(&self, now: i64) -> Result<usize, StoreError> {
        let conn = self.lock();
        let changed = conn.execute(
            "UPDATE upload_queue SET next_at = ?1 WHERE attempts > 0 AND next_at > ?1",
            params![now],
        )?;
        Ok(changed)
    }

    /// Writes back payload, attempts, `next_at` and the last error.
    pub fn save_op(&self, op: &QueuedOp) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE upload_queue SET payload = ?2, attempts = ?3, next_at = ?4, last_error = ?5
             WHERE id = ?1",
            params![
                op.id,
                payload_json(&op.payload),
                op.attempts,
                op.next_at,
                op.last_error
            ],
        )?;
        Ok(())
    }

    /// Nodes that may have a staging file (so the rest can be cleaned up).
    pub fn staged_inodes(&self) -> Result<HashSet<u64>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare(
            "SELECT inode FROM nodes
             WHERE local_state IN ('dirty', 'pending_create', 'pending_delete', 'local')",
        )?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        Ok(rows.map(|row| row.map(to_u64)).collect::<Result<_, _>>()?)
    }

    /// An operation finished on Drive. `item` is what Drive now has for the node (after an
    /// upload, `mkdir` or patch); `keep` re-queues the operation instead of removing it.
    /// When nothing else is queued for the node it settles: clean (or trashed, in the
    /// desktop trash), or gone if it was deleted.
    pub fn settle(
        &self,
        op_id: i64,
        inode: u64,
        item: Option<&RemoteItem>,
        keep: Option<&QueuedOp>,
        docs_mode: DocsMode,
    ) -> Result<ChangeEffects, StoreError> {
        let mut effects = ChangeEffects::default();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        match keep {
            Some(op) => {
                tx.execute(
                    "UPDATE upload_queue SET payload = ?2, attempts = 0, next_at = ?3,
                                             last_error = NULL
                     WHERE id = ?1",
                    params![op.id, payload_json(&op.payload), op.next_at],
                )?;
            }
            None => {
                tx.execute("DELETE FROM upload_queue WHERE id = ?1", [op_id])?;
            }
        }
        let Some(node) = node_q(&tx, inode)? else {
            tx.commit()?;
            return Ok(effects);
        };
        if let Some(item) = item {
            record_remote(&tx, &node, item, &mut effects)?;
        }
        let node = node_q(&tx, inode)?.unwrap_or(node);
        if ops_q(&tx, inode)?.is_empty() {
            let zone = zone_q(&tx, inode)?;
            match (node.state, zone, node.drive_id.is_some()) {
                (LocalState::PendingDelete, ..) => {
                    tx.execute("DELETE FROM nodes WHERE inode = ?1", [to_i64(inode)])?;
                }
                (_, Zone::Trash, true) => set_state(&tx, inode, LocalState::Trashed)?,
                (_, Zone::Trash, false) => set_state(&tx, inode, LocalState::Local)?,
                (LocalState::Dirty | LocalState::PendingCreate, _, true) => {
                    set_state(&tx, inode, LocalState::Clean)?;
                    if let Some(parent) = node.parent {
                        effects.entries.extend(renumber(&tx, parent, docs_mode)?);
                    }
                    effects.inodes.push(inode);
                }
                _ => {}
            }
        } else if node.state == LocalState::PendingCreate && node.drive_id.is_some() {
            set_state(&tx, inode, LocalState::Dirty)?;
        }
        tx.commit()?;
        Ok(effects)
    }

    /// Drive parent a node should have now (`None` while its folder is not on Drive yet).
    pub fn desired_parent(&self, inode: u64) -> Result<Option<String>, StoreError> {
        let conn = self.lock();
        let Some(node) = node_q(&conn, inode)? else {
            return Ok(None);
        };
        parent_folder_id(&conn, &node)
    }
}

/// Writes what Drive reported for the node's item, keeping local name, place and state. A
/// clean copy of the same item in the same folder (the poller saw our own change first) is
/// dropped, so the node is its only appearance there.
fn record_remote(
    tx: &Transaction<'_>,
    node: &Node,
    item: &RemoteItem,
    effects: &mut ChangeEffects,
) -> Result<(), StoreError> {
    let own_item = node.target_id.is_none();
    if own_item && let Some(parent) = node.parent {
        let echoes: Vec<(i64, String)> = {
            let mut stmt = tx.prepare(
                "SELECT inode, name FROM nodes WHERE parent_inode = ?1 AND drive_id = ?2
                 AND inode != ?3 AND local_state = 'clean'",
            )?;
            let rows = stmt.query_map(
                params![to_i64(parent), item.drive_id, to_i64(node.inode)],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )?;
            rows.collect::<Result<_, _>>()?
        };
        for (inode, name) in echoes {
            tx.execute("DELETE FROM nodes WHERE inode = ?1", [inode])?;
            effects.entries.push((parent, name));
        }
    }
    tx.execute(
        "UPDATE nodes SET drive_id = CASE WHEN ?2 THEN coalesce(drive_id, ?3) ELSE drive_id END,
             kind = CASE WHEN kind = 'file' OR kind = 'folder' THEN ?4 ELSE kind END,
             mime = ?5, size = ?6, mtime = ?7, md5 = ?8, version = ?9, writable = ?10,
             link = coalesce(?11, link),
             shared_drive = coalesce(shared_drive, ?12),
             ctime = CASE WHEN drive_id IS NULL THEN ?13 ELSE ctime END
         WHERE inode = ?1",
        params![
            to_i64(node.inode),
            own_item,
            item.drive_id,
            item.kind.as_str(),
            item.mime,
            to_i64(item.size),
            item.mtime_ms,
            item.md5,
            item.version.map(to_i64),
            item.writable,
            item.link,
            item.shared_drive,
            item.ctime_ms,
        ],
    )?;
    Ok(())
}

/// Removes `dest` so `src` can take its name. Returns whether `src` adopted `dest`'s Drive
/// file (a new local file replacing a Drive file: its upload becomes a new version).
fn replace(
    tx: &Transaction<'_>,
    src: &Node,
    dest: &Node,
    to: Zone,
    options: &LocalOptions,
    discard: &mut Vec<u64>,
) -> Result<bool, StoreError> {
    if to == Zone::Trash {
        delete_subtree(tx, dest.inode, discard)?;
        return Ok(false);
    }
    let adopt = src.kind == NodeKind::File
        && dest.kind == NodeKind::File
        && src.drive_id.is_none()
        && src.state == LocalState::PendingCreate
        && dest.drive_id.is_some()
        && dest.writable;
    if adopt {
        let patch = ops_q(tx, dest.inode)?
            .into_iter()
            .find(|op| op.kind == OpKind::Patch);
        delete_subtree(tx, dest.inode, discard)?;
        tx.execute(
            "UPDATE nodes SET drive_id = ?2, md5 = ?3, version = ?4, ctime = ?5, writable = ?6,
                 shared_drive = ?7, target_id = ?8, link = ?9, mime = coalesce(mime, ?10),
                 remote_name = ?11, local_state = 'dirty'
             WHERE inode = ?1",
            params![
                to_i64(src.inode),
                dest.drive_id,
                dest.md5,
                dest.version.map(to_i64),
                dest.ctime_ms,
                dest.writable,
                dest.shared_drive,
                dest.target_id,
                dest.link,
                dest.mime,
                dest.remote_name,
            ],
        )?;
        tx.execute(
            "UPDATE upload_queue SET next_at = max(next_at, ?2) WHERE inode = ?1",
            params![to_i64(src.inode), options.upload_at],
        )?;
        if let Some(patch) = patch {
            enqueue_now(tx, src.inode, OpKind::Patch, &patch.payload, options)?;
        }
        return Ok(true);
    }
    if dest.drive_id.is_some() && dest.state != LocalState::PendingCreate {
        tombstone(tx, dest, OpKind::Trash, options, discard)?;
    } else {
        delete_subtree(tx, dest.inode, discard)?;
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::*;
    use crate::drive::mime;

    const UID: u32 = 1000;

    fn options() -> LocalOptions {
        LocalOptions {
            docs_mode: DocsMode::Shortcut,
            delete_mode: DeleteMode::Trash,
            now_ms: 1_000,
            upload_at: 3_000,
        }
    }

    fn remote(id: &str, name: &str, folder: bool) -> RemoteItem {
        RemoteItem {
            drive_id: id.into(),
            name: name.into(),
            kind: if folder {
                NodeKind::Folder
            } else {
                NodeKind::File
            },
            mime: if folder {
                mime::FOLDER.into()
            } else {
                "text/plain".into()
            },
            size: if folder { 0 } else { 3 },
            mtime_ms: 500,
            ctime_ms: 100,
            md5: (!folder).then(|| format!("md5-{id}")),
            version: Some(1),
            target_id: None,
            shared_drive: None,
            link: None,
            writable: true,
        }
    }

    /// My Drive (ROOT) with "Docs" (d1, holding n1 "nota.txt") and "a.txt" (a).
    fn tree() -> (Store, u64) {
        let store = Store::open_in_memory().unwrap();
        store.set_drive_id(MY_DRIVE_INODE, "ROOT").unwrap();
        store
            .replace_children(
                MY_DRIVE_INODE,
                &[remote("d1", "Docs", true), remote("a", "a.txt", false)],
                DocsMode::Shortcut,
                1,
            )
            .unwrap();
        let docs = store.child(MY_DRIVE_INODE, "Docs").unwrap().unwrap().inode;
        store
            .replace_children(
                docs,
                &[remote("n1", "nota.txt", false)],
                DocsMode::Shortcut,
                1,
            )
            .unwrap();
        (store, docs)
    }

    fn kinds(store: &Store, inode: u64) -> Vec<OpKind> {
        store
            .ops_for(inode)
            .unwrap()
            .into_iter()
            .map(|op| op.kind)
            .collect()
    }

    fn trash_dirs(store: &Store) -> (u64, u64) {
        let o = options();
        let trash = store
            .create_node(ROOT_INODE, ".Trash-1000", true, UID, &o)
            .unwrap();
        let files = store
            .create_node(trash.inode, "files", true, UID, &o)
            .unwrap();
        store
            .create_node(trash.inode, "info", true, UID, &o)
            .unwrap();
        (trash.inode, files.inode)
    }

    #[test]
    fn deleted_items_remember_where_they_were() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        store.unlink_node(docs, "nota.txt", false, &o).unwrap();
        let op = &store.ops_for(nota.inode).unwrap()[0];
        assert_eq!(op.payload.label.as_deref(), Some("My Drive/Docs/nota.txt"));
        let (_, files) = trash_dirs(&store);
        store
            .rename_node(MY_DRIVE_INODE, "a.txt", files, "a.txt", false, &o)
            .unwrap();
        let a = store.child(files, "a.txt").unwrap().unwrap();
        let op = &store.ops_for(a.inode).unwrap()[0];
        assert_eq!(op.payload.label.as_deref(), Some("My Drive/a.txt"));
    }

    #[test]
    fn zones() {
        let (store, docs) = tree();
        assert_eq!(store.zone(ROOT_INODE).unwrap(), Zone::Root);
        assert_eq!(store.zone(MY_DRIVE_INODE).unwrap(), Zone::Drive);
        assert_eq!(store.zone(docs).unwrap(), Zone::Drive);
        assert_eq!(store.zone(SHARED_DRIVES_INODE).unwrap(), Zone::ReadOnly);
        assert_eq!(store.zone(SHARED_WITH_ME_INODE).unwrap(), Zone::ReadOnly);
        let (trash, files) = trash_dirs(&store);
        assert_eq!(store.zone(trash).unwrap(), Zone::Trash);
        assert_eq!(store.zone(files).unwrap(), Zone::Trash);
        assert!(is_trash_dir_name(".Trash-1000", 1000));
        assert!(!is_trash_dir_name(".Trash-1001", 1000));
        assert!(!is_trash_dir_name(".Trash", 1000));
    }

    #[test]
    fn the_root_only_takes_the_desktop_trash() {
        let store = Store::open_in_memory().unwrap();
        let o = options();
        for (name, dir) in [("notes.txt", false), ("Pasta", true), (".Trash", true)] {
            assert!(matches!(
                store.create_node(ROOT_INODE, name, dir, UID, &o),
                Err(LocalError::ReadOnly)
            ));
        }
        assert!(matches!(
            store.create_node(SHARED_WITH_ME_INODE, "x", false, UID, &o),
            Err(LocalError::ReadOnly)
        ));
        let trash = store
            .create_node(ROOT_INODE, ".Trash-1000", true, UID, &o)
            .unwrap();
        assert_eq!(trash.state, LocalState::Local);
        assert!(store.queued_ops().unwrap().is_empty());
    }

    #[test]
    fn new_files_and_folders_queue_their_creation() {
        let (store, docs) = tree();
        let o = options();
        let folder = store.create_node(docs, "Nova", true, UID, &o).unwrap();
        assert_eq!(folder.state, LocalState::PendingCreate);
        assert_eq!(folder.listed_at, Some(o.now_ms));
        let file = store
            .create_node(folder.inode, "x.txt", false, UID, &o)
            .unwrap();
        assert_eq!(file.drive_id, None);
        let queue = store.queued_ops().unwrap();
        assert_eq!(
            queue
                .iter()
                .map(|op| (op.inode, op.kind, op.next_at))
                .collect::<Vec<_>>(),
            [
                (folder.inode, OpKind::Mkdir, o.now_ms),
                (file.inode, OpKind::Upload, o.upload_at)
            ]
        );
        assert!(matches!(
            store.create_node(docs, "nota.txt", false, UID, &o),
            Err(LocalError::Exists)
        ));
        assert!(matches!(
            store.create_node(docs, &"x".repeat(256), false, UID, &o),
            Err(LocalError::NameTooLong)
        ));
    }

    #[test]
    fn local_work_is_not_overwritten_by_listings_or_changes() {
        let (store, docs) = tree();
        let o = options();
        let new = store.create_node(docs, "novo.txt", false, UID, &o).unwrap();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        store.begin_write(nota.inode, &o).unwrap();
        // A listing that lacks both (the new file is not on Drive; nota is edited here).
        store
            .replace_children(
                docs,
                &[remote("n2", "novo.txt", false)],
                DocsMode::Shortcut,
                9,
            )
            .unwrap();
        assert_eq!(store.node(new.inode).unwrap().unwrap().name, "novo.txt");
        let nota = store.node(nota.inode).unwrap().unwrap();
        assert_eq!(nota.state, LocalState::Dirty);
        // The remote "novo.txt" gets a numbered name: the local one keeps its name.
        let n2 = store.nodes_with_drive_id("n2").unwrap();
        assert_eq!(n2[0].name, "novo (2).txt");
        // A remote change to the edited file waits for the upload.
        let edited = RemoteItem {
            md5: Some("other".into()),
            ..remote("n1", "renamed.txt", false)
        };
        let effects = store
            .apply_update(&edited, &["d1".into()], DocsMode::Shortcut)
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(store.node(nota.inode).unwrap().unwrap().name, "nota.txt");
        assert!(
            store
                .apply_removal("n1", true, DocsMode::Shortcut)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_folder_holding_unsynced_files_survives_its_remote_removal() {
        let (store, docs) = tree();
        store
            .create_node(docs, "novo.txt", false, UID, &options())
            .unwrap();
        store
            .apply_removal("d1", false, DocsMode::Shortcut)
            .unwrap();
        assert!(store.node(docs).unwrap().is_some());
        store
            .replace_children(MY_DRIVE_INODE, &[], DocsMode::Shortcut, 9)
            .unwrap();
        assert!(store.child(docs, "novo.txt").unwrap().is_some());
    }

    #[test]
    fn renaming_queues_one_patch_from_the_original_parent() {
        let (store, docs) = tree();
        let o = options();
        let a = store.child(MY_DRIVE_INODE, "a.txt").unwrap().unwrap();
        store
            .rename_node(MY_DRIVE_INODE, "a.txt", docs, "b.txt", false, &o)
            .unwrap();
        store
            .rename_node(docs, "b.txt", docs, "c.txt", false, &o)
            .unwrap();
        let moved = store.node(a.inode).unwrap().unwrap();
        assert_eq!(
            (
                moved.parent,
                moved.name.as_str(),
                moved.remote_name.as_deref()
            ),
            (Some(docs), "c.txt", Some("c.txt"))
        );
        assert_eq!(moved.state, LocalState::Dirty);
        let ops = store.ops_for(a.inode).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].payload.from_parent.as_deref(), Some("ROOT"));
        assert!(store.child(MY_DRIVE_INODE, "a.txt").unwrap().is_none());
    }

    #[test]
    fn invalid_renames_are_refused() {
        let (store, docs) = tree();
        let o = options();
        assert!(matches!(
            store.rename_node(MY_DRIVE_INODE, "Docs", docs, "inside", false, &o),
            Err(LocalError::Invalid)
        ));
        assert!(matches!(
            store.rename_node(ROOT_INODE, "My Drive", ROOT_INODE, "X", false, &o),
            Err(LocalError::ReadOnly)
        ));
        assert!(matches!(
            store.rename_node(
                MY_DRIVE_INODE,
                "a.txt",
                SHARED_WITH_ME_INODE,
                "a.txt",
                false,
                &o
            ),
            Err(LocalError::ReadOnly)
        ));
        assert!(matches!(
            store.rename_node(MY_DRIVE_INODE, "a.txt", MY_DRIVE_INODE, "Docs", false, &o),
            Err(LocalError::IsDir)
        ));
        store.create_node(docs, "z.txt", false, UID, &o).unwrap();
        assert!(matches!(
            store.rename_node(MY_DRIVE_INODE, "a.txt", docs, "z.txt", true, &o),
            Err(LocalError::Exists)
        ));
        assert!(matches!(
            store.rename_node(MY_DRIVE_INODE, "missing", docs, "q", false, &o),
            Err(LocalError::NotFound)
        ));
    }

    #[test]
    fn an_atomic_save_becomes_a_new_version_of_the_file() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        let temp = store
            .create_node(docs, "nota.txt.Xa1b2", false, UID, &o)
            .unwrap();
        let outcome = store
            .rename_node(docs, "nota.txt.Xa1b2", docs, "nota.txt", false, &o)
            .unwrap();
        assert!(outcome.adopted);
        assert_eq!(outcome.discard, [nota.inode]);
        assert_eq!(store.node(nota.inode).unwrap(), None);
        let saved = store.child(docs, "nota.txt").unwrap().unwrap();
        assert_eq!(saved.inode, temp.inode);
        assert_eq!(saved.drive_id.as_deref(), Some("n1"));
        assert_eq!(saved.md5.as_deref(), Some("md5-n1"));
        assert_eq!(saved.state, LocalState::Dirty);
        assert_eq!(kinds(&store, temp.inode), [OpKind::Upload]);
        assert!(store.ops_for(nota.inode).unwrap().is_empty());
    }

    #[test]
    fn replacing_a_synced_file_with_another_trashes_the_replaced_one() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        store
            .rename_node(MY_DRIVE_INODE, "a.txt", docs, "nota.txt", false, &o)
            .unwrap();
        let ops = store.ops_for(nota.inode).unwrap();
        assert_eq!(ops.len(), 1);
        assert_eq!(ops[0].kind, OpKind::Trash);
        assert_eq!(ops[0].payload.drive_id.as_deref(), Some("n1"));
        let moved = store.child(docs, "nota.txt").unwrap().unwrap();
        assert_eq!(moved.drive_id.as_deref(), Some("a"));
    }

    #[test]
    fn unlink_trashes_on_drive_and_forgets_new_files() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        store.unlink_node(docs, "nota.txt", false, &o).unwrap();
        assert!(store.child(docs, "nota.txt").unwrap().is_none());
        assert_eq!(
            store.node(nota.inode).unwrap().unwrap().state,
            LocalState::PendingDelete
        );
        assert_eq!(kinds(&store, nota.inode), [OpKind::Trash]);
        // The name is free again at once.
        store.create_node(docs, "nota.txt", false, UID, &o).unwrap();
        let new = store.child(docs, "nota.txt").unwrap().unwrap();
        store.unlink_node(docs, "nota.txt", false, &o).unwrap();
        assert_eq!(store.node(new.inode).unwrap(), None);
        assert!(store.ops_for(new.inode).unwrap().is_empty());

        let permanent = LocalOptions {
            delete_mode: DeleteMode::Permanent,
            ..o
        };
        let a = store.child(MY_DRIVE_INODE, "a.txt").unwrap().unwrap();
        store
            .unlink_node(MY_DRIVE_INODE, "a.txt", false, &permanent)
            .unwrap();
        assert_eq!(kinds(&store, a.inode), [OpKind::Delete]);

        // Docs only holds the hidden, deleted nota.txt: not empty once something is added.
        store.create_node(docs, "keep.txt", false, UID, &o).unwrap();
        assert!(matches!(
            store.unlink_node(MY_DRIVE_INODE, "Docs", true, &o),
            Err(LocalError::NotEmpty)
        ));
        assert!(matches!(
            store.unlink_node(MY_DRIVE_INODE, "Docs", false, &o),
            Err(LocalError::IsDir)
        ));
    }

    #[test]
    fn the_desktop_trash_trashes_restores_and_forgets() {
        let (store, docs) = tree();
        let o = options();
        let (_, files) = trash_dirs(&store);
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        // Dolphin's "Move to Trash": a rename into .Trash-1000/files.
        store
            .rename_node(docs, "nota.txt", files, "nota.txt", false, &o)
            .unwrap();
        assert_eq!(kinds(&store, nota.inode), [OpKind::Trash]);
        let queued = store.ops_for(nota.inode).unwrap();
        let effects = store
            .settle(queued[0].id, nota.inode, None, None, DocsMode::Shortcut)
            .unwrap();
        assert!(effects.is_empty());
        assert_eq!(
            store.node(nota.inode).unwrap().unwrap().state,
            LocalState::Trashed
        );
        // Drive reports it trashed: it stays in the desktop trash.
        store
            .apply_removal("n1", false, DocsMode::Shortcut)
            .unwrap();
        assert!(store.child(files, "nota.txt").unwrap().is_some());

        // Restore: back into Docs, untrashed on Drive.
        store
            .rename_node(files, "nota.txt", docs, "nota.txt", false, &o)
            .unwrap();
        let ops = store.ops_for(nota.inode).unwrap();
        assert_eq!(ops.len(), 1);
        assert!(ops[0].kind == OpKind::Patch && ops[0].payload.untrash);

        // Trash again, then empty the desktop trash: only local.
        store
            .rename_node(docs, "nota.txt", files, "nota.txt", false, &o)
            .unwrap();
        for op in store.ops_for(nota.inode).unwrap() {
            store
                .settle(op.id, nota.inode, None, None, DocsMode::Shortcut)
                .unwrap();
        }
        store.unlink_node(files, "nota.txt", false, &o).unwrap();
        assert_eq!(store.node(nota.inode).unwrap(), None);
        assert!(store.queued_ops().unwrap().is_empty());

        // A new file trashed before reaching Drive just becomes local.
        let new = store
            .create_node(docs, "draft.txt", false, UID, &o)
            .unwrap();
        store
            .rename_node(docs, "draft.txt", files, "draft.txt", false, &o)
            .unwrap();
        assert_eq!(
            store.node(new.inode).unwrap().unwrap().state,
            LocalState::Local
        );
        assert!(store.ops_for(new.inode).unwrap().is_empty());
        // ...and is created on Drive if it comes back.
        store
            .rename_node(files, "draft.txt", docs, "draft.txt", false, &o)
            .unwrap();
        assert_eq!(kinds(&store, new.inode), [OpKind::Upload]);
    }

    #[test]
    fn editor_scratch_files_stay_local() {
        let (store, docs) = tree();
        let o = options();
        for name in [".nota.txt.kate-swp", ".~lock.plano.odt#", "~$plano.docx"] {
            let node = store.create_node(docs, name, false, UID, &o).unwrap();
            assert_eq!(node.state, LocalState::Local, "{name}");
        }
        assert!(store.queued_ops().unwrap().is_empty());

        // A GTK atomic save: the scratch file replaces nota.txt as its new version.
        store
            .create_node(docs, ".goutputstream-AB12", false, UID, &o)
            .unwrap();
        let outcome = store
            .rename_node(docs, ".goutputstream-AB12", docs, "nota.txt", false, &o)
            .unwrap();
        assert!(outcome.adopted);
        let saved = store.child(docs, "nota.txt").unwrap().unwrap();
        assert_eq!(
            (saved.drive_id.as_deref(), saved.state),
            (Some("n1"), LocalState::Dirty)
        );
        assert_eq!(kinds(&store, saved.inode), [OpKind::Upload]);

        // Renamed to a real name it is uploaded; back to a scratch name it is not.
        store
            .rename_node(docs, ".~lock.plano.odt#", docs, "plano.odt", false, &o)
            .unwrap();
        let plano = store.child(docs, "plano.odt").unwrap().unwrap();
        assert_eq!(plano.state, LocalState::PendingCreate);
        assert_eq!(kinds(&store, plano.inode), [OpKind::Upload]);
        store
            .rename_node(docs, "plano.odt", docs, "~$plano.odt", false, &o)
            .unwrap();
        let plano = store.node(plano.inode).unwrap().unwrap();
        assert_eq!(plano.state, LocalState::Local);
        assert!(store.ops_for(plano.inode).unwrap().is_empty());

        // Deleting one never reaches Drive.
        store
            .unlink_node(docs, ".nota.txt.kate-swp", false, &o)
            .unwrap();
        assert!(kinds(&store, saved.inode) == [OpKind::Upload]);
        assert_eq!(store.queued_ops().unwrap().len(), 1);
    }

    #[test]
    fn retry_makes_only_failed_ops_due() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        store.begin_write(nota.inode, &o).unwrap();
        store.finish_write(nota.inode, 10, 7_000, 9_000).unwrap();
        assert_eq!(store.retry_failed_ops(1_000).unwrap(), 0);
        let mut op = store.ops_for(nota.inode).unwrap().remove(0);
        op.attempts = 2;
        op.next_at = 600_000;
        store.save_op(&op).unwrap();
        assert_eq!(store.retry_failed_ops(1_000).unwrap(), 1);
        assert_eq!(store.ops_for(nota.inode).unwrap()[0].next_at, 1_000);
    }

    #[test]
    fn writing_queues_an_upload_once() {
        let (store, docs) = tree();
        let o = options();
        let nota = store.child(docs, "nota.txt").unwrap().unwrap();
        assert_eq!(
            store.begin_write(nota.inode, &o).unwrap().state,
            LocalState::Clean
        );
        assert_eq!(
            store.begin_write(nota.inode, &o).unwrap().state,
            LocalState::Dirty
        );
        assert_eq!(kinds(&store, nota.inode), [OpKind::Upload]);
        store.finish_write(nota.inode, 10, 7_000, 9_000).unwrap();
        let op = &store.ops_for(nota.inode).unwrap()[0];
        assert_eq!(op.next_at, 9_000);
        assert_eq!(store.node(nota.inode).unwrap().unwrap().size, 10);
        assert!(matches!(
            store.begin_write(docs, &o),
            Err(LocalError::IsDir)
        ));
    }

    #[test]
    fn settling_marks_clean_and_records_the_drive_id() {
        let (store, docs) = tree();
        let o = options();
        let new = store.create_node(docs, "novo.txt", false, UID, &o).unwrap();
        // The poller saw the new file before the upload settled.
        store
            .apply_update(
                &remote("n9", "novo.txt", false),
                &["d1".into()],
                DocsMode::Shortcut,
            )
            .unwrap();
        assert_eq!(store.nodes_with_drive_id("n9").unwrap().len(), 1);
        let op = store.ops_for(new.inode).unwrap().remove(0);
        let effects = store
            .settle(
                op.id,
                new.inode,
                Some(&remote("n9", "novo.txt", false)),
                None,
                DocsMode::Shortcut,
            )
            .unwrap();
        let settled = store.node(new.inode).unwrap().unwrap();
        assert_eq!(settled.drive_id.as_deref(), Some("n9"));
        assert_eq!(settled.state, LocalState::Clean);
        assert_eq!(settled.name, "novo.txt");
        assert_eq!(store.nodes_with_drive_id("n9").unwrap().len(), 1);
        assert!(effects.entries.contains(&(docs, "novo (2).txt".into())));
        assert!(store.queued_ops().unwrap().is_empty());
    }
}
