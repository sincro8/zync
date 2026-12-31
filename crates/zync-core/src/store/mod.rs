//! Per-account SQLite database: the node tree (stable inodes), cache index, pins and sync
//! state. A Drive item may appear in several folders (a shared folder seen from
//! `Shared with me/` and through a shortcut in `My Drive/`): `drive_id` is unique per
//! parent, and each appearance is its own node.

mod local;
mod names;
mod schema;
mod tree;

use std::collections::HashSet;
use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rusqlite::types::Type;
use rusqlite::{Connection, OptionalExtension, Row, params};

pub use local::{
    LocalError, LocalOptions, OpKind, OpPayload, QueuedOp, RenameOutcome, UnlinkOutcome, Zone,
    is_trash_dir_name,
};
pub use names::{
    MAX_NAME_BYTES, UNTITLED, base_name, conflict_copy_name, doc_extension, is_local_only,
    numbered, remote_name_for,
};

use crate::config::create_private_dir;
use crate::drive::File;
use crate::time::now_ms;

/// FUSE root (`FUSE_ROOT_ID`): the account folder, `~/Google Drive/<email>/`.
pub const ROOT_INODE: u64 = 1;
pub const MY_DRIVE_INODE: u64 = 2;
pub const SHARED_DRIVES_INODE: u64 = 3;
pub const SHARED_WITH_ME_INODE: u64 = 4;
/// Folder names of the mount are not translated (ADR 0007).
pub const MY_DRIVE_NAME: &str = "My Drive";
pub const SHARED_DRIVES_NAME: &str = "Shared drives";
pub const SHARED_WITH_ME_NAME: &str = "Shared with me";

const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not prepare {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("the database schema ({found}) is newer than this Zync supports ({supported})")]
    TooNew { found: i64, supported: i64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum NodeKind {
    Root,
    MyDrive,
    SharedDrives,
    SharedDrive,
    SharedWithMe,
    Folder,
    File,
    /// Native Google file (Docs, Sheets…), shown as `.gdoc`/`.gsheet`/… or exported.
    GDoc,
    /// Drive shortcut whose target is not reachable: an empty file.
    Shortcut,
}

impl NodeKind {
    pub fn as_str(self) -> &'static str {
        match self {
            NodeKind::Root => "root",
            NodeKind::MyDrive => "mydrive",
            NodeKind::SharedDrives => "shared_drives",
            NodeKind::SharedDrive => "shared_drive",
            NodeKind::SharedWithMe => "shared_with_me",
            NodeKind::Folder => "folder",
            NodeKind::File => "file",
            NodeKind::GDoc => "gdoc",
            NodeKind::Shortcut => "shortcut",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "root" => NodeKind::Root,
            "mydrive" => NodeKind::MyDrive,
            "shared_drives" => NodeKind::SharedDrives,
            "shared_drive" => NodeKind::SharedDrive,
            "shared_with_me" => NodeKind::SharedWithMe,
            "folder" => NodeKind::Folder,
            "file" => NodeKind::File,
            "gdoc" => NodeKind::GDoc,
            "shortcut" => NodeKind::Shortcut,
            _ => return None,
        })
    }

    pub fn is_dir(self) -> bool {
        matches!(
            self,
            NodeKind::Root
                | NodeKind::MyDrive
                | NodeKind::SharedDrives
                | NodeKind::SharedDrive
                | NodeKind::SharedWithMe
                | NodeKind::Folder
        )
    }

    /// Directories whose children come from Drive (everything but the account root).
    pub fn is_listable(self) -> bool {
        self.is_dir() && self != NodeKind::Root
    }

    /// Directories that are Drive folders (children: `'<id>' in parents`).
    pub fn is_drive_folder(self) -> bool {
        matches!(
            self,
            NodeKind::MyDrive | NodeKind::Folder | NodeKind::SharedDrive
        )
    }

    /// Kind of a listed Drive item, before shortcut resolution.
    pub fn of(file: &File) -> Self {
        if file.is_folder() {
            NodeKind::Folder
        } else if file.is_shortcut() {
            NodeKind::Shortcut
        } else if file.is_google_doc() {
            NodeKind::GDoc
        } else {
            NodeKind::File
        }
    }
}

/// How a node relates to Drive (`nodes.local_state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LocalState {
    /// Mirrors Drive.
    Clean,
    /// Has queued operations (content or metadata) for its Drive item.
    Dirty,
    /// Created locally; no Drive item yet (its upload or `mkdir` is queued).
    PendingCreate,
    /// Removed locally and hidden; the trash (or delete) is queued.
    PendingDelete,
    /// Never synced: the `.Trash-$UID` folder of the desktop and what it holds besides
    /// trashed Drive items.
    Local,
    /// A Drive item in the desktop trash, mirroring Drive's trash.
    Trashed,
}

impl LocalState {
    pub fn as_str(self) -> &'static str {
        match self {
            LocalState::Clean => "clean",
            LocalState::Dirty => "dirty",
            LocalState::PendingCreate => "pending_create",
            LocalState::PendingDelete => "pending_delete",
            LocalState::Local => "local",
            LocalState::Trashed => "trashed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "clean" => LocalState::Clean,
            "dirty" => LocalState::Dirty,
            "pending_create" => LocalState::PendingCreate,
            "pending_delete" => LocalState::PendingDelete,
            "local" => LocalState::Local,
            "trashed" => LocalState::Trashed,
            _ => return None,
        })
    }

    /// Queued work owns the node: listings and remote changes leave it alone.
    pub fn is_owned(self) -> bool {
        matches!(
            self,
            LocalState::Dirty | LocalState::PendingCreate | LocalState::PendingDelete
        )
    }

    /// The node may have its content in a staging file instead of the cache.
    pub fn may_be_staged(self) -> bool {
        matches!(
            self,
            LocalState::Dirty
                | LocalState::PendingCreate
                | LocalState::PendingDelete
                | LocalState::Local
        )
    }
}

/// SQL list of the owned states, for `local_state IN (...)`.
pub(crate) const OWNED_STATES: &str = "'dirty', 'pending_create', 'pending_delete'";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub inode: u64,
    pub drive_id: Option<String>,
    pub parent: Option<u64>,
    pub name: String,
    pub remote_name: Option<String>,
    pub kind: NodeKind,
    /// Effective MIME type (the target's, for a resolved shortcut).
    pub mime: Option<String>,
    pub size: u64,
    /// Unix milliseconds (`modifiedTime`).
    pub mtime_ms: i64,
    /// Unix milliseconds (`createdTime`).
    pub ctime_ms: i64,
    pub md5: Option<String>,
    pub version: Option<u64>,
    /// Last complete listing of a directory, Unix milliseconds.
    pub listed_at: Option<i64>,
    /// For a shortcut: the item it points to.
    pub target_id: Option<String>,
    /// Shared drive the item lives in.
    pub shared_drive: Option<String>,
    /// `webViewLink` (Google Docs shortcuts open it).
    pub link: Option<String>,
    pub state: LocalState,
    /// Drive lets the user change it (`canEdit` for files, `canAddChildren` for folders).
    pub writable: bool,
}

impl Node {
    /// The Drive item whose children are listed and whose bytes are downloaded: the target
    /// of a shortcut, otherwise the item itself.
    pub fn remote_id(&self) -> Option<&str> {
        self.target_id.as_deref().or(self.drive_id.as_deref())
    }

    /// The name the item has (or should have) on Drive: `remote_name` when it differs from
    /// the local one, otherwise the local name.
    pub fn drive_name(&self) -> &str {
        self.remote_name.as_deref().unwrap_or(&self.name)
    }

    /// Identifies the remote content: cached bytes are valid while the tag stays the same.
    pub fn content_tag(&self) -> String {
        content_tag(self.md5.as_deref(), self.version, self.mtime_ms)
    }
}

pub fn content_tag(md5: Option<&str>, version: Option<u64>, mtime_ms: i64) -> String {
    match (md5, version) {
        (Some(md5), _) => format!("md5:{md5}"),
        (None, Some(version)) => format!("v:{version}"),
        (None, None) => format!("t:{mtime_ms}"),
    }
}

/// A Drive item as it should appear in one folder (shortcuts already resolved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteItem {
    /// The item's own id (the shortcut's, for a shortcut).
    pub drive_id: String,
    pub name: String,
    pub kind: NodeKind,
    pub mime: String,
    pub size: u64,
    pub mtime_ms: i64,
    pub ctime_ms: i64,
    pub md5: Option<String>,
    pub version: Option<u64>,
    pub target_id: Option<String>,
    pub shared_drive: Option<String>,
    pub link: Option<String>,
    pub writable: bool,
}

impl RemoteItem {
    /// The item as listed; a shortcut stays an empty `Shortcut` until resolved.
    pub fn from_file(file: &File) -> Self {
        let kind = NodeKind::of(file);
        let mtime_ms = file.modified_time.map_or(0, |time| time.timestamp_millis());
        let writable = file.capabilities.is_none_or(|caps| {
            if kind == NodeKind::Folder {
                caps.can_add_children.unwrap_or(caps.can_edit)
            } else {
                caps.can_edit
            }
        });
        Self {
            drive_id: file.id.clone(),
            name: file.name.clone(),
            kind,
            mime: file.mime_type.clone(),
            size: if kind == NodeKind::File {
                file.size.unwrap_or(0)
            } else {
                0
            },
            mtime_ms,
            ctime_ms: file
                .created_time
                .map_or(mtime_ms, |time| time.timestamp_millis()),
            md5: file.md5_checksum.clone(),
            version: file.version,
            target_id: None,
            shared_drive: file.drive_id.clone(),
            link: file.web_view_link.clone(),
            writable,
        }
    }

    pub(crate) fn content_tag(&self) -> String {
        content_tag(self.md5.as_deref(), self.version, self.mtime_ms)
    }
}

/// What a folder listing changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ListingChanges {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

/// What the kernel and the content cache must forget after a change.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeEffects {
    /// Attributes and data changed.
    pub inodes: Vec<u64>,
    /// `(parent, name)` entries that are gone (removed, renamed or moved away).
    pub entries: Vec<(u64, String)>,
    /// Drive ids whose cached bytes are outdated.
    pub stale_content: Vec<String>,
}

impl ChangeEffects {
    pub fn is_empty(&self) -> bool {
        self.inodes.is_empty() && self.entries.is_empty() && self.stale_content.is_empty()
    }
}

/// Row of `cache_entries`: which 4 MiB chunks of a file are on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheEntry {
    pub drive_id: String,
    pub size: u64,
    pub chunk_bits: Vec<u8>,
    pub complete: bool,
    pub last_used: i64,
    pub pinned: bool,
    /// [`Node::content_tag`] of the cached bytes (column `md5`).
    pub tag: Option<String>,
    /// Bytes present on disk.
    pub bytes: u64,
}

pub struct Store {
    conn: Mutex<Connection>,
}

const NODE_COLUMNS: &str = "inode, drive_id, parent_inode, name, remote_name, kind, mime, size, \
                            mtime, ctime, md5, version, listed_at, target_id, shared_drive, link, \
                            local_state, writable";

const CACHE_COLUMNS: &str = "drive_id, size, chunk_bits, complete, last_used, pinned, md5, bytes";

pub(crate) fn to_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

pub(crate) fn to_u64(value: i64) -> u64 {
    u64::try_from(value).unwrap_or(0)
}

pub(crate) fn node_from_row(row: &Row<'_>) -> rusqlite::Result<Node> {
    let kind: String = row.get(5)?;
    let kind = NodeKind::parse(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(5, Type::Text, format!("kind {kind:?}").into())
    })?;
    let state: String = row.get(16)?;
    let state = LocalState::parse(&state).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(16, Type::Text, format!("state {state:?}").into())
    })?;
    Ok(Node {
        inode: to_u64(row.get(0)?),
        drive_id: row.get(1)?,
        parent: row.get::<_, Option<i64>>(2)?.map(to_u64),
        name: row.get(3)?,
        remote_name: row.get(4)?,
        kind,
        mime: row.get(6)?,
        size: to_u64(row.get(7)?),
        mtime_ms: row.get(8)?,
        ctime_ms: row.get(9)?,
        md5: row.get(10)?,
        version: row.get::<_, Option<i64>>(11)?.map(to_u64),
        listed_at: row.get(12)?,
        target_id: row.get(13)?,
        shared_drive: row.get(14)?,
        link: row.get(15)?,
        state,
        writable: row.get(17)?,
    })
}

fn cache_from_row(row: &Row<'_>) -> rusqlite::Result<CacheEntry> {
    Ok(CacheEntry {
        drive_id: row.get(0)?,
        size: to_u64(row.get(1)?),
        chunk_bits: row.get(2)?,
        complete: row.get(3)?,
        last_used: row.get(4)?,
        pinned: row.get(5)?,
        tag: row.get(6)?,
        bytes: to_u64(row.get(7)?),
    })
}

impl Store {
    /// Opens (or creates) the database with mode 0600 inside a 0700 directory.
    pub fn open(path: &Path) -> Result<Self, StoreError> {
        let io_err = |source| StoreError::Io {
            path: path.to_owned(),
            source,
        };
        if let Some(dir) = path.parent() {
            create_private_dir(dir).map_err(io_err)?;
        }
        let conn = Connection::open(path)?;
        // SQLite gives the -wal and -shm files the same mode as the database.
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).map_err(io_err)?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self, StoreError> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Self, StoreError> {
        conn.busy_timeout(BUSY_TIMEOUT)?;
        let _mode: String = conn.query_row("PRAGMA journal_mode = WAL", [], |row| row.get(0))?;
        conn.execute_batch("PRAGMA synchronous = NORMAL; PRAGMA foreign_keys = ON;")?;
        schema::migrate(&mut conn)?;
        let now = now_ms();
        conn.execute(
            "INSERT OR IGNORE INTO nodes (inode, parent_inode, name, kind, mtime, ctime) VALUES
               (?1, NULL, '', 'root', ?5, ?5),
               (?2, ?1, ?6, 'mydrive', ?5, ?5),
               (?3, ?1, ?7, 'shared_drives', ?5, ?5),
               (?4, ?1, ?8, 'shared_with_me', ?5, ?5)",
            params![
                to_i64(ROOT_INODE),
                to_i64(MY_DRIVE_INODE),
                to_i64(SHARED_DRIVES_INODE),
                to_i64(SHARED_WITH_ME_INODE),
                now,
                MY_DRIVE_NAME,
                SHARED_DRIVES_NAME,
                SHARED_WITH_ME_NAME
            ],
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic while holding the lock cannot leave SQLite half-written (transactions).
        self.conn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn node(&self, inode: u64) -> Result<Option<Node>, StoreError> {
        local::node_q(&self.lock(), inode)
    }

    pub fn child(&self, parent: u64, name: &str) -> Result<Option<Node>, StoreError> {
        local::child_q(&self.lock(), parent, name)
    }

    /// Children sorted by name.
    pub fn children(&self, parent: u64) -> Result<Vec<Node>, StoreError> {
        tree::select_nodes(
            &self.lock(),
            "parent_inode = ?1 AND local_state != 'pending_delete' ORDER BY name",
            [to_i64(parent)],
        )
    }

    /// Every appearance of a Drive item.
    pub fn nodes_with_drive_id(&self, drive_id: &str) -> Result<Vec<Node>, StoreError> {
        tree::select_nodes(&self.lock(), "drive_id = ?1", [drive_id])
    }

    /// Path from the account root, e.g. `My Drive/Projetos/a.pdf` (`""` for the root).
    pub fn path_of(&self, inode: u64) -> Result<Option<String>, StoreError> {
        if inode == ROOT_INODE {
            return Ok(Some(String::new()));
        }
        local::path_q(&self.lock(), inode)
    }

    pub fn set_drive_id(&self, inode: u64, drive_id: &str) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE nodes SET drive_id = ?2 WHERE inode = ?1",
            params![to_i64(inode), drive_id],
        )?;
        Ok(())
    }

    /// Forgets the listing so the next access lists again.
    pub fn mark_unlisted(&self, inode: u64) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE nodes SET listed_at = NULL WHERE inode = ?1",
            [to_i64(inode)],
        )?;
        Ok(())
    }

    /// Size learned after the fact (Google Docs exports).
    pub fn set_size(&self, inode: u64, size: u64) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE nodes SET size = ?2 WHERE inode = ?1",
            params![to_i64(inode), to_i64(size)],
        )?;
        Ok(())
    }

    // --- cache entries ---

    pub fn cache_entry(&self, drive_id: &str) -> Result<Option<CacheEntry>, StoreError> {
        let conn = self.lock();
        let sql = format!("SELECT {CACHE_COLUMNS} FROM cache_entries WHERE drive_id = ?1");
        Ok(conn
            .query_row(&sql, [drive_id], cache_from_row)
            .optional()?)
    }

    pub fn cache_entries(&self) -> Result<Vec<CacheEntry>, StoreError> {
        let conn = self.lock();
        let sql = format!("SELECT {CACHE_COLUMNS} FROM cache_entries ORDER BY last_used");
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map([], cache_from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Bytes of the cache that count against the limit (pinned files do not).
    pub fn unpinned_cache_bytes(&self) -> Result<u64, StoreError> {
        let conn = self.lock();
        let total: i64 = conn.query_row(
            "SELECT coalesce(sum(bytes), 0) FROM cache_entries WHERE pinned = 0",
            [],
            |row| row.get(0),
        )?;
        Ok(to_u64(total))
    }

    pub fn pinned_cache_bytes(&self) -> Result<u64, StoreError> {
        let conn = self.lock();
        let total: i64 = conn.query_row(
            "SELECT coalesce(sum(bytes), 0) FROM cache_entries WHERE pinned = 1",
            [],
            |row| row.get(0),
        )?;
        Ok(to_u64(total))
    }

    /// Inserts or updates; `pinned` is owned by the pin manager and kept on update.
    pub fn save_cache_entry(&self, entry: &CacheEntry) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO cache_entries (drive_id, size, chunk_bits, complete, last_used, pinned,
                                        md5, bytes)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (drive_id) DO UPDATE SET size = excluded.size,
                 chunk_bits = excluded.chunk_bits, complete = excluded.complete,
                 last_used = excluded.last_used, md5 = excluded.md5, bytes = excluded.bytes",
            params![
                entry.drive_id,
                to_i64(entry.size),
                entry.chunk_bits,
                entry.complete,
                entry.last_used,
                entry.pinned,
                entry.tag,
                to_i64(entry.bytes),
            ],
        )?;
        Ok(())
    }

    pub fn touch_cache_entry(&self, drive_id: &str, last_used: i64) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE cache_entries SET last_used = ?2 WHERE drive_id = ?1",
            params![drive_id, last_used],
        )?;
        Ok(())
    }

    pub fn delete_cache_entry(&self, drive_id: &str) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute("DELETE FROM cache_entries WHERE drive_id = ?1", [drive_id])?;
        Ok(())
    }

    pub fn set_cache_pinned(&self, drive_id: &str, pinned: bool) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "UPDATE cache_entries SET pinned = ?2 WHERE drive_id = ?1",
            params![drive_id, pinned],
        )?;
        Ok(())
    }

    /// Exactly `wanted` are pinned afterwards.
    pub fn set_pinned_set(&self, wanted: &HashSet<String>) -> Result<(), StoreError> {
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let pinned: Vec<String> = {
            let mut stmt = tx.prepare("SELECT drive_id FROM cache_entries WHERE pinned = 1")?;
            let rows = stmt.query_map([], |row| row.get(0))?;
            rows.collect::<Result<_, _>>()?
        };
        for drive_id in pinned.iter().filter(|id| !wanted.contains(*id)) {
            tx.execute(
                "UPDATE cache_entries SET pinned = 0 WHERE drive_id = ?1",
                [drive_id],
            )?;
        }
        for drive_id in wanted {
            tx.execute(
                "UPDATE cache_entries SET pinned = 1 WHERE drive_id = ?1",
                [drive_id],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Bytes of the files under `inode` and how many of them are on disk.
    pub fn subtree_usage(&self, inode: u64) -> Result<(u64, u64), StoreError> {
        let conn = self.lock();
        let (size, cached): (i64, i64) = conn.query_row(
            "WITH RECURSIVE sub(inode) AS (
                 SELECT ?1 UNION ALL SELECT n.inode FROM nodes n JOIN sub ON n.parent_inode = sub.inode)
             SELECT coalesce(sum(n.size), 0), coalesce(sum(min(coalesce(c.bytes, 0), n.size)), 0)
             FROM nodes n JOIN sub ON n.inode = sub.inode
             LEFT JOIN cache_entries c ON c.drive_id = coalesce(n.target_id, n.drive_id)
             WHERE n.kind = 'file' AND n.local_state != 'pending_delete'",
            [to_i64(inode)],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok((to_u64(size), to_u64(cached)))
    }

    // --- pins ---

    pub fn pins(&self) -> Result<Vec<u64>, StoreError> {
        let conn = self.lock();
        let mut stmt = conn.prepare("SELECT inode FROM pins ORDER BY inode")?;
        let rows = stmt.query_map([], |row| row.get::<_, i64>(0))?;
        Ok(rows.map(|row| row.map(to_u64)).collect::<Result<_, _>>()?)
    }

    /// Returns `false` when it was already pinned.
    pub fn add_pin(&self, inode: u64) -> Result<bool, StoreError> {
        let conn = self.lock();
        Ok(conn.execute(
            "INSERT OR IGNORE INTO pins (inode) VALUES (?1)",
            [to_i64(inode)],
        )? > 0)
    }

    /// Returns `false` when it was not pinned.
    pub fn remove_pin(&self, inode: u64) -> Result<bool, StoreError> {
        let conn = self.lock();
        Ok(conn.execute("DELETE FROM pins WHERE inode = ?1", [to_i64(inode)])? > 0)
    }

    // --- sync state ---

    pub fn sync_value(&self, key: &str) -> Result<Option<String>, StoreError> {
        let conn = self.lock();
        Ok(conn
            .query_row(
                "SELECT value FROM sync_state WHERE key = ?1",
                [key],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn set_sync_value(&self, key: &str, value: &str) -> Result<(), StoreError> {
        let conn = self.lock();
        conn.execute(
            "INSERT INTO sync_state (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }
}
