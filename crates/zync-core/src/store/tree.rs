//! Keeping the node tree in step with Drive: full folder listings and single changes.
//!
//! Names are always recomputed for a whole folder ([`renumber`]): duplicates are numbered
//! in `createdTime` order, so the result does not depend on how the items arrived.
//!
//! Local work wins (M4): an item with queued operations ([`LocalState::is_owned`]) is left
//! as it is by listings and changes, no other appearance of it is added meanwhile, its name
//! stays reserved, and a folder holding unsynced files is never removed.

use std::collections::{HashMap, HashSet};

use rusqlite::{Connection, Transaction, params, params_from_iter};

use super::{
    ChangeEffects, ListingChanges, NODE_COLUMNS, Node, NodeKind, OWNED_STATES, RemoteItem,
    SHARED_WITH_ME_INODE, Store, StoreError, base_name, node_from_row, numbered, to_i64, to_u64,
};
use crate::config::DocsMode;

impl Store {
    /// Makes the children of `parent` match a complete listing: inserts, updates (keeping
    /// inodes), removes what is gone (with its subtree) and applies the name rules.
    pub fn replace_children(
        &self,
        parent: u64,
        items: &[RemoteItem],
        docs_mode: DocsMode,
        now_ms: i64,
    ) -> Result<ListingChanges, StoreError> {
        let mut seen = HashSet::new();
        let items: Vec<&RemoteItem> = items
            .iter()
            .filter(|item| seen.insert(item.drive_id.as_str()))
            .collect();

        let mut changes = ListingChanges::default();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        let existing: HashMap<String, u64> = {
            let mut stmt = tx.prepare(
                "SELECT drive_id, inode FROM nodes
                 WHERE parent_inode = ?1 AND drive_id IS NOT NULL AND local_state = 'clean'",
            )?;
            let rows = stmt.query_map([to_i64(parent)], |row| {
                Ok((row.get::<_, String>(0)?, to_u64(row.get(1)?)))
            })?;
            rows.collect::<Result<_, _>>()?
        };
        for (drive_id, inode) in &existing {
            if !seen.contains(drive_id.as_str()) && remove(&tx, *inode)? {
                changes.removed += 1;
            }
        }
        for item in items {
            if is_owned(&tx, &item.drive_id)? {
                continue;
            }
            match existing.get(&item.drive_id) {
                Some(&inode) => {
                    update_fields(&tx, inode, item)?;
                    changes.updated += 1;
                }
                None => {
                    insert(&tx, parent, item)?;
                    changes.added += 1;
                }
            }
        }
        renumber(&tx, parent, docs_mode)?;
        tx.execute(
            "UPDATE nodes SET listed_at = ?2 WHERE inode = ?1",
            params![to_i64(parent), now_ms],
        )?;
        tx.commit()?;
        Ok(changes)
    }

    /// Applies one change from `changes.list`: `item` now lives in the folders `parents`.
    /// Appearances in folders that are no longer parents move (keeping the inode) or go;
    /// listed parent folders that lack it gain it; shortcuts to it follow its content.
    /// Items under `Shared with me/` stay there (their parents are not visible).
    pub fn apply_update(
        &self,
        item: &RemoteItem,
        parents: &[String],
        docs_mode: DocsMode,
    ) -> Result<ChangeEffects, StoreError> {
        let mut effects = ChangeEffects::default();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        if is_owned(&tx, &item.drive_id)? {
            return Ok(effects);
        }

        // A trashed appearance (desktop trash) leaves the trash: the item was restored.
        let existing = select_nodes(
            &tx,
            "drive_id = ?1 AND local_state IN ('clean', 'trashed')",
            [&item.drive_id],
        )?;
        let folders: Vec<u64> = if parents.is_empty() {
            Vec::new()
        } else {
            let marks = vec!["?"; parents.len()].join(", ");
            let sql = format!(
                "SELECT inode FROM nodes WHERE listed_at IS NOT NULL
                 AND kind IN ('mydrive', 'folder', 'shared_drive')
                 AND coalesce(target_id, drive_id) IN ({marks})"
            );
            let mut stmt = tx.prepare(&sql)?;
            let rows = stmt.query_map(params_from_iter(parents), |row| row.get::<_, i64>(0))?;
            rows.map(|row| row.map(to_u64)).collect::<Result<_, _>>()?
        };
        let occupied: HashSet<u64> = existing.iter().filter_map(|node| node.parent).collect();
        let mut vacant: Vec<u64> = folders
            .iter()
            .copied()
            .filter(|f| !occupied.contains(f))
            .collect();
        let mut touched = HashSet::new();

        for node in &existing {
            let Some(parent) = node.parent else { continue };
            let stays = parent == SHARED_WITH_ME_INODE || folders.contains(&parent);
            if !stays {
                let Some(destination) = vacant.pop() else {
                    if remove(&tx, node.inode)? {
                        effects.entries.push((parent, node.name.clone()));
                        touched.insert(parent);
                    }
                    continue;
                };
                tx.execute(
                    "UPDATE nodes SET parent_inode = ?2, name = '/' || inode, local_state = 'clean'
                     WHERE inode = ?1",
                    params![to_i64(node.inode), to_i64(destination)],
                )?;
                effects.entries.push((parent, node.name.clone()));
                touched.insert(destination);
            }
            if update_fields(&tx, node.inode, item)? {
                effects
                    .stale_content
                    .extend(node.remote_id().map(str::to_owned));
            }
            effects.inodes.push(node.inode);
            touched.insert(parent);
        }
        for folder in vacant {
            insert(&tx, folder, item)?;
            touched.insert(folder);
        }

        // Shortcuts pointing at this item show its content.
        if matches!(item.kind, NodeKind::File | NodeKind::GDoc) {
            for shortcut in select_nodes(
                &tx,
                "target_id = ?1 AND local_state = 'clean'",
                [&item.drive_id],
            )? {
                let tag_changed = shortcut.content_tag() != item.content_tag();
                tx.execute(
                    "UPDATE nodes SET size = ?2, mtime = ?3, md5 = ?4, version = ?5 WHERE inode = ?1",
                    params![
                        to_i64(shortcut.inode),
                        to_i64(item.size),
                        item.mtime_ms,
                        item.md5,
                        item.version.map(to_i64)
                    ],
                )?;
                if tag_changed {
                    effects.stale_content.push(item.drive_id.clone());
                }
                effects.inodes.push(shortcut.inode);
            }
        }

        for folder in touched {
            effects.entries.extend(renumber(&tx, folder, docs_mode)?);
        }
        tx.commit()?;
        effects.stale_content.sort();
        effects.stale_content.dedup();
        Ok(effects)
    }

    /// The item was trashed (`permanent == false`) or deleted for good, or access was lost:
    /// every appearance goes (shortcuts to it too). A trashed item stays in the desktop trash
    /// until it is deleted for good.
    pub fn apply_removal(
        &self,
        drive_id: &str,
        permanent: bool,
        docs_mode: DocsMode,
    ) -> Result<ChangeEffects, StoreError> {
        let mut effects = ChangeEffects::default();
        let mut conn = self.lock();
        let tx = conn.transaction()?;
        if is_owned(&tx, drive_id)? {
            return Ok(effects);
        }
        let states = if permanent {
            "('clean', 'trashed')"
        } else {
            "('clean')"
        };
        let gone = select_nodes(
            &tx,
            &format!("(drive_id = ?1 OR target_id = ?1) AND local_state IN {states}"),
            [drive_id],
        )?;
        let mut touched = HashSet::new();
        for node in gone {
            if !remove(&tx, node.inode)? {
                continue;
            }
            if let Some(parent) = node.parent {
                effects.entries.push((parent, node.name));
                touched.insert(parent);
            }
        }
        for folder in touched {
            effects.entries.extend(renumber(&tx, folder, docs_mode)?);
        }
        tx.commit()?;
        Ok(effects)
    }
}

/// Some appearance of the Drive item has queued local work.
fn is_owned(tx: &Transaction<'_>, drive_id: &str) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        &format!(
            "SELECT EXISTS (SELECT 1 FROM nodes WHERE drive_id = ?1
                            AND local_state IN ({OWNED_STATES}))"
        ),
        [drive_id],
        |row| row.get(0),
    )?)
}

/// Whether the subtree of `inode` holds files that only exist here (new or edited).
fn holds_unsynced(tx: &Transaction<'_>, inode: u64) -> Result<bool, StoreError> {
    Ok(tx.query_row(
        "WITH RECURSIVE sub(inode) AS (
             SELECT inode FROM nodes WHERE parent_inode = ?1
             UNION ALL SELECT n.inode FROM nodes n JOIN sub ON n.parent_inode = sub.inode)
         SELECT EXISTS (SELECT 1 FROM nodes JOIN sub USING (inode)
                        WHERE local_state IN ('dirty', 'pending_create'))",
        [to_i64(inode)],
        |row| row.get(0),
    )?)
}

/// Deletes a node and its subtree, unless the subtree holds unsynced files (then the folder
/// stays, so they are not lost). Returns whether it was deleted.
fn remove(tx: &Transaction<'_>, inode: u64) -> Result<bool, StoreError> {
    if holds_unsynced(tx, inode)? {
        tracing::debug!(inode, "kept a folder that holds unsynced files");
        return Ok(false);
    }
    tx.execute("DELETE FROM nodes WHERE inode = ?1", [to_i64(inode)])?;
    Ok(true)
}

pub(super) fn select_nodes<P: rusqlite::Params>(
    conn: &Connection,
    filter: &str,
    values: P,
) -> Result<Vec<Node>, StoreError> {
    let sql = format!("SELECT {NODE_COLUMNS} FROM nodes WHERE {filter}");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(values, node_from_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Writes the remote fields; returns whether the content tag changed.
fn update_fields(tx: &Transaction<'_>, inode: u64, item: &RemoteItem) -> Result<bool, StoreError> {
    let old_tag: Option<(Option<String>, Option<i64>, i64)> = tx
        .query_row(
            "SELECT md5, version, mtime FROM nodes WHERE inode = ?1",
            [to_i64(inode)],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .ok();
    tx.execute(
        "UPDATE nodes SET remote_name = ?2, kind = ?3, mime = ?4, size = ?5, mtime = ?6,
             ctime = ?7, md5 = ?8, version = ?9, target_id = ?10, shared_drive = ?11, link = ?12,
             writable = ?13, trashed = 0
         WHERE inode = ?1",
        params![
            to_i64(inode),
            item.name,
            item.kind.as_str(),
            item.mime,
            to_i64(item.size),
            item.mtime_ms,
            item.ctime_ms,
            item.md5,
            item.version.map(to_i64),
            item.target_id,
            item.shared_drive,
            item.link,
            item.writable,
        ],
    )?;
    Ok(old_tag.is_some_and(|(md5, version, mtime)| {
        super::content_tag(md5.as_deref(), version.map(to_u64), mtime) != item.content_tag()
    }))
}

/// Inserts with a temporary name; [`renumber`] gives the real one.
pub(super) fn insert(
    tx: &Transaction<'_>,
    parent: u64,
    item: &RemoteItem,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO nodes (parent_inode, name, remote_name, kind, mime, size, mtime, ctime, md5,
                            version, drive_id, target_id, shared_drive, link, writable)
         VALUES (?1, '/new/' || ?11, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?11, ?10, ?12, ?13, ?14)",
        params![
            to_i64(parent),
            item.name,
            item.kind.as_str(),
            item.mime,
            to_i64(item.size),
            item.mtime_ms,
            item.ctime_ms,
            item.md5,
            item.version.map(to_i64),
            item.target_id,
            item.drive_id,
            item.shared_drive,
            item.link,
            item.writable,
        ],
    )?;
    Ok(())
}

/// Recomputes the names of the remote children of `parent`; names of local work (new,
/// edited or moved here) are reserved. Returns the `(parent, old name)` of children that had
/// a real name and lost it.
pub(super) fn renumber(
    tx: &Transaction<'_>,
    parent: u64,
    docs_mode: DocsMode,
) -> Result<Vec<(u64, String)>, StoreError> {
    let rows: Vec<(i64, String, String, String)> = {
        let mut stmt = tx.prepare(
            "SELECT inode, name, coalesce(remote_name, ''), coalesce(mime, '') FROM nodes
             WHERE parent_inode = ?1 AND drive_id IS NOT NULL AND local_state = 'clean'
             ORDER BY ctime, drive_id",
        )?;
        let rows = stmt.query_map([to_i64(parent)], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })?;
        rows.collect::<Result<_, _>>()?
    };
    let mut taken: HashSet<String> = {
        let mut stmt = tx.prepare(
            "SELECT name FROM nodes
             WHERE parent_inode = ?1 AND (drive_id IS NULL OR local_state != 'clean')",
        )?;
        let rows = stmt.query_map([to_i64(parent)], |row| row.get(0))?;
        rows.collect::<Result<_, _>>()?
    };
    let mut changed = Vec::new();
    for (inode, current, remote, mime) in rows {
        let base = base_name(&remote, &mime, docs_mode);
        let mut n = 1;
        let name = loop {
            let candidate = if n == 1 {
                base.clone()
            } else {
                numbered(&base, n)
            };
            if taken.insert(candidate.clone()) {
                break candidate;
            }
            n += 1;
        };
        if name != current {
            changed.push((inode, current, name));
        }
    }
    // Temporary names first, so swaps never violate UNIQUE(parent_inode, name). Real names
    // never contain '/'.
    for (inode, _, _) in &changed {
        tx.execute(
            "UPDATE nodes SET name = '/' || inode WHERE inode = ?1",
            [inode],
        )?;
    }
    for (inode, _, name) in &changed {
        tx.execute(
            "UPDATE nodes SET name = ?2 WHERE inode = ?1",
            params![inode, name],
        )?;
    }
    Ok(changed
        .into_iter()
        .filter(|(_, old, _)| !old.starts_with('/'))
        .map(|(_, old, _)| (parent, old))
        .collect())
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;

    use super::super::*;
    use crate::config::DocsMode;
    use crate::drive::mime;

    fn item(id: &str, name: &str, created: i64) -> RemoteItem {
        RemoteItem {
            drive_id: id.into(),
            name: name.into(),
            kind: NodeKind::File,
            mime: "application/pdf".into(),
            size: 1000,
            mtime_ms: (created + 60) * 1000,
            ctime_ms: created * 1000,
            md5: Some(format!("md5-{id}")),
            version: Some(1),
            target_id: None,
            shared_drive: None,
            link: None,
            writable: true,
        }
    }

    fn folder(id: &str, name: &str, created: i64) -> RemoteItem {
        RemoteItem {
            kind: NodeKind::Folder,
            mime: mime::FOLDER.into(),
            size: 0,
            md5: None,
            ..item(id, name, created)
        }
    }

    fn names(store: &Store, parent: u64) -> Vec<String> {
        store
            .children(parent)
            .unwrap()
            .into_iter()
            .map(|node| node.name)
            .collect()
    }

    fn replace(store: &Store, parent: u64, items: &[RemoteItem]) -> ListingChanges {
        store
            .replace_children(parent, items, DocsMode::Shortcut, 1_000)
            .unwrap()
    }

    fn by_id(store: &Store, parent: u64, id: &str) -> Option<Node> {
        store
            .children(parent)
            .unwrap()
            .into_iter()
            .find(|n| n.drive_id.as_deref() == Some(id))
    }

    fn update(store: &Store, item: &RemoteItem, parents: &[&str]) -> ChangeEffects {
        let parents: Vec<String> = parents.iter().map(|p| (*p).to_owned()).collect();
        store
            .apply_update(item, &parents, DocsMode::Shortcut)
            .unwrap()
    }

    /// My Drive listed, with its real id, plus a listed folder "Docs" (d1).
    fn listed_tree() -> (Store, u64) {
        let store = Store::open_in_memory().unwrap();
        store.set_drive_id(MY_DRIVE_INODE, "ROOT").unwrap();
        replace(
            &store,
            MY_DRIVE_INODE,
            &[folder("d1", "Docs", 1), item("a", "a.pdf", 2)],
        );
        let docs = store.child(MY_DRIVE_INODE, "Docs").unwrap().unwrap();
        replace(&store, docs.inode, &[item("n", "nota.pdf", 3)]);
        (store, docs.inode)
    }

    #[test]
    fn synthetic_nodes_exist() {
        let store = Store::open_in_memory().unwrap();
        assert_eq!(
            store.node(ROOT_INODE).unwrap().unwrap().kind,
            NodeKind::Root
        );
        assert_eq!(
            names(&store, ROOT_INODE),
            ["My Drive", "Shared drives", "Shared with me"]
        );
        assert_eq!(
            store
                .child(ROOT_INODE, "Shared drives")
                .unwrap()
                .unwrap()
                .inode,
            SHARED_DRIVES_INODE
        );
        assert_eq!(
            store.node(SHARED_WITH_ME_INODE).unwrap().unwrap().kind,
            NodeKind::SharedWithMe
        );
    }

    #[test]
    fn reopening_keeps_data_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("acct/meta.db");
        {
            let store = Store::open(&path).unwrap();
            replace(&store, MY_DRIVE_INODE, &[item("a", "a.pdf", 1)]);
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(names(&store, MY_DRIVE_INODE), ["a.pdf"]);
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn version_1_databases_are_rebuilt_and_keep_the_content_cache() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("meta.db");
        {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute_batch(schema_v1_with_rows()).unwrap();
        }
        let store = Store::open(&path).unwrap();
        assert_eq!(
            names(&store, ROOT_INODE),
            ["My Drive", "Shared drives", "Shared with me"]
        );
        assert!(store.children(MY_DRIVE_INODE).unwrap().is_empty());
        assert_eq!(store.node(MY_DRIVE_INODE).unwrap().unwrap().listed_at, None);
        let entry = store.cache_entry("f1").unwrap().unwrap();
        assert_eq!((entry.size, entry.bytes), (10, 0));
    }

    fn schema_v1_with_rows() -> &'static str {
        "CREATE TABLE schema (version INTEGER NOT NULL); INSERT INTO schema VALUES (1);
         CREATE TABLE nodes (inode INTEGER PRIMARY KEY AUTOINCREMENT, drive_id TEXT UNIQUE,
           parent_inode INTEGER REFERENCES nodes(inode) ON DELETE CASCADE, name TEXT NOT NULL,
           remote_name TEXT, kind TEXT NOT NULL, mime TEXT, size INTEGER NOT NULL DEFAULT 0,
           mtime INTEGER NOT NULL, ctime INTEGER NOT NULL, md5 TEXT, version INTEGER,
           trashed INTEGER NOT NULL DEFAULT 0, listed_at INTEGER,
           local_state TEXT NOT NULL DEFAULT 'clean', UNIQUE(parent_inode, name));
         CREATE INDEX nodes_parent ON nodes(parent_inode);
         CREATE TABLE sync_state (key TEXT PRIMARY KEY, value TEXT);
         CREATE TABLE cache_entries (drive_id TEXT PRIMARY KEY, size INTEGER NOT NULL,
           chunk_bits BLOB NOT NULL, complete INTEGER NOT NULL DEFAULT 0,
           last_used INTEGER NOT NULL, pinned INTEGER NOT NULL DEFAULT 0, md5 TEXT);
         CREATE TABLE pins (inode INTEGER PRIMARY KEY REFERENCES nodes(inode) ON DELETE CASCADE);
         CREATE TABLE upload_queue (id INTEGER PRIMARY KEY, inode INTEGER NOT NULL,
           op TEXT NOT NULL, payload TEXT, attempts INTEGER NOT NULL DEFAULT 0,
           next_at INTEGER NOT NULL, created_at INTEGER NOT NULL);
         INSERT INTO nodes (inode, parent_inode, name, kind, mtime, ctime, listed_at)
           VALUES (1, NULL, '', 'root', 0, 0, NULL), (2, 1, 'My Drive', 'mydrive', 0, 0, 5);
         INSERT INTO nodes (parent_inode, name, kind, mtime, ctime, drive_id)
           VALUES (2, 'a.pdf', 'file', 0, 0, 'f1');
         INSERT INTO cache_entries (drive_id, size, chunk_bits, last_used) VALUES ('f1', 10, x'01', 1);
         INSERT INTO sync_state VALUES ('k', 'v');"
    }

    #[test]
    fn duplicates_are_numbered_by_creation_time() {
        let store = Store::open_in_memory().unwrap();
        let changes = replace(
            &store,
            MY_DRIVE_INODE,
            &[
                item("c", "x.pdf", 30),
                item("a", "x.pdf", 10),
                item("b", "x.pdf", 20),
            ],
        );
        assert_eq!(
            changes,
            ListingChanges {
                added: 3,
                updated: 0,
                removed: 0
            }
        );
        assert_eq!(by_id(&store, MY_DRIVE_INODE, "a").unwrap().name, "x.pdf");
        assert_eq!(
            by_id(&store, MY_DRIVE_INODE, "b").unwrap().name,
            "x (2).pdf"
        );
        assert_eq!(
            by_id(&store, MY_DRIVE_INODE, "c").unwrap().name,
            "x (3).pdf"
        );
    }

    #[test]
    fn numbering_skips_names_already_taken() {
        let store = Store::open_in_memory().unwrap();
        replace(
            &store,
            MY_DRIVE_INODE,
            &[
                item("a", "x.pdf", 1),
                item("b", "x (2).pdf", 2),
                item("c", "x.pdf", 3),
            ],
        );
        assert_eq!(
            names(&store, MY_DRIVE_INODE),
            ["x (2).pdf", "x (3).pdf", "x.pdf"]
        );
    }

    #[test]
    fn relisting_keeps_inodes_and_handles_swaps_and_removals() {
        let store = Store::open_in_memory().unwrap();
        replace(
            &store,
            MY_DRIVE_INODE,
            &[
                item("a", "one.pdf", 1),
                item("b", "two.pdf", 2),
                item("c", "gone.pdf", 3),
            ],
        );
        let (a, b) = (
            by_id(&store, MY_DRIVE_INODE, "a").unwrap().inode,
            by_id(&store, MY_DRIVE_INODE, "b").unwrap().inode,
        );
        let changes = replace(
            &store,
            MY_DRIVE_INODE,
            &[item("a", "two.pdf", 1), item("b", "one.pdf", 2)],
        );
        assert_eq!(
            changes,
            ListingChanges {
                added: 0,
                updated: 2,
                removed: 1
            }
        );
        assert_eq!(by_id(&store, MY_DRIVE_INODE, "a").unwrap().inode, a);
        assert_eq!(store.node(b).unwrap().unwrap().name, "one.pdf");
        assert_eq!(by_id(&store, MY_DRIVE_INODE, "c"), None);
    }

    #[test]
    fn one_item_can_appear_in_two_folders() {
        let store = Store::open_in_memory().unwrap();
        replace(&store, MY_DRIVE_INODE, &[item("a", "a.pdf", 1)]);
        replace(&store, SHARED_WITH_ME_INODE, &[item("a", "a.pdf", 1)]);
        assert_eq!(store.nodes_with_drive_id("a").unwrap().len(), 2);
        assert_eq!(names(&store, MY_DRIVE_INODE), ["a.pdf"]);
    }

    #[test]
    fn removing_a_folder_removes_its_subtree_and_inodes_are_not_reused() {
        let (store, docs) = listed_tree();
        let nota = store.child(docs, "nota.pdf").unwrap().unwrap();
        replace(&store, MY_DRIVE_INODE, &[]);
        assert_eq!(store.node(docs).unwrap(), None);
        assert_eq!(store.node(nota.inode).unwrap(), None);
        replace(&store, MY_DRIVE_INODE, &[item("z", "z.pdf", 9)]);
        assert!(by_id(&store, MY_DRIVE_INODE, "z").unwrap().inode > nota.inode);
    }

    #[test]
    fn kinds_and_paths() {
        let store = Store::open_in_memory().unwrap();
        let doc = RemoteItem {
            kind: NodeKind::GDoc,
            mime: mime::DOCUMENT.into(),
            size: 0,
            md5: None,
            ..item("d", "Plano", 5)
        };
        replace(
            &store,
            MY_DRIVE_INODE,
            &[item("a", "a.pdf", 1), folder("f", "Docs", 2), doc],
        );
        assert_eq!(
            names(&store, MY_DRIVE_INODE),
            ["Docs", "Plano.gdoc", "a.pdf"]
        );
        let a = store.child(MY_DRIVE_INODE, "a.pdf").unwrap().unwrap();
        assert_eq!(
            (a.kind, a.size, a.content_tag()),
            (NodeKind::File, 1000, "md5:md5-a".to_owned())
        );
        assert_eq!(
            store.path_of(a.inode).unwrap().as_deref(),
            Some("My Drive/a.pdf")
        );
    }

    #[test]
    fn a_change_renames_in_place_and_reports_the_old_entry() {
        let (store, _) = listed_tree();
        let a = store.child(MY_DRIVE_INODE, "a.pdf").unwrap().unwrap();
        let effects = update(&store, &item("a", "b.pdf", 2), &["ROOT"]);
        let renamed = store.node(a.inode).unwrap().unwrap();
        assert_eq!(renamed.name, "b.pdf");
        assert!(effects.inodes.contains(&a.inode));
        assert!(effects.entries.contains(&(MY_DRIVE_INODE, "a.pdf".into())));
        assert!(effects.stale_content.is_empty());
    }

    #[test]
    fn a_new_md5_marks_the_content_stale() {
        let (store, _) = listed_tree();
        let edited = RemoteItem {
            md5: Some("new".into()),
            size: 2000,
            ..item("a", "a.pdf", 2)
        };
        let effects = update(&store, &edited, &["ROOT"]);
        assert_eq!(effects.stale_content, ["a"]);
        assert_eq!(
            store.child(MY_DRIVE_INODE, "a.pdf").unwrap().unwrap().size,
            2000
        );
    }

    #[test]
    fn a_move_keeps_the_inode() {
        let (store, docs) = listed_tree();
        let a = store.child(MY_DRIVE_INODE, "a.pdf").unwrap().unwrap();
        let effects = update(&store, &item("a", "a.pdf", 2), &["d1"]);
        let moved = store.child(docs, "a.pdf").unwrap().unwrap();
        assert_eq!(moved.inode, a.inode);
        assert_eq!(store.child(MY_DRIVE_INODE, "a.pdf").unwrap(), None);
        assert!(effects.entries.contains(&(MY_DRIVE_INODE, "a.pdf".into())));
    }

    #[test]
    fn moving_into_a_folder_never_listed_drops_the_node() {
        let (store, _) = listed_tree();
        update(&store, &item("a", "a.pdf", 2), &["unknown-folder"]);
        assert!(store.nodes_with_drive_id("a").unwrap().is_empty());
    }

    #[test]
    fn a_new_item_appears_in_listed_parents_only() {
        let (store, docs) = listed_tree();
        update(&store, &item("new", "novo.pdf", 9), &["d1"]);
        assert!(store.child(docs, "novo.pdf").unwrap().is_some());
        update(&store, &item("other", "x.pdf", 9), &["never-listed"]);
        assert!(store.nodes_with_drive_id("other").unwrap().is_empty());
    }

    #[test]
    fn a_new_duplicate_is_numbered_by_creation_time() {
        let (store, _) = listed_tree();
        // Created before "a": it takes the plain name and "a" becomes "a (2).pdf".
        let effects = update(&store, &item("older", "a.pdf", 0), &["ROOT"]);
        assert_eq!(
            by_id(&store, MY_DRIVE_INODE, "older").unwrap().name,
            "a.pdf"
        );
        assert_eq!(
            by_id(&store, MY_DRIVE_INODE, "a").unwrap().name,
            "a (2).pdf"
        );
        assert!(effects.entries.contains(&(MY_DRIVE_INODE, "a.pdf".into())));
    }

    #[test]
    fn removal_takes_every_appearance_and_renumbers() {
        let (store, _) = listed_tree();
        update(&store, &item("older", "a.pdf", 0), &["ROOT"]);
        replace(&store, SHARED_WITH_ME_INODE, &[item("older", "a.pdf", 0)]);
        let effects = store
            .apply_removal("older", true, DocsMode::Shortcut)
            .unwrap();
        assert!(store.nodes_with_drive_id("older").unwrap().is_empty());
        assert_eq!(by_id(&store, MY_DRIVE_INODE, "a").unwrap().name, "a.pdf");
        assert!(
            effects
                .entries
                .contains(&(SHARED_WITH_ME_INODE, "a.pdf".into()))
        );
        assert!(
            effects
                .entries
                .contains(&(MY_DRIVE_INODE, "a (2).pdf".into()))
        );
    }

    #[test]
    fn shared_with_me_items_survive_changes_without_parents() {
        let store = Store::open_in_memory().unwrap();
        replace(&store, SHARED_WITH_ME_INODE, &[item("s", "s.pdf", 1)]);
        update(&store, &item("s", "renamed.pdf", 1), &[]);
        assert_eq!(names(&store, SHARED_WITH_ME_INODE), ["renamed.pdf"]);
    }

    #[test]
    fn shortcuts_follow_their_target() {
        let (store, _) = listed_tree();
        let shortcut = RemoteItem {
            target_id: Some("n".into()),
            ..item("sc", "atalho.pdf", 5)
        };
        replace(
            &store,
            MY_DRIVE_INODE,
            &[folder("d1", "Docs", 1), item("a", "a.pdf", 2), shortcut],
        );
        let node = store.child(MY_DRIVE_INODE, "atalho.pdf").unwrap().unwrap();
        assert_eq!(node.remote_id(), Some("n"));

        let edited = RemoteItem {
            md5: Some("v2".into()),
            size: 42,
            ..item("n", "nota.pdf", 3)
        };
        let effects = update(&store, &edited, &["d1"]);
        assert!(effects.inodes.contains(&node.inode));
        assert_eq!(effects.stale_content, ["n"]);
        assert_eq!(store.node(node.inode).unwrap().unwrap().size, 42);

        store.apply_removal("n", true, DocsMode::Shortcut).unwrap();
        assert_eq!(store.node(node.inode).unwrap(), None);
    }

    #[test]
    fn cache_entries_and_pins() {
        let store = Store::open_in_memory().unwrap();
        let entry = |id: &str, bytes| CacheEntry {
            drive_id: id.into(),
            size: 10,
            chunk_bits: vec![1],
            complete: true,
            last_used: 5,
            pinned: false,
            tag: Some("t".into()),
            bytes,
        };
        store.save_cache_entry(&entry("a", 100)).unwrap();
        store.save_cache_entry(&entry("b", 50)).unwrap();
        store
            .set_pinned_set(&HashSet::from(["b".to_owned()]))
            .unwrap();
        store.save_cache_entry(&entry("b", 60)).unwrap(); // pinned survives the update
        assert_eq!(store.unpinned_cache_bytes().unwrap(), 100);
        assert_eq!(store.pinned_cache_bytes().unwrap(), 60);
        store.delete_cache_entry("a").unwrap();
        assert_eq!(store.unpinned_cache_bytes().unwrap(), 0);

        assert!(store.add_pin(MY_DRIVE_INODE).unwrap());
        assert!(!store.add_pin(MY_DRIVE_INODE).unwrap());
        assert_eq!(store.pins().unwrap(), [MY_DRIVE_INODE]);
        assert!(store.remove_pin(MY_DRIVE_INODE).unwrap());
        assert!(!store.remove_pin(MY_DRIVE_INODE).unwrap());
    }
}
