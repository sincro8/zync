//! SQLite schema and migrations.
//!
//! - v1 (M2): the schema of `docs/02-arquitetura.md`, with `AUTOINCREMENT` (inodes are never
//!   reused) and `ON DELETE CASCADE` on the parent.
//! - v2 (M3): an item may appear in several folders (shortcuts, shared folders reached from
//!   more than one place), so `drive_id` is unique per parent only; nodes gain `target_id`
//!   (shortcut target), `shared_drive` and `link`; cache entries record their bytes on disk.
//!   v1 only held a copy of remote metadata (the mount was read-only), so the tree is
//!   rebuilt and listed again; the content cache is kept.
//! - v3 (M4): nodes record whether Drive lets the user change them (`writable`, from
//!   `capabilities`); queued operations keep their last error. Listings are marked old so
//!   they are refreshed in the background and learn the capabilities.

use rusqlite::{Connection, OptionalExtension};

use super::StoreError;

pub const VERSION: i64 = 3;

const V1: &str = "
CREATE TABLE nodes (
  inode        INTEGER PRIMARY KEY AUTOINCREMENT,
  drive_id     TEXT UNIQUE,
  parent_inode INTEGER REFERENCES nodes(inode) ON DELETE CASCADE,
  name         TEXT NOT NULL,
  remote_name  TEXT,
  kind         TEXT NOT NULL,
  mime         TEXT,
  size         INTEGER NOT NULL DEFAULT 0,
  mtime        INTEGER NOT NULL,
  ctime        INTEGER NOT NULL,
  md5          TEXT,
  version      INTEGER,
  trashed      INTEGER NOT NULL DEFAULT 0,
  listed_at    INTEGER,
  local_state  TEXT NOT NULL DEFAULT 'clean',
  UNIQUE(parent_inode, name)
);
CREATE INDEX nodes_parent ON nodes(parent_inode);
CREATE TABLE sync_state (key TEXT PRIMARY KEY, value TEXT);
CREATE TABLE cache_entries (
  drive_id   TEXT PRIMARY KEY,
  size       INTEGER NOT NULL,
  chunk_bits BLOB NOT NULL,
  complete   INTEGER NOT NULL DEFAULT 0,
  last_used  INTEGER NOT NULL,
  pinned     INTEGER NOT NULL DEFAULT 0,
  md5        TEXT
);
CREATE TABLE pins (inode INTEGER PRIMARY KEY REFERENCES nodes(inode) ON DELETE CASCADE);
CREATE TABLE upload_queue (
  id         INTEGER PRIMARY KEY,
  inode      INTEGER NOT NULL,
  op         TEXT NOT NULL,
  payload    TEXT,
  attempts   INTEGER NOT NULL DEFAULT 0,
  next_at    INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
";

const V2: &str = "
DROP TABLE pins;
DROP TABLE nodes;
CREATE TABLE nodes (
  inode        INTEGER PRIMARY KEY AUTOINCREMENT,
  drive_id     TEXT,
  parent_inode INTEGER REFERENCES nodes(inode) ON DELETE CASCADE,
  name         TEXT NOT NULL,
  remote_name  TEXT,
  kind         TEXT NOT NULL,
  mime         TEXT,
  size         INTEGER NOT NULL DEFAULT 0,
  mtime        INTEGER NOT NULL,
  ctime        INTEGER NOT NULL,
  md5          TEXT,
  version      INTEGER,
  trashed      INTEGER NOT NULL DEFAULT 0,
  listed_at    INTEGER,
  local_state  TEXT NOT NULL DEFAULT 'clean',
  target_id    TEXT,
  shared_drive TEXT,
  link         TEXT,
  UNIQUE(parent_inode, name),
  UNIQUE(parent_inode, drive_id)
);
CREATE INDEX nodes_parent ON nodes(parent_inode);
CREATE INDEX nodes_drive_id ON nodes(drive_id);
CREATE INDEX nodes_target_id ON nodes(target_id);
CREATE TABLE pins (inode INTEGER PRIMARY KEY REFERENCES nodes(inode) ON DELETE CASCADE);
ALTER TABLE cache_entries ADD COLUMN bytes INTEGER NOT NULL DEFAULT 0;
DELETE FROM sync_state;
";

const V3: &str = "
ALTER TABLE nodes ADD COLUMN writable INTEGER NOT NULL DEFAULT 1;
ALTER TABLE upload_queue ADD COLUMN last_error TEXT;
CREATE INDEX upload_queue_inode ON upload_queue(inode);
UPDATE nodes SET listed_at = 0 WHERE listed_at IS NOT NULL;
";

/// Index `i` upgrades from version `i` to `i + 1`.
const MIGRATIONS: &[&str] = &[V1, V2, V3];

pub fn migrate(conn: &mut Connection) -> Result<(), StoreError> {
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema (version INTEGER NOT NULL);")?;
    let current: i64 = conn
        .query_row("SELECT version FROM schema", [], |row| row.get(0))
        .optional()?
        .unwrap_or(0);
    if current > VERSION {
        return Err(StoreError::TooNew {
            found: current,
            supported: VERSION,
        });
    }
    if current == VERSION {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for sql in MIGRATIONS
        .iter()
        .skip(usize::try_from(current).unwrap_or(0))
    {
        tx.execute_batch(sql)?;
    }
    tx.execute("DELETE FROM schema", [])?;
    tx.execute("INSERT INTO schema (version) VALUES (?1)", [VERSION])?;
    tx.commit()?;
    Ok(())
}
