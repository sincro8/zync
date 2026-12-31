//! `DriveClient` against a mock Drive API (`docs/07-drive-api.md`).

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use serde_json::json;
use url::Url;
use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zync_core::auth::{AuthError, AuthProvider, BoxFuture, Secret, StaticTokenProvider};
use zync_core::drive::{ABOUT_FIELDS, DriveClient, DriveError, DriveOptions, FILE_FIELDS};
use zync_core::retry::RetryPolicy;

const TOKEN: &str = "test-token";

fn policy(max_attempts: u32) -> RetryPolicy {
    RetryPolicy {
        max_attempts,
        base_delay: Duration::from_millis(20),
        max_delay: Duration::from_millis(150),
    }
}

fn options(server: &MockServer, retry: RetryPolicy) -> DriveOptions {
    DriveOptions {
        base_url: Url::parse(&format!("{}/drive/v3/", server.uri())).unwrap(),
        retry,
        metadata_rate: 1000.0,
        ..DriveOptions::default()
    }
}

fn client(server: &MockServer) -> DriveClient {
    client_with(server, policy(6))
}

fn client_with(server: &MockServer, retry: RetryPolicy) -> DriveClient {
    let auth = Arc::new(StaticTokenProvider::new(Secret::new(TOKEN)));
    DriveClient::with_options(auth, options(server, retry)).unwrap()
}

fn error_body(code: u16, reason: &str) -> serde_json::Value {
    json!({"error": {"code": code, "message": format!("{reason} message"),
                     "errors": [{"domain": "global", "reason": reason}]}})
}

fn ok_about() -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "user": {"emailAddress": "thiago@example.com", "displayName": "Thiago"},
        "storageQuota": {"limit": "15000000000", "usage": "13900000000",
                         "usageInDrive": "12000000000", "usageInDriveTrash": "100"}
    }))
}

#[tokio::test]
async fn about_parses_user_and_quota() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/about"))
        .and(query_param("fields", ABOUT_FIELDS))
        .and(header("authorization", format!("Bearer {TOKEN}").as_str()))
        .respond_with(ok_about())
        .expect(1)
        .mount(&server)
        .await;

    let about = client(&server).about().await.unwrap();
    assert_eq!(about.user.email_address, "thiago@example.com");
    assert_eq!(about.user.display_name.as_deref(), Some("Thiago"));
    assert_eq!(about.storage_quota.limit, Some(15_000_000_000));
    assert_eq!(about.storage_quota.usage, Some(13_900_000_000));
    assert_eq!(about.storage_quota.usage_in_drive_trash, Some(100));
}

#[tokio::test]
async fn list_children_sends_the_documented_query() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/drive/v3/files"))
        .and(query_param("q", "'root' in parents and trashed = false"))
        .and(query_param(
            "fields",
            format!("nextPageToken,files({FILE_FIELDS})").as_str(),
        ))
        .and(query_param("pageSize", "1000"))
        .and(query_param("orderBy", "createdTime"))
        .and(query_param("supportsAllDrives", "true"))
        .and(query_param("includeItemsFromAllDrives", "true"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "files": [
                {"id": "d1", "name": "Projetos", "mimeType": "application/vnd.google-apps.folder"},
                {"id": "f1", "name": "relatorio.pdf", "mimeType": "application/pdf",
                 "size": "2400000", "md5Checksum": "abc", "version": "3"},
                {"id": "g1", "name": "Plano", "mimeType": "application/vnd.google-apps.document"}
            ]
        })))
        .expect(1)
        .mount(&server)
        .await;

    let page = client(&server).list_children("root", None).await.unwrap();
    assert_eq!(page.next_page_token, None);
    let names: Vec<_> = page.files.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(names, ["Projetos", "relatorio.pdf", "Plano"]);
    assert!(page.files[0].is_folder());
    assert_eq!(page.files[1].size, Some(2_400_000));
    assert!(page.files[2].is_google_doc());
}

#[tokio::test]
async fn list_all_children_follows_page_tokens() {
    let server = MockServer::start().await;
    let file = |id: &str| json!({"id": id, "name": id, "mimeType": "text/plain", "size": "1"});
    Mock::given(path("/drive/v3/files"))
        .and(query_param_is_missing("pageToken"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({"files": [file("a"), file("b")], "nextPageToken": "p2"})),
        )
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("pageToken", "p2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [file("c")]})))
        .expect(1)
        .mount(&server)
        .await;

    let files = client(&server).list_all_children("folder-1").await.unwrap();
    let ids: Vec<_> = files.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["a", "b", "c"]);
}

#[tokio::test]
async fn find_children_named_escapes_quotes() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param(
            "q",
            "'root' in parents and name = 'O\\'Brien' and trashed = false",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": []})))
        .expect(1)
        .mount(&server)
        .await;

    let files = client(&server)
        .find_children_named("root", "O'Brien")
        .await
        .unwrap();
    assert!(files.is_empty());
}

#[tokio::test]
async fn get_file_asks_for_explicit_fields() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/files/abc-123"))
        .and(query_param("fields", FILE_FIELDS))
        .and(query_param("supportsAllDrives", "true"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": "abc-123", "name": "x.txt", "mimeType": "text/plain", "size": "5"}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let file = client(&server).get_file("abc-123").await.unwrap();
    assert_eq!(file.size, Some(5));
}

/// Acceptance item of M1: a simulated 429 makes the client back off and retry.
#[tokio::test]
async fn rate_limit_429_backs_off_and_retries() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(
            ResponseTemplate::new(429).set_body_json(error_body(429, "rateLimitExceeded")),
        )
        .up_to_n_times(2)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ok_about())
        .mount(&server)
        .await;

    let retry = policy(6);
    let start = Instant::now();
    let about = client_with(&server, retry).about().await.unwrap();
    let elapsed = start.elapsed();

    assert_eq!(about.user.email_address, "thiago@example.com");
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
    let minimum = retry.min_delay(1) + retry.min_delay(2);
    assert!(
        elapsed >= minimum,
        "waited {elapsed:?}, expected at least {minimum:?}"
    );
}

#[tokio::test]
async fn retry_after_is_honored_up_to_the_ceiling() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ResponseTemplate::new(429).insert_header("retry-after", "30"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ok_about())
        .mount(&server)
        .await;

    let start = Instant::now();
    client(&server).about().await.unwrap();
    let elapsed = start.elapsed();
    // Retry-After: 30 s is capped at max_delay (150 ms in the test policy).
    assert!(
        elapsed >= Duration::from_millis(150) && elapsed < Duration::from_secs(5),
        "{elapsed:?}"
    );
}

#[tokio::test]
async fn user_rate_limit_403_is_retried() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(
            ResponseTemplate::new(403).set_body_json(error_body(403, "userRateLimitExceeded")),
        )
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ok_about())
        .mount(&server)
        .await;

    client(&server).about().await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn server_errors_give_up_after_max_attempts() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ResponseTemplate::new(503).set_body_string("unavailable"))
        .mount(&server)
        .await;

    let err = client_with(&server, policy(4)).about().await.unwrap_err();
    assert!(
        matches!(err, DriveError::Api { status: 503, .. }),
        "{err:?}"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn permanent_errors_fail_fast() {
    type Check = fn(&DriveError) -> bool;
    let cases: [(u16, &str, Check); 4] = [
        (403, "insufficientFilePermissions", |e| {
            matches!(e, DriveError::PermissionDenied { .. })
        }),
        (403, "storageQuotaExceeded", |e| {
            matches!(e, DriveError::QuotaExceeded)
        }),
        (404, "notFound", |e| matches!(e, DriveError::NotFound)),
        (400, "invalid", |e| {
            matches!(e, DriveError::Api { status: 400, .. })
        }),
    ];
    for (status, reason, check) in cases {
        let server = MockServer::start().await;
        Mock::given(path("/drive/v3/files/x"))
            .respond_with(ResponseTemplate::new(status).set_body_json(error_body(status, reason)))
            .mount(&server)
            .await;
        let err = client(&server).get_file("x").await.unwrap_err();
        assert!(check(&err), "{status} {reason}: {err:?}");
        assert_eq!(
            server.received_requests().await.unwrap().len(),
            1,
            "{status} {reason}"
        );
    }
}

#[tokio::test]
async fn network_errors_are_retried_then_reported() {
    // A port that was free a moment ago: nothing accepts connections there.
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let retry = RetryPolicy {
        max_attempts: 3,
        base_delay: Duration::from_millis(5),
        max_delay: Duration::from_millis(10),
    };
    let options = DriveOptions {
        base_url: Url::parse(&format!("http://127.0.0.1:{port}/drive/v3/")).unwrap(),
        retry,
        metadata_rate: 1000.0,
        ..DriveOptions::default()
    };
    let auth = Arc::new(StaticTokenProvider::new(Secret::new(TOKEN)));
    let client = DriveClient::with_options(auth, options).unwrap();

    let start = Instant::now();
    let err = client.about().await.unwrap_err();
    assert!(err.is_network(), "{err:?}");
    // Connection refused: one backoff (two attempts) before giving up.
    assert!(start.elapsed() >= retry.min_delay(1));
}

/// Hands out `old` until invalidated, then `new`.
struct RotatingProvider {
    current: Mutex<&'static str>,
    invalidations: AtomicUsize,
}

impl AuthProvider for RotatingProvider {
    fn access_token(&self) -> BoxFuture<'_, Result<Secret, AuthError>> {
        let token = *self.current.lock().unwrap();
        Box::pin(async move { Ok(Secret::new(token)) })
    }

    fn invalidate<'a>(&'a self, rejected: &'a Secret) -> BoxFuture<'a, ()> {
        self.invalidations.fetch_add(1, Ordering::SeqCst);
        let mut current = self.current.lock().unwrap();
        if rejected.expose() == *current {
            *current = "new";
        }
        Box::pin(async {})
    }
}

#[tokio::test]
async fn unauthorized_refreshes_the_token_once() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .and(header("authorization", "Bearer old"))
        .respond_with(ResponseTemplate::new(401).set_body_json(error_body(401, "authError")))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/drive/v3/about"))
        .and(header("authorization", "Bearer new"))
        .respond_with(ok_about())
        .expect(1)
        .mount(&server)
        .await;

    let auth = Arc::new(RotatingProvider {
        current: Mutex::new("old"),
        invalidations: AtomicUsize::new(0),
    });
    let client = DriveClient::with_options(auth.clone(), options(&server, policy(6))).unwrap();
    client.about().await.unwrap();
    assert_eq!(auth.invalidations.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn repeated_unauthorized_is_reported() {
    let server = MockServer::start().await;
    Mock::given(path("/drive/v3/about"))
        .respond_with(ResponseTemplate::new(401))
        .expect(2)
        .mount(&server)
        .await;

    let auth = Arc::new(RotatingProvider {
        current: Mutex::new("old"),
        invalidations: AtomicUsize::new(0),
    });
    let client = DriveClient::with_options(auth, options(&server, policy(6))).unwrap();
    assert!(matches!(
        client.about().await,
        Err(DriveError::Unauthorized)
    ));
}

#[tokio::test]
async fn after_giving_up_offline_requests_fail_fast() {
    let port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let retry = RetryPolicy {
        max_attempts: 6,
        base_delay: Duration::from_millis(40),
        max_delay: Duration::from_millis(80),
    };
    let options = DriveOptions {
        base_url: Url::parse(&format!("http://127.0.0.1:{port}/drive/v3/")).unwrap(),
        retry,
        metadata_rate: 1000.0,
        ..DriveOptions::default()
    };
    let auth = Arc::new(StaticTokenProvider::new(Secret::new(TOKEN)));
    let client = DriveClient::with_options(auth, options).unwrap();
    assert!(!client.is_offline());

    // Connection refused: 2 attempts (1 backoff), not 6.
    let start = Instant::now();
    assert!(client.about().await.unwrap_err().is_network());
    let first = start.elapsed();
    assert!(first >= retry.min_delay(1), "{first:?}");
    assert!(
        first < retry.min_delay(1) + retry.max_delay * 2,
        "{first:?}"
    );
    assert!(client.is_offline());

    // While offline: one attempt, no backoff.
    let start = Instant::now();
    assert!(client.about().await.unwrap_err().is_network());
    assert!(
        start.elapsed() < retry.min_delay(1),
        "{:?}",
        start.elapsed()
    );
}

/// A network that drops packets: after the client gave up once, a request that gets no
/// answer fails after the short offline limit, not after the full timeouts.
#[tokio::test]
async fn offline_requests_without_an_answer_give_up_quickly() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut held = Vec::new();
        for n in 0.. {
            let Ok((socket, _)) = listener.accept().await else {
                return;
            };
            // The first connections are cut (the client gives up and goes offline); the
            // next ones are accepted and never answered.
            if n >= 2 {
                held.push(socket);
            }
        }
    });
    let options = DriveOptions {
        base_url: Url::parse(&format!("http://127.0.0.1:{port}/drive/v3/")).unwrap(),
        retry: RetryPolicy {
            max_attempts: 2,
            base_delay: Duration::from_millis(20),
            max_delay: Duration::from_millis(40),
        },
        metadata_rate: 1000.0,
        offline_timeout: Duration::from_millis(300),
        ..DriveOptions::default()
    };
    let auth = Arc::new(StaticTokenProvider::new(Secret::new(TOKEN)));
    let client = DriveClient::with_options(auth, options).unwrap();
    assert!(client.about().await.unwrap_err().is_network());
    assert!(client.is_offline());

    let start = Instant::now();
    let err = client.about().await.unwrap_err();
    assert!(matches!(err, DriveError::Unreachable), "{err:?}");
    assert!(err.is_network());
    let elapsed = start.elapsed();
    assert!(elapsed >= Duration::from_millis(300), "{elapsed:?}");
    assert!(elapsed < Duration::from_secs(2), "{elapsed:?}");
    assert!(client.is_offline());
}
