//! Real FUSE mount against a mock Drive API. Needs `/dev/fuse` and `fusermount3`:
//! `cargo test -p zync-fuse -- --ignored`. The mount point lives under `$HOME`.

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::{FileExt, MetadataExt, PermissionsExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, UNIX_EPOCH};

use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};
use zync_core::Email;
use zync_core::account::{Account, AccountOptions};
use zync_core::auth::{Secret, StaticTokenProvider};
use zync_core::cache::{CHUNK_SIZE, CacheBudget};
use zync_core::config::DocsMode;
use zync_core::drive::{DriveClient, DriveOptions};
use zync_core::paths::Paths;
use zync_core::retry::RetryPolicy;
use zync_core::sync::{poll_changes, upload_pending};
use zync_fuse::is_mount_point;

const SIZE: u64 = 2 * CHUNK_SIZE + 123;
const MTIME_SECS: u64 = 1_762_500_000; // 2025-11-07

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
        ResponseTemplate::new(206)
            .insert_header("content-range", format!("bytes {start}-{end}/{len}"))
            .set_body_bytes(self.0[start as usize..=end as usize].to_vec())
    }
}

fn item(id: &str, name: &str, mime: &str, size: Option<u64>, created: u64) -> serde_json::Value {
    let mut value = json!({
        "id": id, "name": name, "mimeType": mime,
        "createdTime": format!("2025-11-0{created}T10:00:00.000Z"),
        "modifiedTime": "2025-11-07T07:20:00.000Z",
    });
    if let Some(size) = size {
        value["size"] = json!(size.to_string());
        value["md5Checksum"] = json!(format!("md5-{id}"));
    }
    value
}

async fn mock_drive(big: Arc<Vec<u8>>) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files/root"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": "0AROOT", "name": "My Drive", "mimeType": "application/vnd.google-apps.folder"}),
        ))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'0AROOT' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [
            item("d1", "Docs", "application/vnd.google-apps.folder", None, 1),
            item("f1", "big.bin", "application/octet-stream", Some(SIZE), 2),
            item("g1", "Plano", "application/vnd.google-apps.document", None, 3),
            item("x1", "x.txt", "text/plain", Some(1), 4),
            item("x2", "x.txt", "text/plain", Some(1), 5),
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'d1' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [
            item("n1", "nota.txt", "text/plain", Some(5), 6),
        ]})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/drives"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"drives": []})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/changes/startPageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"startPageToken": "7"})))
        .mount(&server)
        .await;
    let mut renamed = item(
        "f1",
        "enorme.bin",
        "application/octet-stream",
        Some(SIZE),
        2,
    );
    renamed["parents"] = json!(["0AROOT"]);
    Mock::given(path("/drive/v3/changes"))
        .and(query_param("pageToken", "7"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "changes": [{"changeType": "file", "fileId": "f1", "file": renamed}],
            "newStartPageToken": "8"
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files/f1"))
        .and(query_param("alt", "media"))
        .respond_with(RangeFile(big))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files/n1"))
        .and(query_param("alt", "media"))
        .respond_with(RangeFile(Arc::new(b"hello".to_vec())))
        .mount(&server)
        .await;
    server
}

async fn media_ranges(server: &MockServer, id: &str) -> Vec<(u64, u64)> {
    server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.url.path().ends_with(&format!("/files/{id}"))
                && r.url.query().is_some_and(|q| q.contains("alt=media"))
        })
        .map(|r| {
            let range = r.headers.get("range").unwrap().to_str().unwrap();
            let (a, b) = range
                .strip_prefix("bytes=")
                .unwrap()
                .split_once('-')
                .unwrap();
            (a.parse().unwrap(), b.parse().unwrap())
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "mounts a real FUSE filesystem"]
async fn browse_and_read_through_a_real_mount() {
    let big: Arc<Vec<u8>> = Arc::new((0..SIZE).map(|i| (i * 13 % 251) as u8).collect());
    let server = mock_drive(Arc::clone(&big)).await;

    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let base = tempfile::Builder::new()
        .prefix(".zync-fuse-test-")
        .tempdir_in(&home)
        .unwrap();
    let paths = Paths::under(&base.path().join("home"));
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
    let drive = DriveClient::with_options(
        Arc::new(StaticTokenProvider::new(Secret::new("t"))),
        options,
    )
    .unwrap();
    let account = Account::open(
        &paths,
        Email::parse("test@example.com").unwrap(),
        drive,
        AccountOptions {
            docs_mode: DocsMode::Shortcut,
            ..AccountOptions::default()
        },
        CacheBudget::unlimited(),
    )
    .unwrap();
    account.lister.resolve_my_drive().await.unwrap();
    let account = Arc::new(account);

    let mount_point = base.path().join("mnt");
    let mounted = zync_fuse::mount(
        Arc::clone(&account),
        &mount_point,
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    assert!(is_mount_point(&mount_point).unwrap());

    let root = mount_point.clone();
    let expected = Arc::clone(&big);
    // Blocking file system calls run outside the runtime threads that serve them.
    tokio::task::spawn_blocking(move || {
        let names = |dir: PathBuf| -> BTreeSet<String> {
            fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        assert_eq!(
            names(root.clone()),
            ["My Drive", "Shared drives", "Shared with me"]
                .map(String::from)
                .into()
        );
        assert!(names(root.join("Shared drives")).is_empty());
        let my_drive = root.join("My Drive");
        assert_eq!(
            names(my_drive.clone()),
            ["Docs", "Plano.gdoc", "big.bin", "x (2).txt", "x.txt"]
                .map(String::from)
                .into()
        );

        let meta = fs::metadata(my_drive.join("big.bin")).unwrap();
        assert_eq!(meta.len(), SIZE);
        assert_eq!(meta.permissions().mode() & 0o777, 0o644);
        let gdoc_meta = fs::metadata(my_drive.join("Plano.gdoc")).unwrap();
        assert_eq!(gdoc_meta.permissions().mode() & 0o777, 0o444);
        assert_eq!(meta.uid(), rustix::process::getuid().as_raw());
        assert_eq!(
            meta.modified().unwrap(),
            UNIX_EPOCH + Duration::from_secs(MTIME_SECS)
        );
        assert!(fs::metadata(my_drive.join("Docs")).unwrap().is_dir());

        // A partial read in the middle of the file.
        let file = fs::File::open(my_drive.join("big.bin")).unwrap();
        let mut buffer = [0_u8; 100];
        let offset = CHUNK_SIZE + 1000;
        file.read_exact_at(&mut buffer, offset).unwrap();
        assert_eq!(buffer, expected[offset as usize..offset as usize + 100]);
        drop(file);

        assert_eq!(
            fs::read_to_string(my_drive.join("Docs/nota.txt")).unwrap(),
            "hello"
        );
        // The .gdoc holds the JSON the official client writes, and stat agrees on its size.
        let gdoc = fs::read(my_drive.join("Plano.gdoc")).unwrap();
        assert_eq!(
            fs::metadata(my_drive.join("Plano.gdoc")).unwrap().len(),
            gdoc.len() as u64
        );
        let gdoc: serde_json::Value = serde_json::from_slice(&gdoc).unwrap();
        assert_eq!(gdoc["url"], "https://docs.google.com/document/d/g1/edit");
        assert_eq!(gdoc["email"], "test@example.com");
        assert_eq!(gdoc["resource_id"], "document:g1");
        // Only the desktop trash may be created at the account root.
        let err = fs::File::create(root.join("new.txt")).unwrap_err();
        assert_eq!(err.kind(), ErrorKind::PermissionDenied, "{err}");
        assert_eq!(
            fs::metadata(my_drive.join("missing")).unwrap_err().kind(),
            ErrorKind::NotFound
        );
        // No xattrs: after our ENOSYS the kernel answers "no ACL" for ACL names and
        // EOPNOTSUPP for the rest, without asking the daemon again.
        let big = my_drive.join("big.bin");
        let mut value = [0_u8; 64];
        let acl = rustix::fs::getxattr(&big, "system.posix_acl_access", &mut value[..]);
        assert_eq!(acl.unwrap_err(), rustix::io::Errno::NODATA);
        let user = rustix::fs::getxattr(&big, "user.test", &mut value[..]);
        assert_eq!(user.unwrap_err(), rustix::io::Errno::OPNOTSUPP);
    })
    .await
    .unwrap();

    // Only the chunk under the partial read was downloaded.
    assert_eq!(
        media_ranges(&server, "f1").await,
        [(CHUNK_SIZE, 2 * CHUNK_SIZE - 1)]
    );

    // Reading the whole file fetches the other chunks once each.
    let whole = tokio::task::spawn_blocking({
        let file = mount_point.join("My Drive/big.bin");
        move || fs::read(file).unwrap()
    })
    .await
    .unwrap();
    assert_eq!(whole, *big);
    let mut ranges = media_ranges(&server, "f1").await;
    ranges.sort_unstable();
    let downloaded: u64 = ranges.iter().map(|(a, b)| b - a + 1).sum();
    assert_eq!(downloaded, SIZE, "ranges: {ranges:?}");

    // A rename on the site reaches the mount through the changes poller, at once: the
    // kernel is told to forget the old name.
    let kernel = mounted.kernel_cache();
    assert_eq!(poll_changes(&account, kernel.as_ref()).await.unwrap(), 0);
    let my_drive = mount_point.join("My Drive");
    let before = my_drive.clone();
    tokio::task::spawn_blocking(move || assert!(before.join("big.bin").exists()))
        .await
        .unwrap();
    assert_eq!(poll_changes(&account, kernel.as_ref()).await.unwrap(), 1);
    tokio::task::spawn_blocking(move || {
        assert!(!my_drive.join("big.bin").exists());
        assert_eq!(
            fs::metadata(my_drive.join("enorme.bin")).unwrap().len(),
            SIZE
        );
    })
    .await
    .unwrap();

    tokio::task::spawn_blocking(move || mounted.unmount())
        .await
        .unwrap()
        .unwrap();
    assert!(!is_mount_point(&mount_point).unwrap());
}

/// Resumable uploads for the write test: every session collects its bytes and finishes
/// when they are all there.
/// `(method, target id, metadata, bytes received, total)`.
type UploadSession = (String, Option<String>, serde_json::Value, Vec<u8>, u64);

#[derive(Default)]
struct Uploads {
    base: Mutex<String>,
    sessions: Mutex<Vec<UploadSession>>,
}

struct StartUpload(Arc<Uploads>);

impl Respond for StartUpload {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let total = request
            .headers
            .get("x-upload-content-length")
            .and_then(|v| v.to_str().ok()?.parse().ok())
            .unwrap_or(0);
        let target = request
            .url
            .path()
            .strip_prefix("/upload/drive/v3/files/")
            .map(str::to_owned);
        let metadata = serde_json::from_slice(&request.body).unwrap_or(json!({}));
        let mut sessions = self.0.sessions.lock().unwrap();
        sessions.push((
            request.method.to_string(),
            target,
            metadata,
            Vec::new(),
            total,
        ));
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
        let mut sessions = self.0.sessions.lock().unwrap();
        let (_, target, metadata, received, total) = &mut sessions[index];
        received.extend_from_slice(&request.body);
        if (received.len() as u64) < *total {
            return ResponseTemplate::new(308)
                .insert_header("range", format!("bytes=0-{}", received.len() - 1).as_str());
        }
        let id = target.clone().unwrap_or_else(|| format!("new{index}"));
        let mut file = item(
            &id,
            metadata["name"].as_str().unwrap_or("x.txt"),
            "text/plain",
            Some(received.len() as u64),
            8,
        );
        file["md5Checksum"] = json!(format!("md5-{id}-{}", received.len()));
        file["parents"] = metadata
            .get("parents")
            .cloned()
            .unwrap_or_else(|| json!(["0AROOT"]));
        ResponseTemplate::new(200).set_body_json(file)
    }
}

async fn writable_drive(big: Arc<Vec<u8>>) -> (MockServer, Arc<Uploads>) {
    let server = mock_drive(big).await;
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
    // The conflict check before a new version: Drive still has what was listed.
    for (id, name) in [("x1", "x.txt"), ("x2", "x.txt")] {
        Mock::given(method("GET"))
            .and(path(format!("/drive/v3/files/{id}")))
            .and(query_param("fields", zync_core::drive::FILE_FIELDS))
            .respond_with(ResponseTemplate::new(200).set_body_json(item(
                id,
                name,
                "text/plain",
                Some(1),
                4,
            )))
            .mount(&server)
            .await;
    }
    for id in ["n1", "f1"] {
        Mock::given(method("PATCH"))
            .and(path(format!("/drive/v3/files/{id}")))
            .respond_with(ResponseTemplate::new(200).set_body_json(item(
                id,
                "x",
                "application/octet-stream",
                Some(1),
                2,
            )))
            .mount(&server)
            .await;
    }
    let mut folder = item("f9", "Pasta", "application/vnd.google-apps.folder", None, 9);
    folder["parents"] = json!(["0AROOT"]);
    Mock::given(method("POST"))
        .and(path("/drive/v3/files"))
        .respond_with(ResponseTemplate::new(200).set_body_json(folder))
        .mount(&server)
        .await;
    (server, uploads)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "mounts a real FUSE filesystem"]
async fn write_through_a_real_mount() {
    let big: Arc<Vec<u8>> = Arc::new((0..SIZE).map(|i| (i * 7 % 251) as u8).collect());
    let (server, uploads) = writable_drive(Arc::clone(&big)).await;

    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let base = tempfile::Builder::new()
        .prefix(".zync-fuse-test-")
        .tempdir_in(&home)
        .unwrap();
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
    let drive = DriveClient::with_options(
        Arc::new(StaticTokenProvider::new(Secret::new("t"))),
        options,
    )
    .unwrap();
    let account = Account::open(
        &Paths::under(&base.path().join("home")),
        Email::parse("test@example.com").unwrap(),
        drive,
        AccountOptions {
            upload_delay: Duration::ZERO,
            ..AccountOptions::default()
        },
        CacheBudget::unlimited(),
    )
    .unwrap();
    account.lister.resolve_my_drive().await.unwrap();
    let account = Arc::new(account);
    let mount_point = base.path().join("mnt");
    let mounted = zync_fuse::mount(
        Arc::clone(&account),
        &mount_point,
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    let uid = rustix::process::getuid().as_raw();
    let trash_name = format!(".Trash-{uid}");

    let root = mount_point.clone();
    let trash = trash_name.clone();
    tokio::task::spawn_blocking(move || {
        let my_drive = root.join("My Drive");
        let names = |dir: PathBuf| -> BTreeSet<String> {
            fs::read_dir(dir)
                .unwrap()
                .map(|e| e.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        names(my_drive.clone());
        names(my_drive.join("Docs"));

        // A new file reads back at once, from the local copy.
        fs::write(my_drive.join("novo.txt"), "conteúdo novo").unwrap();
        assert_eq!(
            fs::read_to_string(my_drive.join("novo.txt")).unwrap(),
            "conteúdo novo"
        );
        let meta = fs::metadata(my_drive.join("novo.txt")).unwrap();
        assert_eq!(meta.len(), "conteúdo novo".len() as u64);
        assert_eq!(meta.permissions().mode() & 0o777, 0o644);

        // An editor's lock file stays here (it is not in the uploads checked below).
        fs::write(my_drive.join(".~lock.novo.txt#"), "lock").unwrap();
        assert!(my_drive.join(".~lock.novo.txt#").exists());

        fs::create_dir(my_drive.join("Pasta")).unwrap();
        fs::write(my_drive.join("Pasta/dentro.txt"), "oi").unwrap();
        let err = fs::remove_dir(my_drive.join("Pasta")).unwrap_err();
        assert_eq!(
            err.raw_os_error(),
            Some(rustix::io::Errno::NOTEMPTY.raw_os_error())
        );

        // An editor's atomic save over x.txt.
        fs::write(my_drive.join("x.txt.k1"), "x salvo").unwrap();
        fs::rename(my_drive.join("x.txt.k1"), my_drive.join("x.txt")).unwrap();
        assert_eq!(
            fs::read_to_string(my_drive.join("x.txt")).unwrap(),
            "x salvo"
        );

        // Overwriting does not download the old content (O_TRUNC reaches open).
        fs::write(my_drive.join("x (2).txt"), "novo x2").unwrap();

        fs::rename(my_drive.join("novo.txt"), my_drive.join("Docs/novo2.txt")).unwrap();
        fs::remove_file(my_drive.join("Docs/nota.txt")).unwrap();
        assert_eq!(
            names(my_drive.join("Docs")),
            ["novo2.txt"].map(String::from).into()
        );

        // Dolphin's "Move to Trash" (freedesktop trash spec).
        let trash = root.join(&trash);
        fs::create_dir(&trash).unwrap();
        assert_eq!(
            fs::metadata(&trash).unwrap().permissions().mode() & 0o777,
            0o700
        );
        fs::create_dir(trash.join("files")).unwrap();
        fs::create_dir(trash.join("info")).unwrap();
        fs::write(
            trash.join("info/big.bin.trashinfo"),
            "[Trash Info]\nPath=/x/big.bin\nDeletionDate=2026-11-08T10:00:00\n",
        )
        .unwrap();
        fs::rename(my_drive.join("big.bin"), trash.join("files/big.bin")).unwrap();
        assert!(!my_drive.join("big.bin").exists());
        assert_eq!(
            fs::metadata(trash.join("files/big.bin")).unwrap().len(),
            SIZE
        );

        // Read-only places.
        let denied = fs::write(root.join("Shared with me/x.txt"), "x").unwrap_err();
        assert_eq!(denied.kind(), ErrorKind::PermissionDenied);
        let denied = fs::create_dir(root.join("Pasta")).unwrap_err();
        assert_eq!(denied.kind(), ErrorKind::PermissionDenied);
        let denied = fs::write(my_drive.join("Plano.gdoc"), "x").unwrap_err();
        assert_eq!(denied.kind(), ErrorKind::PermissionDenied);
        let looped = fs::rename(my_drive.join("Docs"), my_drive.join("Docs/sub")).unwrap_err();
        assert_eq!(
            looped.raw_os_error(),
            Some(rustix::io::Errno::INVAL.raw_os_error())
        );
    })
    .await
    .unwrap();
    assert!(media_ranges(&server, "x2").await.is_empty());

    let kernel = mounted.kernel_cache();
    upload_pending(&account, kernel.as_ref()).await.unwrap();
    assert!(account.store.queued_ops().unwrap().is_empty());

    let sessions = uploads.sessions.lock().unwrap().clone();
    let uploaded: BTreeSet<(String, String, Vec<u8>)> = sessions
        .iter()
        .map(|(verb, target, metadata, bytes, _)| {
            let what = target
                .clone()
                .unwrap_or_else(|| metadata["name"].as_str().unwrap().to_owned());
            (verb.clone(), what, bytes.clone())
        })
        .collect();
    let expected: BTreeSet<(String, String, Vec<u8>)> = [
        ("POST", "novo2.txt", "conteúdo novo"),
        ("POST", "dentro.txt", "oi"),
        ("PATCH", "x1", "x salvo"),
        ("PATCH", "x2", "novo x2"),
    ]
    .into_iter()
    .map(|(verb, what, bytes)| (verb.to_owned(), what.to_owned(), bytes.as_bytes().to_vec()))
    .collect();
    assert_eq!(uploaded, expected);
    let parents = |name: &str| {
        sessions
            .iter()
            .find(|(_, _, metadata, ..)| metadata["name"] == name)
            .map(|(_, _, metadata, ..)| metadata["parents"].clone())
            .unwrap()
    };
    assert_eq!(parents("novo2.txt"), json!(["d1"]));
    assert_eq!(parents("dentro.txt"), json!(["f9"]));

    let requests = server.received_requests().await.unwrap();
    let writes: Vec<(String, String, String)> = requests
        .iter()
        .filter(|r| r.method.as_str() != "GET" && r.url.path().starts_with("/drive/v3/"))
        .map(|r| {
            (
                r.method.to_string(),
                r.url.path().to_owned(),
                String::from_utf8_lossy(&r.body).into_owned(),
            )
        })
        .collect();
    let trashed: BTreeSet<&str> = writes
        .iter()
        .filter(|(verb, _, body)| verb == "PATCH" && body.contains("\"trashed\":true"))
        .map(|(_, path, _)| path.as_str())
        .collect();
    assert_eq!(trashed, ["/drive/v3/files/f1", "/drive/v3/files/n1"].into());
    assert!(
        writes.iter().all(|(_, _, body)| !body.contains(".Trash")),
        "the desktop trash stays local: {writes:?}"
    );
    assert!(sessions.iter().all(|(_, _, metadata, ..)| {
        !metadata["name"]
            .as_str()
            .unwrap_or("")
            .ends_with(".trashinfo")
    }));

    // After the upload, the new file reads from the cache (nothing to download).
    let docs = mount_point.join("My Drive/Docs");
    let content = tokio::task::spawn_blocking(move || fs::read_to_string(docs.join("novo2.txt")))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(content, "conteúdo novo");
    let downloads_of_new = server
        .received_requests()
        .await
        .unwrap()
        .iter()
        .filter(|r| {
            r.url.path().contains("/files/new")
                && r.url.query().is_some_and(|q| q.contains("alt=media"))
        })
        .count();
    assert_eq!(downloads_of_new, 0);

    tokio::task::spawn_blocking(move || mounted.unmount())
        .await
        .unwrap()
        .unwrap();
    assert!(!is_mount_point(&mount_point).unwrap());
}

/// What Dolphin really does on "Move to Trash", through KIO (`kioclient move … trash:/`).
/// Needs KDE's `kioclient`: `ZYNC_TEST_KIO=1 cargo test -p zync-fuse -- --ignored`. The
/// desktop trash of the session is not touched (`HOME` points at a temporary folder).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "mounts a real FUSE filesystem and runs kioclient"]
async fn dolphin_trash_through_kio() {
    if std::env::var_os("ZYNC_TEST_KIO").is_none() {
        eprintln!("skipped: set ZYNC_TEST_KIO=1");
        return;
    }
    let big: Arc<Vec<u8>> = Arc::new(vec![1; 10]);
    let (server, _uploads) = writable_drive(big).await;
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let base = tempfile::Builder::new()
        .prefix(".zync-fuse-test-")
        .tempdir_in(&home)
        .unwrap();
    let options = DriveOptions {
        base_url: Url::parse(&format!("{}/drive/v3/", server.uri())).unwrap(),
        metadata_rate: 1000.0,
        ..DriveOptions::default()
    };
    let drive = DriveClient::with_options(
        Arc::new(StaticTokenProvider::new(Secret::new("t"))),
        options,
    )
    .unwrap();
    let account = Account::open(
        &Paths::under(&base.path().join("home")),
        Email::parse("test@example.com").unwrap(),
        drive,
        AccountOptions {
            upload_delay: Duration::ZERO,
            ..AccountOptions::default()
        },
        CacheBudget::unlimited(),
    )
    .unwrap();
    account.lister.resolve_my_drive().await.unwrap();
    let account = Arc::new(account);
    let mount_point = base.path().join("mnt");
    let mounted = zync_fuse::mount(
        Arc::clone(&account),
        &mount_point,
        tokio::runtime::Handle::current(),
    )
    .unwrap();
    let kio_home = base.path().join("kio-home");
    fs::create_dir_all(&kio_home).unwrap();
    let target = mount_point.join("My Drive/big.bin");
    let status = tokio::task::spawn_blocking({
        let kio_home = kio_home.clone();
        move || {
            assert!(target.exists());
            std::process::Command::new("kioclient")
                .args(["--noninteractive", "move"])
                .arg(&target)
                .arg("trash:/")
                .env("HOME", &kio_home)
                .env("XDG_DATA_HOME", kio_home.join(".local/share"))
                .env("XDG_CONFIG_HOME", kio_home.join(".config"))
                .env("XDG_CACHE_HOME", kio_home.join(".cache"))
                .status()
                .unwrap()
        }
    })
    .await
    .unwrap();
    assert!(status.success(), "kioclient: {status}");
    upload_pending(&account, mounted.kernel_cache().as_ref())
        .await
        .unwrap();

    let uid = rustix::process::getuid().as_raw();
    let root = mount_point.clone();
    let (my_drive, trash_files, trash_info) = tokio::task::spawn_blocking(move || {
        let names = |dir: PathBuf| -> BTreeSet<String> {
            fs::read_dir(dir)
                .map(|entries| {
                    entries
                        .map(|e| e.unwrap().file_name().into_string().unwrap())
                        .collect()
                })
                .unwrap_or_default()
        };
        let trash = root.join(format!(".Trash-{uid}"));
        (
            names(root.join("My Drive")),
            names(trash.join("files")),
            names(trash.join("info")),
        )
    })
    .await
    .unwrap();
    assert!(!my_drive.contains("big.bin"), "{my_drive:?}");
    assert_eq!(trash_files, ["big.bin"].map(String::from).into());
    assert_eq!(trash_info, ["big.bin.trashinfo"].map(String::from).into());
    let requests = server.received_requests().await.unwrap();
    let writes: Vec<String> = requests
        .iter()
        .filter(|r| r.method.as_str() != "GET")
        .map(|r| {
            format!(
                "{} {} {}",
                r.method,
                r.url.path(),
                String::from_utf8_lossy(&r.body)
            )
        })
        .collect();
    assert_eq!(
        writes,
        ["PATCH /drive/v3/files/f1 {\"trashed\":true}"],
        "{writes:?}"
    );
    // KIO used the trash of the mount, not the one in (the temporary) home.
    let home_trash = kio_home.join(".local/share/Trash/files");
    assert!(
        fs::read_dir(&home_trash).map_or(true, |mut entries| entries.next().is_none()),
        "the file was copied to the home trash"
    );

    tokio::task::spawn_blocking(move || mounted.unmount())
        .await
        .unwrap()
        .unwrap();
}
