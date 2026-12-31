//! M3 against a mock Drive API: cache budget, exports, shared drives, shortcuts, changes
//! and offline folders.

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};
use zync_core::Email;
use zync_core::account::{Account, AccountOptions};
use zync_core::auth::{Secret, StaticTokenProvider};
use zync_core::cache::{CHUNK_SIZE, CacheBudget, FileRef};
use zync_core::config::DocsMode;
use zync_core::drive::{DriveClient, DriveOptions, mime};
use zync_core::paths::Paths;
use zync_core::retry::RetryPolicy;
use zync_core::store::{MY_DRIVE_INODE, NodeKind, SHARED_DRIVES_INODE, SHARED_WITH_ME_INODE};
use zync_core::sync::{CHANGES_TOKEN_KEY, KernelCache, poll_changes, reconcile_pins};

/// Serves `bytes=a-b` slices of `data`.
struct RangeFile(Arc<Vec<u8>>);

impl Respond for RangeFile {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let len = self.0.len() as u64;
        let range = request
            .headers
            .get("range")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let (start, end) = range
            .strip_prefix("bytes=")
            .and_then(|r| r.split_once('-'))
            .map(|(a, b)| {
                (
                    a.parse::<u64>().unwrap(),
                    b.parse::<u64>().unwrap().min(len - 1),
                )
            })
            .unwrap_or((0, len - 1));
        ResponseTemplate::new(206).set_body_bytes(self.0[start as usize..=end as usize].to_vec())
    }
}

fn drive(server: &MockServer) -> DriveClient {
    let options = DriveOptions {
        base_url: Url::parse(&format!("{}/drive/v3/", server.uri())).unwrap(),
        retry: RetryPolicy {
            max_attempts: 2,
            base_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(10),
        },
        metadata_rate: 1000.0,
        ..DriveOptions::default()
    };
    DriveClient::with_options(
        Arc::new(StaticTokenProvider::new(Secret::new("t"))),
        options,
    )
    .unwrap()
}

fn account(
    server: &MockServer,
    dir: &tempfile::TempDir,
    email: &str,
    docs_mode: DocsMode,
    budget: Arc<CacheBudget>,
) -> Account {
    let paths = Paths::under(dir.path());
    let options = AccountOptions {
        docs_mode,
        ..AccountOptions::default()
    };
    Account::open(
        &paths,
        Email::parse(email).unwrap(),
        drive(server),
        options,
        budget,
    )
    .unwrap()
}

async fn media(server: &MockServer, id: &str, size: u64) {
    let data = Arc::new(vec![7_u8; size as usize]);
    Mock::given(method("GET"))
        .and(path(format!("/drive/v3/files/{id}")))
        .and(query_param("alt", "media"))
        .respond_with(RangeFile(data))
        .mount(server)
        .await;
}

fn file(id: &str, name: &str, size: u64, md5: &str) -> Value {
    json!({"id": id, "name": name, "mimeType": "application/octet-stream", "size": size.to_string(),
           "md5Checksum": md5, "createdTime": "2025-01-01T00:00:00Z", "modifiedTime": "2025-01-02T00:00:00Z"})
}

fn folder(id: &str, name: &str) -> Value {
    json!({"id": id, "name": name, "mimeType": mime::FOLDER, "createdTime": "2025-01-01T00:00:00Z"})
}

async fn listing(server: &MockServer, folder_id: &str, files: Vec<Value>) {
    Mock::given(path("/drive/v3/files"))
        .and(query_param(
            "q",
            format!("'{folder_id}' in parents and trashed = false"),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "files": files })))
        .mount(server)
        .await;
}

fn reference(id: &str, size: u64) -> FileRef {
    FileRef {
        drive_id: id.into(),
        size,
        tag: format!("md5:{id}"),
    }
}

#[tokio::test]
async fn the_budget_evicts_least_recently_used_files_across_accounts() {
    let server = MockServer::start().await;
    for id in ["a", "b", "c"] {
        media(&server, id, CHUNK_SIZE).await;
    }
    let budget = CacheBudget::new(CHUNK_SIZE);
    let dir = tempfile::tempdir().unwrap();
    let one = account(
        &server,
        &dir,
        "one@example.com",
        DocsMode::Shortcut,
        Arc::clone(&budget),
    );
    let two = account(
        &server,
        &dir,
        "two@example.com",
        DocsMode::Shortcut,
        Arc::clone(&budget),
    );

    one.content
        .read(&reference("a", CHUNK_SIZE), 0, 10)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(5)).await;
    // Another account needs room: the least recently used file goes.
    two.content
        .read(&reference("b", CHUNK_SIZE), 0, 10)
        .await
        .unwrap();
    assert_eq!(
        one.content
            .cached_chunks(&reference("a", CHUNK_SIZE))
            .unwrap()
            .0,
        0
    );
    assert_eq!(budget.used().unwrap(), CHUNK_SIZE);

    // An open file is never evicted: the limit may be exceeded while it stays open.
    two.content.open(&reference("b", CHUNK_SIZE)).unwrap();
    one.content
        .read(&reference("a", CHUNK_SIZE), 0, 10)
        .await
        .unwrap();
    assert_eq!(budget.used().unwrap(), 2 * CHUNK_SIZE);
    two.content.release("b");
    budget.make_room(0).unwrap();
    assert_eq!(budget.used().unwrap(), CHUNK_SIZE);

    // Pinned files neither count nor get evicted.
    one.content.pin(&reference("c", CHUNK_SIZE)).unwrap();
    one.content
        .ensure_complete(&reference("c", CHUNK_SIZE))
        .await
        .unwrap();
    budget.make_room(CHUNK_SIZE).unwrap();
    assert_eq!(
        one.content
            .cached_chunks(&reference("c", CHUNK_SIZE))
            .unwrap()
            .0,
        1
    );
    assert_eq!(budget.used().unwrap(), 0);

    let report = one.content.clear().unwrap();
    assert_eq!(report.pinned, CHUNK_SIZE);
    assert_eq!(
        one.content
            .cached_chunks(&reference("c", CHUNK_SIZE))
            .unwrap()
            .0,
        1
    );
}

#[tokio::test]
async fn exports_are_cached_per_version() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files/doc1/export"))
        .and(query_param(
            "mimeType",
            "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(b"PK docx bytes".to_vec()))
        .expect(2)
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Export,
        CacheBudget::unlimited(),
    );
    let path = account
        .export
        .ensure("doc1", mime::DOCUMENT, "v:1")
        .await
        .unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"PK docx bytes");
    account
        .export
        .ensure("doc1", mime::DOCUMENT, "v:1")
        .await
        .unwrap();
    assert!(account.export.cached("doc1", "v:2").is_none());
    account
        .export
        .ensure("doc1", mime::DOCUMENT, "v:2")
        .await
        .unwrap();
}

#[tokio::test]
async fn shared_drives_and_shared_with_me_are_listed() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/drives"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"drives": [
            {"id": "0ATEAM", "name": "Equipe", "createdTime": "2024-01-01T00:00:00Z"}
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'0ATEAM' in parents and trashed = false"))
        .and(query_param("corpora", "drive"))
        .and(query_param("driveId", "0ATEAM"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"files": [file("t1", "plano.pdf", 3, "x")]})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "sharedWithMe = true and trashed = false"))
        .and(query_param_is_missing("corpora"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"files": [file("s1", "convite.pdf", 3, "y")]})),
        )
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        CacheBudget::unlimited(),
    );

    let team = account.resolve_path("Shared drives/Equipe").await.unwrap();
    assert_eq!(team.kind, NodeKind::SharedDrive);
    assert_eq!(team.parent, Some(SHARED_DRIVES_INODE));
    let plano = account
        .resolve_path("Shared drives/Equipe/plano.pdf")
        .await
        .unwrap();
    assert_eq!(plano.size, 3);
    let shared = account
        .resolve_path("Shared with me/convite.pdf")
        .await
        .unwrap();
    assert_eq!(shared.parent, Some(SHARED_WITH_ME_INODE));
}

#[tokio::test]
async fn shortcuts_resolve_to_their_targets() {
    let server = MockServer::start().await;
    listing(
        &server,
        "root",
        vec![
            json!({"id": "sc1", "name": "Pasta do cliente", "mimeType": mime::SHORTCUT,
               "shortcutDetails": {"targetId": "F9", "targetMimeType": mime::FOLDER}}),
            json!({"id": "sc2", "name": "contrato.pdf", "mimeType": mime::SHORTCUT,
               "shortcutDetails": {"targetId": "P9", "targetMimeType": "application/pdf"}}),
            json!({"id": "sc3", "name": "Planilha", "mimeType": mime::SHORTCUT,
               "shortcutDetails": {"targetId": "S9", "targetMimeType": mime::SPREADSHEET}}),
            json!({"id": "sc4", "name": "sumiu.pdf", "mimeType": mime::SHORTCUT,
               "shortcutDetails": {"targetId": "GONE", "targetMimeType": "application/pdf"}}),
        ],
    )
    .await;
    listing(&server, "F9", vec![file("in1", "dentro.txt", 2, "z")]).await;
    Mock::given(path("/drive/v3/files/P9"))
        .and(query_param_is_missing("alt"))
        .respond_with(ResponseTemplate::new(200).set_body_json(file(
            "P9",
            "contrato-original.pdf",
            1234,
            "m",
        )))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files/GONE"))
        .respond_with(ResponseTemplate::new(404))
        .mount(&server)
        .await;
    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        CacheBudget::unlimited(),
    );

    let folder = account
        .resolve_path("My Drive/Pasta do cliente")
        .await
        .unwrap();
    assert_eq!(
        (folder.kind, folder.remote_id()),
        (NodeKind::Folder, Some("F9"))
    );
    assert!(
        account
            .resolve_path("My Drive/Pasta do cliente/dentro.txt")
            .await
            .is_ok()
    );
    let pdf = account.resolve_path("My Drive/contrato.pdf").await.unwrap();
    assert_eq!(
        (pdf.kind, pdf.size, FileRef::of(&pdf).unwrap().drive_id),
        (NodeKind::File, 1234, "P9".into())
    );
    let sheet = account
        .resolve_path("My Drive/Planilha.gsheet")
        .await
        .unwrap();
    assert_eq!(
        sheet.link.as_deref(),
        Some("https://docs.google.com/spreadsheets/d/S9/edit")
    );
    let gone = account.resolve_path("My Drive/sumiu.pdf").await.unwrap();
    assert_eq!((gone.kind, gone.size), (NodeKind::Shortcut, 0));
}

#[derive(Default)]
struct Spy {
    inodes: Mutex<Vec<u64>>,
    entries: Mutex<Vec<(u64, String)>>,
}

impl KernelCache for Spy {
    fn inval_inode(&self, inode: u64) {
        self.inodes.lock().unwrap().push(inode);
    }
    fn inval_entry(&self, parent: u64, name: &str) {
        self.entries.lock().unwrap().push((parent, name.to_owned()));
    }
}

fn change(file: Value) -> Value {
    json!({"changeType": "file", "removed": false, "fileId": file["id"], "file": file})
}

#[tokio::test]
async fn changes_rename_edit_and_remove_and_tell_the_kernel() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files/root"))
        .respond_with(ResponseTemplate::new(200).set_body_json(folder("0AROOT", "My Drive")))
        .mount(&server)
        .await;
    listing(
        &server,
        "0AROOT",
        vec![
            file("a", "a.bin", CHUNK_SIZE, "v1"),
            file("b", "b.bin", 1, "b1"),
        ],
    )
    .await;
    media(&server, "a", CHUNK_SIZE).await;
    Mock::given(path("/drive/v3/changes/startPageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"startPageToken": "100"})))
        .expect(1)
        .mount(&server)
        .await;
    let mut renamed = file("a", "renamed.bin", CHUNK_SIZE, "v2");
    renamed["parents"] = json!(["0AROOT"]);
    Mock::given(path("/drive/v3/changes"))
        .and(query_param("pageToken", "100"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "changes": [change(renamed)], "nextPageToken": "101"})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/changes"))
        .and(query_param("pageToken", "101"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "changes": [{"changeType": "file", "removed": true, "fileId": "b"}],
            "newStartPageToken": "102"})))
        .mount(&server)
        .await;

    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        CacheBudget::unlimited(),
    );
    account.lister.resolve_my_drive().await.unwrap();
    let a = account.resolve_path("My Drive/a.bin").await.unwrap();
    account
        .content
        .read(&FileRef::of(&a).unwrap(), 0, 10)
        .await
        .unwrap();
    let spy = Spy::default();

    // First poll: only saves the cursor.
    assert_eq!(poll_changes(&account, &spy).await.unwrap(), 0);
    assert_eq!(
        account
            .store
            .sync_value(CHANGES_TOKEN_KEY)
            .unwrap()
            .as_deref(),
        Some("100")
    );
    // Second: two pages, then the new cursor.
    assert_eq!(poll_changes(&account, &spy).await.unwrap(), 2);
    assert_eq!(
        account
            .store
            .sync_value(CHANGES_TOKEN_KEY)
            .unwrap()
            .as_deref(),
        Some("102")
    );

    let renamed = account.store.node(a.inode).unwrap().unwrap();
    assert_eq!(
        (renamed.name.as_str(), renamed.md5.as_deref()),
        ("renamed.bin", Some("v2"))
    );
    assert!(
        account
            .store
            .child(MY_DRIVE_INODE, "b.bin")
            .unwrap()
            .is_none()
    );
    // The old bytes of the edited file are gone from the cache.
    assert!(account.store.cache_entry("a").unwrap().is_none());
    assert!(spy.inodes.lock().unwrap().contains(&a.inode));
    let entries = spy.entries.lock().unwrap();
    assert!(entries.contains(&(MY_DRIVE_INODE, "a.bin".into())));
    assert!(entries.contains(&(MY_DRIVE_INODE, "b.bin".into())));
}

#[tokio::test]
async fn pinned_folders_are_downloaded_and_kept() {
    let server = MockServer::start().await;
    listing(
        &server,
        "root",
        vec![folder("p", "Offline"), file("loose", "solto.bin", 5, "l")],
    )
    .await;
    listing(
        &server,
        "p",
        vec![
            file("x", "x.bin", CHUNK_SIZE + 5, "x"),
            folder("sub", "Sub"),
        ],
    )
    .await;
    listing(&server, "sub", vec![file("y", "y.bin", 7, "y")]).await;
    media(&server, "x", CHUNK_SIZE + 5).await;
    media(&server, "y", 7).await;
    let dir = tempfile::tempdir().unwrap();
    let budget = CacheBudget::new(1);
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        Arc::clone(&budget),
    );

    let pinned = account.resolve_path("My Drive/Offline").await.unwrap();
    assert!(account.store.add_pin(pinned.inode).unwrap());
    let report = reconcile_pins(&account).await.unwrap();
    assert_eq!(
        (report.files, report.complete, report.bytes),
        (2, 2, CHUNK_SIZE + 12)
    );
    assert!(account.store.cache_entry("x").unwrap().unwrap().complete);
    assert!(account.store.cache_entry("y").unwrap().unwrap().pinned);
    // A 1-byte limit does not touch them.
    budget.make_room(0).unwrap();
    assert!(account.store.cache_entry("x").unwrap().is_some());
    assert_eq!(budget.used().unwrap(), 0);

    // Unpinned: they count again and the budget can evict them.
    account.store.remove_pin(pinned.inode).unwrap();
    reconcile_pins(&account).await.unwrap();
    assert!(!account.store.cache_entry("x").unwrap().unwrap().pinned);
    budget.make_room(0).unwrap();
    assert!(account.store.cache_entry("x").unwrap().is_none());
}

/// Five pages of a 5 000-item folder (the Drive maximum is 1 000 per page): what the mount
/// adds to Google's own time must stay well under the 3 s target of M7.
#[tokio::test]
async fn a_folder_of_5000_items_is_listed_in_pages_quickly() {
    let server = MockServer::start().await;
    listing(&server, "root", vec![folder("big", "Grande")]).await;
    let q = "'big' in parents and trashed = false";
    for page in 0..5_u32 {
        let files: Vec<Value> = (0..1000)
            .map(|i| {
                let n = page * 1000 + i;
                file(&format!("f{n}"), &format!("arquivo {n}.pdf"), 1000, "m")
            })
            .collect();
        let mut body = json!({ "files": files });
        if page < 4 {
            body["nextPageToken"] = json!(format!("p{}", page + 1));
        }
        let mock = Mock::given(path("/drive/v3/files")).and(query_param("q", q));
        let mock = if page == 0 {
            mock.and(query_param_is_missing("pageToken"))
        } else {
            mock.and(query_param("pageToken", format!("p{page}")))
        };
        mock.respond_with(ResponseTemplate::new(200).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
    }
    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        CacheBudget::unlimited(),
    );
    let big = account.resolve_path("My Drive/Grande").await.unwrap();

    let start = std::time::Instant::now();
    account.lister.ensure_listed(big.inode).await.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(account.store.children(big.inode).unwrap().len(), 5000);
    println!("5000 items listed locally in {elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
}

/// A folder shortcut to its own folder (or an ancestor) is an empty file; one to another
/// folder still opens as that folder.
#[tokio::test]
async fn folder_shortcuts_to_ancestors_do_not_loop() {
    let server = MockServer::start().await;
    let shortcut = |id: &str, name: &str, target: &str| {
        json!({"id": id, "name": name, "mimeType": mime::SHORTCUT,
               "createdTime": "2025-01-01T00:00:00Z", "modifiedTime": "2025-01-02T00:00:00Z",
               "shortcutDetails": {"targetId": target, "targetMimeType": mime::FOLDER}})
    };
    listing(&server, "root", vec![folder("a", "A"), folder("b", "B")]).await;
    listing(
        &server,
        "a",
        vec![
            folder("a1", "Dentro"),
            shortcut("s-self", "Para A", "a"),
            shortcut("s-other", "Para B", "b"),
        ],
    )
    .await;
    listing(&server, "a1", vec![shortcut("s-up", "Para cima", "a")]).await;
    listing(&server, "b", vec![file("bf", "b.txt", 1, "b")]).await;
    let dir = tempfile::tempdir().unwrap();
    let account = account(
        &server,
        &dir,
        "t@example.com",
        DocsMode::Shortcut,
        CacheBudget::unlimited(),
    );

    let to_self = account.resolve_path("My Drive/A/Para A").await.unwrap();
    assert_eq!(to_self.kind, NodeKind::Shortcut);
    let up = account
        .resolve_path("My Drive/A/Dentro/Para cima")
        .await
        .unwrap();
    assert_eq!(up.kind, NodeKind::Shortcut);
    let other = account.resolve_path("My Drive/A/Para B").await.unwrap();
    assert_eq!(other.kind, NodeKind::Folder);
    assert!(
        account
            .resolve_path("My Drive/A/Para B/b.txt")
            .await
            .is_ok()
    );
}
