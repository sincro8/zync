//! M4 against a mock Drive API: local writes, the upload queue, resumable uploads,
//! conflicts, moves and the desktop trash.

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::io::Write;
use std::os::unix::fs::FileExt;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};
use url::Url;
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};
use zync_core::Email;
use zync_core::account::{Account, AccountOptions, SyncEvent};
use zync_core::auth::{Secret, StaticTokenProvider};
use zync_core::cache::{CacheBudget, FileRef};
use zync_core::config::DocsMode;
use zync_core::drive::{DriveClient, DriveOptions};
use zync_core::paths::Paths;
use zync_core::retry::RetryPolicy;
use zync_core::store::{LocalState, MY_DRIVE_INODE, OpKind, ROOT_INODE};
use zync_core::sync::{NoKernelCache, upload_pending};

const CHUNK: u64 = 256 * 1024;
const UID: u32 = 1000;

fn digest(data: &[u8]) -> String {
    let hash = data.iter().fold(1469598103934665603_u64, |h, b| {
        (h ^ u64::from(*b)).wrapping_mul(1099511628211)
    });
    format!("{hash:016x}")
}

#[derive(Debug, Clone)]
struct Session {
    method: String,
    /// The file id of an update session.
    target: Option<String>,
    metadata: Value,
    total: u64,
    received: Vec<u8>,
}

/// Resumable upload endpoint: sessions, chunks (`308` until complete), status queries and
/// failures on demand.
#[derive(Default)]
struct Uploads {
    base: Mutex<String>,
    sessions: Mutex<Vec<Session>>,
    /// Chunk requests (with data) that still go through; after them, `503` (the network
    /// is down). `None`: all go through.
    pass_chunks: Mutex<Option<u32>>,
    /// `Content-Range` of every session request, in order.
    ranges: Mutex<Vec<String>>,
}

impl Uploads {
    fn file_json(&self, index: usize, session: &Session) -> Value {
        let id = session
            .target
            .clone()
            .unwrap_or_else(|| format!("new{}", index + 1));
        // A new version keeps the file's name (the tests update "nota.txt").
        let name = session.metadata["name"]
            .as_str()
            .unwrap_or("nota.txt")
            .to_owned();
        let parents = session.metadata["parents"].clone();
        json!({
            "id": id, "name": name, "mimeType": "application/octet-stream",
            "size": session.received.len().to_string(),
            "md5Checksum": digest(&session.received),
            "version": "2",
            "parents": if parents.is_null() { json!(["ROOT"]) } else { parents },
            "createdTime": "2026-11-08T10:00:00.000Z",
            "modifiedTime": session.metadata["modifiedTime"].as_str().unwrap_or("2026-11-08T10:00:00.000Z"),
            "capabilities": {"canEdit": true, "canDownload": true},
        })
    }
}

struct StartUpload(Arc<Uploads>);

impl Respond for StartUpload {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let total = request
            .headers
            .get("x-upload-content-length")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        let target = request
            .url
            .path()
            .strip_prefix("/upload/drive/v3/files/")
            .map(str::to_owned);
        let mut sessions = self.0.sessions.lock().unwrap();
        sessions.push(Session {
            method: request.method.to_string(),
            target,
            metadata: serde_json::from_slice(&request.body).unwrap_or(json!({})),
            total,
            received: Vec::new(),
        });
        let location = format!(
            "{}/upload/session/{}",
            self.0.base.lock().unwrap(),
            sessions.len() - 1
        );
        ResponseTemplate::new(200).insert_header("location", location.as_str())
    }
}

struct SessionPut(Arc<Uploads>);

impl Respond for SessionPut {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let index: usize = request
            .url
            .path()
            .rsplit('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let range = request
            .headers
            .get("content-range")
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned();
        self.0.ranges.lock().unwrap().push(range.clone());
        if !request.body.is_empty() {
            let mut pass = self.0.pass_chunks.lock().unwrap();
            match pass.as_mut() {
                Some(0) => return ResponseTemplate::new(503),
                Some(left) => *left -= 1,
                None => {}
            }
        }
        let mut sessions = self.0.sessions.lock().unwrap();
        let session = &mut sessions[index];
        if let Some(spec) = range.strip_prefix("bytes ")
            && let Some((span, _)) = spec.split_once('/')
            && let Some((start, _)) = span.split_once('-')
        {
            let start: usize = start.parse().unwrap();
            assert_eq!(start, session.received.len(), "chunks arrive in order");
            session.received.extend_from_slice(&request.body);
        }
        if session.received.len() as u64 >= session.total {
            let file = self.0.file_json(index, session);
            return ResponseTemplate::new(200).set_body_json(file);
        }
        let template = ResponseTemplate::new(308);
        if session.received.is_empty() {
            template
        } else {
            template.insert_header(
                "range",
                format!("bytes=0-{}", session.received.len() - 1).as_str(),
            )
        }
    }
}

struct Fixture {
    server: MockServer,
    uploads: Arc<Uploads>,
    dir: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let server = MockServer::start().await;
        let uploads = Arc::new(Uploads::default());
        *uploads.base.lock().unwrap() = server.uri();
        Mock::given(path_regex("^/upload/drive/v3/files"))
            .and(query_param("uploadType", "resumable"))
            .respond_with(StartUpload(Arc::clone(&uploads)))
            .mount(&server)
            .await;
        Mock::given(method("PUT"))
            .and(path_regex("^/upload/session/"))
            .respond_with(SessionPut(Arc::clone(&uploads)))
            .mount(&server)
            .await;
        Self {
            server,
            uploads,
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn account(&self) -> Account {
        let options = DriveOptions {
            base_url: Url::parse(&format!("{}/drive/v3/", self.server.uri())).unwrap(),
            retry: RetryPolicy {
                max_attempts: 2,
                base_delay: Duration::from_millis(5),
                max_delay: Duration::from_millis(10),
            },
            metadata_rate: 1000.0,
            upload_chunk: CHUNK,
            ..DriveOptions::default()
        };
        let drive = DriveClient::with_options(
            Arc::new(StaticTokenProvider::new(Secret::new("t"))),
            options,
        )
        .unwrap();
        let account = Account::open(
            &Paths::under(self.dir.path()),
            Email::parse("test@example.com").unwrap(),
            drive,
            AccountOptions {
                docs_mode: DocsMode::Shortcut,
                upload_delay: Duration::ZERO,
                ..AccountOptions::default()
            },
            CacheBudget::unlimited(),
        )
        .unwrap();
        account.store.set_drive_id(MY_DRIVE_INODE, "ROOT").unwrap();
        account
    }

    fn sessions(&self) -> Vec<Session> {
        self.uploads.sessions.lock().unwrap().clone()
    }

    /// Requests other than uploads: `(method, path, query, body)`.
    async fn calls(&self) -> Vec<(String, String, String, Value)> {
        self.server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.path().starts_with("/drive/v3/"))
            .map(|r| {
                (
                    r.method.to_string(),
                    r.url.path().trim_start_matches("/drive/v3/").to_owned(),
                    r.url.query().unwrap_or("").to_owned(),
                    serde_json::from_slice(&r.body).unwrap_or(Value::Null),
                )
            })
            .collect()
    }
}

fn file(id: &str, name: &str, content: &[u8], parent: &str) -> Value {
    json!({
        "id": id, "name": name, "mimeType": "text/plain",
        "size": content.len().to_string(), "md5Checksum": digest(content), "version": "1",
        "parents": [parent],
        "createdTime": "2026-11-01T10:00:00.000Z", "modifiedTime": "2026-11-01T10:00:00.000Z",
        "capabilities": {"canEdit": true, "canDownload": true},
    })
}

fn folder(id: &str, name: &str, parent: &str) -> Value {
    json!({
        "id": id, "name": name, "mimeType": "application/vnd.google-apps.folder",
        "parents": [parent],
        "createdTime": "2026-11-01T09:00:00.000Z", "modifiedTime": "2026-11-01T09:00:00.000Z",
        "capabilities": {"canEdit": true, "canAddChildren": true},
    })
}

/// My Drive (`ROOT`) holds "Docs" (`d1`) and "nota.txt" (`n1`, with `content`).
async fn listed_my_drive(fx: &Fixture, account: &Account, content: &[u8]) {
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'ROOT' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [
            folder("d1", "Docs", "ROOT"),
            file("n1", "nota.txt", content, "ROOT"),
        ]})))
        .mount(&fx.server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'d1' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
        .mount(&fx.server)
        .await;
    let data = content.to_vec();
    Mock::given(method("GET"))
        .and(path("/drive/v3/files/n1"))
        .and(query_param("alt", "media"))
        .respond_with(move |_: &Request| ResponseTemplate::new(206).set_body_bytes(data.clone()))
        .mount(&fx.server)
        .await;
    account.lister.ensure_listed(MY_DRIVE_INODE).await.unwrap();
}

/// `files.get` of `id` answers `body` (the conflict check before an upload).
async fn remote_state(fx: &Fixture, id: &str, body: Value) {
    Mock::given(method("GET"))
        .and(path(format!("/drive/v3/files/{id}")))
        .and(query_param("fields", zync_core::drive::FILE_FIELDS))
        .respond_with(ResponseTemplate::new(200).set_body_json(body))
        .with_priority(1)
        .mount(&fx.server)
        .await;
}

async fn metadata_updates(fx: &Fixture, id: &str, response: Value) {
    Mock::given(method("PATCH"))
        .and(path(format!("/drive/v3/files/{id}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(response))
        .mount(&fx.server)
        .await;
}

fn bytes(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

async fn run_queue(account: &Account) -> usize {
    upload_pending(account, &NoKernelCache).await.unwrap()
}

#[tokio::test]
async fn a_new_file_is_uploaded_in_chunks_and_kept_in_the_cache() {
    let fx = Fixture::new().await;
    let account = fx.account();
    let data = bytes(2 * CHUNK as usize + 1000, 3);
    let (node, mut staged) = account
        .create_file(MY_DRIVE_INODE, "novo.bin", UID)
        .unwrap();
    // Not uploaded while it is open.
    assert_eq!(run_queue(&account).await, 0);
    staged.write_all(&data).unwrap();
    drop(staged);
    account.release_writer(node.inode);
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].method, "POST");
    assert_eq!(sessions[0].metadata["name"], "novo.bin");
    assert_eq!(sessions[0].metadata["parents"], json!(["ROOT"]));
    assert_eq!(sessions[0].received, data);
    assert_eq!(fx.uploads.ranges.lock().unwrap().len(), 3);

    let node = account.store.node(node.inode).unwrap().unwrap();
    assert_eq!(node.state, LocalState::Clean);
    assert_eq!(node.drive_id.as_deref(), Some("new1"));
    assert_eq!(node.md5.as_deref(), Some(digest(&data).as_str()));
    assert_eq!(node.size, data.len() as u64);
    assert!(account.store.queued_ops().unwrap().is_empty());
    // The uploaded bytes became the cache: reading needs no download.
    let cached = account
        .content
        .read_cached(&FileRef::of(&node).unwrap(), 0, 64)
        .unwrap();
    assert_eq!(cached.as_deref(), Some(&data[..64]));
    assert!(account.staging.metadata(node.inode).is_none());
}

#[tokio::test]
async fn an_interrupted_upload_resumes_where_drive_stopped_after_a_restart() {
    let fx = Fixture::new().await;
    let data = bytes(3 * CHUNK as usize, 9);
    let account = fx.account();
    let (node, staged) = account
        .create_file(MY_DRIVE_INODE, "grande.bin", UID)
        .unwrap();
    staged.write_all_at(&data, 0).unwrap();
    drop(staged);
    account.release_writer(node.inode);
    let inode = node.inode;
    // One chunk goes through, then the network fails: the operation keeps its session.
    *fx.uploads.pass_chunks.lock().unwrap() = Some(1);
    run_queue(&account).await;
    let op = &account.store.ops_for(inode).unwrap()[0];
    assert_eq!(op.attempts, 1);
    assert!(op.payload.session_uri.is_some());
    assert!(op.last_error.is_some());
    drop(account);
    let received = fx.sessions()[0].received.len();
    assert!(received > 0 && received < data.len(), "received {received}");

    // "Restart": a new account object over the same files; the network is back.
    *fx.uploads.pass_chunks.lock().unwrap() = None;
    let account = fx.account();
    let mut op = account.store.ops_for(inode).unwrap().remove(0);
    op.next_at = 0;
    account.store.save_op(&op).unwrap();
    fx.uploads.ranges.lock().unwrap().clear();
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1, "the saved session was reused");
    assert_eq!(sessions[0].received, data);
    let ranges = fx.uploads.ranges.lock().unwrap().clone();
    assert_eq!(
        ranges[0],
        format!("bytes */{}", data.len()),
        "asked where it stopped"
    );
    assert_eq!(
        ranges[1],
        format!(
            "bytes {received}-{}/{}",
            received + CHUNK as usize - 1,
            data.len()
        )
    );
    let node = account.store.node(inode).unwrap().unwrap();
    assert_eq!(node.state, LocalState::Clean);
}

#[tokio::test]
async fn editing_a_synced_file_uploads_a_new_version() {
    let fx = Fixture::new().await;
    let account = fx.account();
    let original = b"linha 1\n".to_vec();
    listed_my_drive(&fx, &account, &original).await;
    remote_state(&fx, "n1", file("n1", "nota.txt", &original, "ROOT")).await;
    let nota = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();

    let staged = account.open_for_write(nota.inode, false).await.unwrap();
    staged
        .write_all_at(b"linha 2\n", original.len() as u64)
        .unwrap();
    drop(staged);
    account.release_writer(nota.inode);
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].method, "PATCH");
    assert_eq!(sessions[0].target.as_deref(), Some("n1"));
    assert_eq!(sessions[0].received, b"linha 1\nlinha 2\n");
    let nota = account.store.node(nota.inode).unwrap().unwrap();
    assert_eq!(nota.state, LocalState::Clean);
    assert_eq!(
        nota.md5.as_deref(),
        Some(digest(b"linha 1\nlinha 2\n").as_str())
    );
}

#[tokio::test]
async fn opening_for_writing_without_writing_uploads_nothing() {
    let fx = Fixture::new().await;
    let account = fx.account();
    listed_my_drive(&fx, &account, b"igual").await;
    let nota = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();
    let staged = account.open_for_write(nota.inode, false).await.unwrap();
    drop(staged);
    account.release_writer(nota.inode);
    assert_eq!(run_queue(&account).await, 1);
    assert!(fx.sessions().is_empty());
    let nota = account.store.node(nota.inode).unwrap().unwrap();
    assert_eq!(nota.state, LocalState::Clean);
}

#[tokio::test]
async fn a_conflict_keeps_the_local_version_as_a_copy() {
    let fx = Fixture::new().await;
    let account = fx.account();
    let original = b"base".to_vec();
    listed_my_drive(&fx, &account, &original).await;
    // Someone else edited it on Drive meanwhile.
    remote_state(
        &fx,
        "n1",
        file("n1", "nota.txt", b"edited on the site", "ROOT"),
    )
    .await;
    let mut events = account.events.subscribe();
    let nota = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();

    let staged = account.open_for_write(nota.inode, true).await.unwrap();
    staged.write_all_at(b"edited here", 0).unwrap();
    drop(staged);
    account.release_writer(nota.inode);
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].method, "POST", "a new file, not a new version");
    let copy_name = sessions[0].metadata["name"].as_str().unwrap().to_owned();
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    assert_eq!(copy_name, format!("nota (conflicted copy {today}).txt"));
    assert_eq!(sessions[0].received, b"edited here");

    // The node is Drive's version again; the copy shows up next to it.
    let nota = account.store.node(nota.inode).unwrap().unwrap();
    assert_eq!(nota.state, LocalState::Clean);
    assert_eq!(
        nota.md5.as_deref(),
        Some(digest(b"edited on the site").as_str())
    );
    assert!(account.staging.metadata(nota.inode).is_none());
    let copy = account
        .store
        .child(MY_DRIVE_INODE, &copy_name)
        .unwrap()
        .unwrap();
    assert_eq!(copy.drive_id.as_deref(), Some("new1"));
    assert_eq!(
        events.try_recv().unwrap(),
        SyncEvent::Conflict {
            path: "My Drive/nota.txt".into(),
            copy: copy_name
        }
    );
}

#[tokio::test]
async fn an_atomic_save_uploads_a_new_version_of_the_replaced_file() {
    let fx = Fixture::new().await;
    let account = fx.account();
    let original = b"v1".to_vec();
    listed_my_drive(&fx, &account, &original).await;
    remote_state(&fx, "n1", file("n1", "nota.txt", &original, "ROOT")).await;
    let old = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();

    // What Kate (QSaveFile) does: write a temporary file, then rename it over the original.
    let (temp, staged) = account
        .create_file(MY_DRIVE_INODE, "nota.txt.Ab12Cd", UID)
        .unwrap();
    staged.write_all_at(b"v2", 0).unwrap();
    drop(staged);
    account.release_writer(temp.inode);
    account
        .rename(
            MY_DRIVE_INODE,
            "nota.txt.Ab12Cd",
            MY_DRIVE_INODE,
            "nota.txt",
            false,
        )
        .unwrap();
    assert_eq!(account.store.node(old.inode).unwrap(), None);
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].method.as_str(), sessions[0].target.as_deref()),
        ("PATCH", Some("n1"))
    );
    assert_eq!(sessions[0].received, b"v2");
    let saved = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();
    assert_eq!(saved.inode, temp.inode);
    assert_eq!(saved.state, LocalState::Clean);
    // Nothing was created or trashed on Drive.
    assert!(
        fx.calls().await.iter().all(|(verb, ..)| verb == "GET"),
        "{:?}",
        fx.calls().await
    );
}

#[tokio::test]
async fn moves_renames_and_deletes_reach_drive() {
    let fx = Fixture::new().await;
    let account = fx.account();
    listed_my_drive(&fx, &account, b"x").await;
    metadata_updates(&fx, "n1", file("n1", "renomeada.txt", b"x", "d1")).await;
    let docs = account
        .store
        .child(MY_DRIVE_INODE, "Docs")
        .unwrap()
        .unwrap();
    account.lister.ensure_listed(docs.inode).await.unwrap();

    account
        .rename(
            MY_DRIVE_INODE,
            "nota.txt",
            docs.inode,
            "renomeada.txt",
            false,
        )
        .unwrap();
    assert_eq!(run_queue(&account).await, 1);
    let calls = fx.calls().await;
    let (verb, path, query, body) = calls.last().unwrap().clone();
    assert_eq!((verb.as_str(), path.as_str()), ("PATCH", "files/n1"));
    assert!(
        query.contains("addParents=d1") && query.contains("removeParents=ROOT"),
        "{query}"
    );
    assert_eq!(body["name"], "renomeada.txt");
    let moved = account
        .store
        .child(docs.inode, "renomeada.txt")
        .unwrap()
        .unwrap();
    assert_eq!(moved.state, LocalState::Clean);

    account.unlink(docs.inode, "renomeada.txt").unwrap();
    assert!(
        account
            .store
            .child(docs.inode, "renomeada.txt")
            .unwrap()
            .is_none()
    );
    assert_eq!(run_queue(&account).await, 1);
    let (verb, path, _, body) = fx.calls().await.last().unwrap().clone();
    assert_eq!((verb.as_str(), path.as_str()), ("PATCH", "files/n1"));
    assert_eq!(body, json!({"trashed": true}));
    assert_eq!(account.store.node(moved.inode).unwrap(), None);
}

#[tokio::test]
async fn a_new_folder_is_created_before_the_files_inside_it() {
    let fx = Fixture::new().await;
    let account = fx.account();
    Mock::given(method("POST"))
        .and(path("/drive/v3/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(folder("f9", "Nova", "ROOT")))
        .mount(&fx.server)
        .await;
    let dir = account.make_dir(MY_DRIVE_INODE, "Nova", UID).unwrap();
    let (inner, staged) = account.create_file(dir.inode, "dentro.txt", UID).unwrap();
    staged.write_all_at(b"oi", 0).unwrap();
    drop(staged);
    account.release_writer(inner.inode);
    // A listing of the new folder never goes to Drive (it would list My Drive into it).
    account.store.mark_unlisted(dir.inode).unwrap();
    account.lister.ensure_listed(dir.inode).await.unwrap();
    let dir_now = account.store.node(dir.inode).unwrap().unwrap();
    assert!(!account.lister.needs_listing(&dir_now));
    assert_eq!(run_queue(&account).await, 2);

    let (verb, path, _, body) = fx.calls().await[0].clone();
    assert_eq!((verb.as_str(), path.as_str()), ("POST", "files"));
    assert_eq!(body["mimeType"], "application/vnd.google-apps.folder");
    assert_eq!(body["parents"], json!(["ROOT"]));
    let sessions = fx.sessions();
    assert_eq!(sessions[0].metadata["parents"], json!(["f9"]));
    assert_eq!(
        account
            .store
            .node(dir.inode)
            .unwrap()
            .unwrap()
            .drive_id
            .as_deref(),
        Some("f9")
    );
}

#[tokio::test]
async fn the_desktop_trash_trashes_and_restores_on_drive() {
    let fx = Fixture::new().await;
    let account = fx.account();
    listed_my_drive(&fx, &account, b"x").await;
    metadata_updates(&fx, "n1", file("n1", "nota.txt", b"x", "ROOT")).await;
    remote_state(&fx, "n1", file("n1", "nota.txt", b"x", "ROOT")).await;

    // What Dolphin does on "Move to Trash" (freedesktop trash spec).
    let trash = account.make_dir(ROOT_INODE, ".Trash-1000", UID).unwrap();
    let files = account.make_dir(trash.inode, "files", UID).unwrap();
    let info = account.make_dir(trash.inode, "info", UID).unwrap();
    let (card, staged) = account
        .create_file(info.inode, "nota.txt.trashinfo", UID)
        .unwrap();
    staged
        .write_all_at(
            b"[Trash Info]\nPath=/x/nota.txt\nDeletionDate=2026-11-08T10:00:00\n",
            0,
        )
        .unwrap();
    drop(staged);
    account.release_writer(card.inode);
    account
        .rename(MY_DRIVE_INODE, "nota.txt", files.inode, "nota.txt", false)
        .unwrap();
    assert_eq!(run_queue(&account).await, 1);

    let calls = fx.calls().await;
    let writes: Vec<_> = calls.iter().filter(|(verb, ..)| verb != "GET").collect();
    assert_eq!(writes.len(), 1, "only the trash reached Drive: {writes:?}");
    assert_eq!(writes[0].3, json!({"trashed": true}));
    assert!(
        fx.sessions().is_empty(),
        "nothing of .Trash-1000 was uploaded"
    );
    let trashed = account
        .store
        .child(files.inode, "nota.txt")
        .unwrap()
        .unwrap();
    assert_eq!(trashed.state, LocalState::Trashed);

    // Restore from the desktop trash: back to My Drive, out of Drive's trash.
    account
        .rename(files.inode, "nota.txt", MY_DRIVE_INODE, "nota.txt", false)
        .unwrap();
    assert_eq!(
        account.store.ops_for(trashed.inode).unwrap()[0].kind,
        OpKind::Patch
    );
    assert_eq!(run_queue(&account).await, 1);
    let (verb, _, query, body) = fx.calls().await.last().unwrap().clone();
    assert_eq!(verb, "PATCH");
    assert_eq!(body["trashed"], false);
    assert!(!query.contains("addParents"), "same folder: {query}");
    let back = account
        .store
        .child(MY_DRIVE_INODE, "nota.txt")
        .unwrap()
        .unwrap();
    assert_eq!(back.state, LocalState::Clean);

    // Emptying the desktop trash only forgets locally.
    account.unlink(info.inode, "nota.txt.trashinfo").unwrap();
    assert!(account.store.queued_ops().unwrap().is_empty());
}

#[tokio::test]
async fn editor_scratch_files_never_reach_drive() {
    let fx = Fixture::new().await;
    let account = fx.account();
    listed_my_drive(&fx, &account, b"v1").await;
    remote_state(&fx, "n1", file("n1", "nota.txt", b"v1", "ROOT")).await;

    // Kate's swap file and LibreOffice's lock file, written and removed while editing.
    for name in [".nota.txt.kate-swp", ".~lock.nota.txt#"] {
        let (node, staged) = account.create_file(MY_DRIVE_INODE, name, UID).unwrap();
        staged.write_all_at(b"scratch", 0).unwrap();
        drop(staged);
        account.release_writer(node.inode);
        assert_eq!(node.state, LocalState::Local);
    }
    assert_eq!(run_queue(&account).await, 0);
    for name in [".nota.txt.kate-swp", ".~lock.nota.txt#"] {
        account.unlink(MY_DRIVE_INODE, name).unwrap();
    }
    assert_eq!(run_queue(&account).await, 0);

    // A GTK atomic save through a scratch name still becomes a new version.
    let (temp, staged) = account
        .create_file(MY_DRIVE_INODE, ".goutputstream-Q1W2E3", UID)
        .unwrap();
    staged.write_all_at(b"v2", 0).unwrap();
    drop(staged);
    account.release_writer(temp.inode);
    account
        .rename(
            MY_DRIVE_INODE,
            ".goutputstream-Q1W2E3",
            MY_DRIVE_INODE,
            "nota.txt",
            false,
        )
        .unwrap();
    assert_eq!(run_queue(&account).await, 1);

    let sessions = fx.sessions();
    assert_eq!(sessions.len(), 1);
    assert_eq!(
        (sessions[0].method.as_str(), sessions[0].target.as_deref()),
        ("PATCH", Some("n1"))
    );
    assert_eq!(sessions[0].received, b"v2");
    assert!(
        fx.calls().await.iter().all(|(verb, ..)| verb == "GET"),
        "nothing was created or trashed"
    );
}
