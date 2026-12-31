//! `org.zync.Daemon1` end to end: a private `dbus-daemon`, a mock Drive API, tokens in a
//! file and a real FUSE mount under `$HOME`. Needs `/dev/fuse`, `fusermount3` and
//! `dbus-daemon`: `cargo test -p zync-daemon -- --ignored`.

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::io::{BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use serde_json::json;
use url::Url;
use wiremock::matchers::{body_string_contains, method, path, path_regex, query_param};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};
use zync_core::Email;
use zync_core::auth::{FileTokenStore, OAuthEndpoints, Secret, TokenStore, Tokens};
use zync_core::config::{AccountConfig, Config};
use zync_core::dbus::{AccountInfo, ActivityInfo, Daemon1Proxy, DaemonError, PinInfo};
use zync_core::drive::DriveOptions;
use zync_core::paths::Paths;
use zync_core::retry::RetryPolicy;
use zync_daemon::{Daemon, DaemonOptions, service};

const EMAIL: &str = "test@example.com";

/// A private session bus, killed when dropped.
struct Bus {
    child: Child,
    address: String,
}

impl Bus {
    fn start() -> Self {
        let mut child = Command::new("dbus-daemon")
            .args(["--session", "--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut address = String::new();
        BufReader::new(child.stdout.take().unwrap())
            .read_line(&mut address)
            .unwrap();
        Self {
            child,
            address: address.trim().to_owned(),
        }
    }
}

impl Drop for Bus {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Unmounts the test mount even when the test fails halfway (a mount left behind would also
/// keep its temporary folder).
struct UnmountOnDrop(PathBuf);

impl Drop for UnmountOnDrop {
    fn drop(&mut self) {
        if zync_core::mounts::is_mount_point(&self.0).unwrap_or(false) {
            let _ = Command::new("fusermount3")
                .arg("-u")
                .arg("-z")
                .arg(&self.0)
                .status();
        }
    }
}

fn item(id: &str, name: &str, mime: &str, size: Option<u64>) -> serde_json::Value {
    let mut value = json!({
        "id": id, "name": name, "mimeType": mime, "parents": ["0AROOT"],
        "createdTime": "2026-11-01T10:00:00.000Z", "modifiedTime": "2026-11-01T10:00:00.000Z",
    });
    if let Some(size) = size {
        value["size"] = json!(size.to_string());
        value["md5Checksum"] = json!(format!("md5-{id}"));
    }
    value
}

fn mock_oauth(server: &MockServer) -> OAuthEndpoints {
    let url = |path: &str| Url::parse(&format!("{}{path}", server.uri())).unwrap();
    OAuthEndpoints {
        auth_url: url("/auth"),
        token_url: url("/token"),
        revoke_url: url("/revoke"),
    }
}

async fn mock_drive() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files/root"))
        .respond_with(ResponseTemplate::new(200).set_body_json(item(
            "0AROOT",
            "My Drive",
            "application/vnd.google-apps.folder",
            None,
        )))
        .mount(&server)
        .await;
    // Before the poller learns the real id, My Drive is listed by its alias.
    for parent in ["0AROOT", "root"] {
        Mock::given(path("/drive/v3/files"))
            .and(query_param(
                "q",
                format!("'{parent}' in parents and trashed = false").as_str(),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [
                item("d1", "Docs", "application/vnd.google-apps.folder", None),
            ]})))
            .mount(&server)
            .await;
    }
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'d1' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/drives"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"drives": []})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "user": {"emailAddress": EMAIL},
            "storageQuota": {"limit": "1000000000", "usage": "10", "usageInDrive": "7"},
        })))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/changes/startPageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"startPageToken": "1"})))
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/changes"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"newStartPageToken": "1"})))
        .mount(&server)
        .await;
    let location = format!("{}/upload/session/0", server.uri());
    Mock::given(path_regex("^/upload/drive/v3/files"))
        .and(query_param("uploadType", "resumable"))
        .respond_with(ResponseTemplate::new(200).insert_header("location", location.as_str()))
        .mount(&server)
        .await;
    Mock::given(method("PUT"))
        .and(path("/upload/session/0"))
        .respond_with(|request: &Request| {
            ResponseTemplate::new(200).set_body_json(item(
                "new1",
                "novo.txt",
                "text/plain",
                Some(request.body.len() as u64),
            ))
        })
        .mount(&server)
        .await;
    server
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[ignore = "mounts a real FUSE filesystem and runs dbus-daemon"]
async fn the_daemon_over_dbus() {
    let bus = Bus::start();
    let server = mock_drive().await;
    let home = PathBuf::from(std::env::var("HOME").unwrap());
    let base = tempfile::Builder::new()
        .prefix(".zync-daemon-test-")
        .tempdir_in(&home)
        .unwrap();
    let paths = Paths::under(&base.path().join("home"));
    let email = Email::parse(EMAIL).unwrap();
    let mount_point = base.path().join("mnt");
    let _unmount = UnmountOnDrop(mount_point.clone());

    let mut config = Config::default();
    config.oauth.client_id = Some("test-client".into());
    config.oauth.client_secret = Some("test-secret".into());
    config.accounts.push(AccountConfig {
        email: email.clone(),
        mount_point: mount_point.clone(),
        docs_mode: None,
        paused: false,
    });
    config.save(&paths.config_file()).unwrap();
    let tokens = Arc::new(FileTokenStore::new(paths.tokens_dir()));
    tokens
        .save(
            &email,
            &Tokens {
                refresh_token: Secret::new("r"),
                access_token: Secret::new("t"),
                expires_at: i64::MAX / 2,
            },
        )
        .unwrap();
    let options = DaemonOptions {
        tokens: tokens.clone(),
        drive: DriveOptions {
            base_url: Url::parse(&format!("{}/drive/v3/", server.uri())).unwrap(),
            retry: RetryPolicy {
                max_attempts: 2,
                base_delay: Duration::from_millis(5),
                max_delay: Duration::from_millis(10),
            },
            metadata_rate: 1000.0,
            ..DriveOptions::default()
        },
        oauth: mock_oauth(&server),
        upload_delay: Duration::ZERO,
    };
    let daemon = Daemon::new(paths.clone(), config, options);
    let connection = service::serve(Arc::clone(&daemon), Some(&bus.address))
        .await
        .unwrap();
    daemon.attach_bus(connection.clone());
    // A second daemon on the same bus is refused.
    let other = Daemon::new(
        paths.clone(),
        Config::default(),
        DaemonOptions {
            tokens: tokens.clone(),
            drive: DriveOptions::default(),
            oauth: mock_oauth(&server),
            upload_delay: Duration::ZERO,
        },
    );
    assert!(matches!(
        service::serve(other, Some(&bus.address)).await,
        Err(service::ServeError::NameTaken)
    ));

    let client = zbus::connection::Builder::address(bus.address.as_str())
        .unwrap()
        .build()
        .await
        .unwrap();
    let proxy = Daemon1Proxy::new(&client).await.unwrap();
    let mut states = proxy.receive_status_changed().await.unwrap();
    daemon.start_all().await;
    let monitor = tokio::spawn(Arc::clone(&daemon).monitor());

    // The interface is introspectable, signals included.
    let xml = zbus::fdo::IntrospectableProxy::builder(&client)
        .destination("org.zync.Daemon1")
        .unwrap()
        .path("/org/zync/Daemon1")
        .unwrap()
        .build()
        .await
        .unwrap()
        .introspect()
        .await
        .unwrap();
    for name in [
        "ListAccounts",
        "AddAccount",
        "StatusChanged",
        "ErrorRaised",
        "Quit",
    ] {
        assert!(xml.contains(name), "{name} missing from the introspection");
    }

    // States come as signals.
    let first = tokio::time::timeout(Duration::from_secs(10), states.next())
        .await
        .unwrap()
        .unwrap();
    let args = first.args().unwrap();
    assert_eq!(args.email, EMAIL);
    let accounts: Vec<AccountInfo> = proxy
        .list_accounts()
        .await
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].email, EMAIL);
    assert_eq!(accounts[0].mount_point, mount_point.display().to_string());
    assert!(!accounts[0].paused);

    // Offline folders.
    assert!(proxy.pin(EMAIL, "My Drive/Docs").await.unwrap());
    assert!(!proxy.pin(EMAIL, "My Drive/Docs").await.unwrap());
    let pins: Vec<PinInfo> = proxy
        .list_pins(EMAIL)
        .await
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(pins[0].path, "My Drive/Docs");
    assert_eq!(pins[0].state, "ready");
    proxy.unpin(EMAIL, "My Drive/Docs").await.unwrap();
    let again = proxy.unpin(EMAIL, "My Drive/Docs").await.unwrap_err();
    assert!(matches!(
        DaemonError::from(again),
        DaemonError::NotPinned(_)
    ));
    let missing = proxy.pin(EMAIL, "My Drive/Nada").await.unwrap_err();
    assert!(matches!(
        DaemonError::from(missing),
        DaemonError::NotFound(_)
    ));
    let unknown = proxy.pin("x@example.com", "My Drive").await.unwrap_err();
    assert!(matches!(
        DaemonError::from(unknown),
        DaemonError::NoSuchAccount(_)
    ));

    // Pause and resume.
    proxy.set_paused(EMAIL, true).await.unwrap();
    let (_, _, state, paused, _) = proxy.list_accounts().await.unwrap().remove(0);
    assert_eq!((state.as_str(), paused), ("paused", true));
    let saved = Config::load(&paths.config_file()).unwrap();
    assert!(saved.accounts[0].paused);
    proxy.set_paused(EMAIL, false).await.unwrap();
    let (_, _, state, paused, _) = proxy.list_accounts().await.unwrap().remove(0);
    assert!(state != "paused" && !paused, "{state}");

    // A write through the mount shows up in the activity list.
    let target = mount_point.join("My Drive/novo.txt");
    tokio::task::spawn_blocking(move || std::fs::write(target, "oi").unwrap())
        .await
        .unwrap();
    for _ in 0..200 {
        let activity = proxy.recent_activity(10).await.unwrap();
        if !activity.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    let activity: Vec<ActivityInfo> = proxy
        .recent_activity(10)
        .await
        .unwrap()
        .into_iter()
        .map(Into::into)
        .collect();
    assert_eq!(
        (
            activity[0].email.as_str(),
            activity[0].path.as_str(),
            activity[0].action.as_str(),
            activity[0].state.as_str()
        ),
        (EMAIL, "My Drive/novo.txt", "uploaded", "ok")
    );
    let mut state = String::new();
    for _ in 0..200 {
        state = proxy.list_accounts().await.unwrap().remove(0).2;
        if state == "idle" {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(state, "idle", "the account settles once the upload is done");

    // What the window shows: name and quota, cache use, queue, folders to choose.
    let mut details = proxy.account_details(EMAIL).await.unwrap();
    for _ in 0..100 {
        if details.2 > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        details = proxy.account_details(EMAIL).await.unwrap();
    }
    let (_name, used, limit, docs_mode, _cached, last_sync) = details;
    assert_eq!(
        (used, limit, docs_mode.as_str()),
        (10, 1_000_000_000, "shortcut")
    );
    assert!(last_sync > 0, "a poll has run");
    assert_eq!(proxy.drive_usage(EMAIL).await.unwrap(), 7);
    let (_, cache_limit, _) = proxy.cache_usage().await.unwrap();
    assert_eq!(cache_limit, 10 * 1024 * 1024 * 1024);
    assert_eq!(proxy.queue_length(EMAIL).await.unwrap(), 0);
    assert_eq!(proxy.retry_queue(EMAIL).await.unwrap(), 0);
    let top: Vec<String> = proxy
        .list_folders(EMAIL, "")
        .await
        .unwrap()
        .into_iter()
        .map(|(name, ..)| name)
        .collect();
    assert_eq!(top, ["My Drive", "Shared drives", "Shared with me"]);
    let inside = proxy.list_folders(EMAIL, "My Drive").await.unwrap();
    assert_eq!(inside, [("Docs".to_owned(), false, 0)]);

    // Settings: read, changed (and saved), refused when wrong.
    let settings: serde_json::Value =
        serde_json::from_str(&proxy.get_config().await.unwrap()).unwrap();
    assert_eq!(settings["cache_limit_gib"], 10);
    proxy
        .set_config(r#"{"cache_limit_gib": 3, "delete_mode": "permanent"}"#)
        .await
        .unwrap();
    let settings: serde_json::Value =
        serde_json::from_str(&proxy.get_config().await.unwrap()).unwrap();
    assert_eq!(settings["cache_limit_gib"], 3);
    assert_eq!(
        Config::load(&paths.config_file())
            .unwrap()
            .defaults
            .cache_limit_gib,
        3
    );
    let bad = proxy.set_config(r#"{"bogus": 1}"#).await.unwrap_err();
    assert!(matches!(
        DaemonError::from(bad),
        DaemonError::InvalidConfig(_)
    ));
    assert!(proxy.transfers().await.unwrap().is_empty());
    let (_freed, pinned) = proxy.clear_cache(EMAIL).await.unwrap();
    assert_eq!(pinned, 0);

    // A sign-in starts in the browser and can be cancelled.
    let url = proxy.add_account().await.unwrap();
    assert!(url.starts_with(&format!("{}/auth?", server.uri())), "{url}");
    let busy = proxy.add_account().await.unwrap_err();
    assert!(matches!(
        DaemonError::from(busy),
        DaemonError::LoginInProgress(_)
    ));
    proxy.cancel_add_account().await.unwrap();
    let none = proxy.cancel_add_account().await.unwrap_err();
    assert!(matches!(DaemonError::from(none), DaemonError::NoLogin(_)));

    // A new mount point (onboarding): mounted there at once.
    let moved = base.path().join("mnt2");
    let _unmount_moved = UnmountOnDrop(moved.clone());
    proxy
        .set_account_options(EMAIL, &moved.display().to_string(), "")
        .await
        .unwrap();
    let (_, mount, ..) = proxy.list_accounts().await.unwrap().remove(0);
    assert_eq!(mount, moved.display().to_string());
    let listed = moved.join("My Drive");
    let names = tokio::task::spawn_blocking(move || {
        std::fs::read_dir(listed)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect::<Vec<_>>()
    })
    .await
    .unwrap();
    assert!(names.contains(&"novo.txt".to_owned()), "{names:?}");
    assert!(!zync_core::mounts::is_mount_point(&mount_point).unwrap_or(false));
    let bad = proxy
        .set_account_options(EMAIL, "relative/path", "")
        .await
        .unwrap_err();
    assert!(matches!(
        DaemonError::from(bad),
        DaemonError::InvalidConfig(_)
    ));
    let mount_point = moved;

    // Removing the account unmounts it, forgets everything local and withdraws the access.
    Mock::given(method("POST"))
        .and(path("/revoke"))
        .and(body_string_contains("token=r"))
        .respond_with(ResponseTemplate::new(200))
        .expect(1)
        .mount(&server)
        .await;
    proxy.remove_account(EMAIL).await.unwrap();
    assert!(proxy.list_accounts().await.unwrap().is_empty());
    assert!(!zync_core::mounts::is_mount_point(&mount_point).unwrap_or(false));
    assert!(!paths.account_data_dir(&email).exists());
    assert!(!paths.account_cache_dir(&email).exists());
    assert_eq!(tokens.load(&email).unwrap(), None);
    assert!(
        Config::load(&paths.config_file())
            .unwrap()
            .accounts
            .is_empty()
    );
    let gone = proxy.remove_account(EMAIL).await.unwrap_err();
    assert!(matches!(
        DaemonError::from(gone),
        DaemonError::NoSuchAccount(_)
    ));

    // Quit ends the daemon.
    proxy.quit().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), daemon.quit_requested())
        .await
        .unwrap();
    monitor.abort();
    daemon.shutdown().await;
}
