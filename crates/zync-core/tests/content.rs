//! `ContentStore` and `Lister` against a mock Drive API that honors `Range`.

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::os::unix::fs::MetadataExt;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::json;
use url::Url;
use wiremock::matchers::{method, path, query_param};
use wiremock::{Mock, MockServer, Request, Respond, ResponseTemplate};
use zync_core::auth::{Secret, StaticTokenProvider};
use zync_core::cache::{CHUNK_SIZE, CacheBudget, ContentStore, FileRef};
use zync_core::config::DocsMode;
use zync_core::drive::{DriveClient, DriveOptions};
use zync_core::retry::RetryPolicy;
use zync_core::store::{MY_DRIVE_INODE, Store};
use zync_core::sync::Lister;

/// 2 full chunks and a short third one.
const SIZE: u64 = 2 * CHUNK_SIZE + 123;

fn content(size: u64) -> Vec<u8> {
    (0..size).map(|i| (i * 7 % 251) as u8).collect()
}

/// Serves `bytes=a-b` slices of `data` with 206, like Drive's `alt=media`.
struct RangeFile {
    data: Arc<Vec<u8>>,
    delay: Duration,
}

impl Respond for RangeFile {
    fn respond(&self, request: &Request) -> ResponseTemplate {
        let len = self.data.len() as u64;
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
            .set_body_bytes(self.data[start as usize..=end as usize].to_vec())
            .set_delay(self.delay)
    }
}

struct Fixture {
    server: MockServer,
    dir: tempfile::TempDir,
    drive: DriveClient,
    store: Arc<Store>,
    data: Arc<Vec<u8>>,
}

impl Fixture {
    async fn new(delay: Duration) -> Self {
        let server = MockServer::start().await;
        let data = Arc::new(content(SIZE));
        Mock::given(method("GET"))
            .and(path("/drive/v3/files/big"))
            .and(query_param("alt", "media"))
            .respond_with(RangeFile {
                data: Arc::clone(&data),
                delay,
            })
            .mount(&server)
            .await;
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
        Self {
            server,
            dir: tempfile::tempdir().unwrap(),
            drive,
            store: Arc::new(Store::open_in_memory().unwrap()),
            data,
        }
    }

    fn content_store(&self) -> ContentStore {
        ContentStore::new(
            &self.dir.path().join("content"),
            self.drive.clone(),
            Arc::clone(&self.store),
            CacheBudget::unlimited(),
        )
        .unwrap()
    }

    /// `Range` headers of the media requests received so far.
    async fn ranges(&self) -> Vec<String> {
        self.server
            .received_requests()
            .await
            .unwrap()
            .iter()
            .filter(|r| r.url.query().is_some_and(|q| q.contains("alt=media")))
            .map(|r| r.headers.get("range").unwrap().to_str().unwrap().to_owned())
            .collect()
    }
}

fn big(tag: &str) -> FileRef {
    FileRef {
        drive_id: "big".into(),
        size: SIZE,
        tag: tag.into(),
    }
}

fn range_header(first_chunk: u64, last_chunk: u64) -> String {
    let end = ((last_chunk + 1) * CHUNK_SIZE).min(SIZE) - 1;
    format!("bytes={}-{end}", first_chunk * CHUNK_SIZE)
}

#[tokio::test]
async fn a_read_downloads_only_its_chunk() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    let offset = CHUNK_SIZE + 1000;

    let bytes = cache.read(&big("md5:a"), offset, 100).await.unwrap();
    assert_eq!(bytes, fx.data[offset as usize..offset as usize + 100]);
    assert_eq!(fx.ranges().await, [range_header(1, 1)]);
    assert_eq!(cache.cached_chunks(&big("md5:a")).unwrap(), (1, 3));

    // The cache file is sparse: only the downloaded chunk takes disk space.
    let meta = std::fs::metadata(fx.dir.path().join("content/big")).unwrap();
    assert_eq!(meta.len(), SIZE);
    assert!(
        meta.blocks() * 512 <= CHUNK_SIZE + 64 * 1024,
        "{} bytes allocated",
        meta.blocks() * 512
    );

    // Same chunk again: served from disk.
    let again = cache
        .read_cached(&big("md5:a"), offset + 10, 50)
        .unwrap()
        .unwrap();
    assert_eq!(again, fx.data[offset as usize + 10..offset as usize + 60]);
    assert_eq!(fx.ranges().await.len(), 1);
}

#[tokio::test]
async fn a_read_across_chunks_is_one_request_and_eof_is_clamped() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    let offset = 2 * CHUNK_SIZE - 10;
    let bytes = cache.read(&big("md5:a"), offset, 1000).await.unwrap();
    assert_eq!(bytes, fx.data[offset as usize..]);
    assert_eq!(bytes.len(), 133);
    assert_eq!(fx.ranges().await, [range_header(1, 2)]);
    assert!(
        cache
            .read(&big("md5:a"), SIZE, 10)
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test]
async fn concurrent_reads_of_one_chunk_share_the_download() {
    let fx = Fixture::new(Duration::from_millis(200)).await;
    let cache = fx.content_store();
    // Gaps between the reads: back-to-back ones that happen to run in order are a sequential
    // scan, and the readahead would rightly download the next chunks too.
    const STRIDE: usize = 8192;
    let reads: Vec<_> = (0..8)
        .map(|i| {
            let cache = cache.clone();
            tokio::spawn(async move { cache.read(&big("md5:a"), i * STRIDE as u64, 4096).await })
        })
        .collect();
    for (i, read) in reads.into_iter().enumerate() {
        let bytes = read.await.unwrap().unwrap();
        assert_eq!(bytes, fx.data[i * STRIDE..i * STRIDE + 4096]);
    }
    assert_eq!(fx.ranges().await, [range_header(0, 0)]);
}

#[tokio::test]
async fn sequential_reads_prefetch_without_downloading_twice() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    cache.read(&big("md5:a"), 0, 128 * 1024).await.unwrap();
    cache
        .read(&big("md5:a"), 128 * 1024, 128 * 1024)
        .await
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    while cache.cached_chunks(&big("md5:a")).unwrap().0 < 3 {
        assert!(Instant::now() < deadline, "readahead did not finish");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let all = cache.read(&big("md5:a"), 0, SIZE as u32).await.unwrap();
    assert_eq!(all, *fx.data);
    assert_eq!(fx.ranges().await, [range_header(0, 0), range_header(1, 2)]);
}

#[tokio::test]
async fn the_cache_survives_a_restart_and_a_new_tag_invalidates_it() {
    let fx = Fixture::new(Duration::ZERO).await;
    fx.content_store().read(&big("md5:a"), 0, 10).await.unwrap();

    let reopened = fx.content_store();
    assert!(
        reopened
            .read_cached(&big("md5:a"), 0, 10)
            .unwrap()
            .is_some()
    );
    assert_eq!(fx.ranges().await.len(), 1);

    // The file changed on Drive: the old bytes must not be served.
    let changed = fx.content_store();
    assert!(changed.read_cached(&big("md5:b"), 0, 10).unwrap().is_none());
    changed.read(&big("md5:b"), 0, 10).await.unwrap();
    assert_eq!(fx.ranges().await.len(), 2);
    assert_eq!(changed.cached_chunks(&big("md5:b")).unwrap(), (1, 3));
}

#[tokio::test]
async fn an_open_file_keeps_its_content_until_released() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    cache.open(&big("md5:a")).unwrap();
    cache.read(&big("md5:a"), 0, 10).await.unwrap();
    // A relisting brought a new tag while the file is open: reads stay consistent.
    assert!(cache.read_cached(&big("md5:b"), 0, 10).unwrap().is_some());
    cache.release("big");
    assert!(cache.read_cached(&big("md5:b"), 0, 10).unwrap().is_none());
}

#[tokio::test]
async fn ensure_complete_fetches_everything_missing() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    cache.read(&big("md5:a"), CHUNK_SIZE, 1).await.unwrap();
    cache.ensure_complete(&big("md5:a")).await.unwrap();
    assert_eq!(cache.cached_chunks(&big("md5:a")).unwrap(), (3, 3));
    assert_eq!(
        fx.ranges().await,
        [range_header(1, 1), range_header(0, 0), range_header(2, 2)]
    );
}

#[tokio::test]
async fn invalid_ids_never_become_paths() {
    let fx = Fixture::new(Duration::ZERO).await;
    let cache = fx.content_store();
    let evil = FileRef {
        drive_id: "../../etc".into(),
        size: 10,
        tag: "t".into(),
    };
    assert!(cache.read(&evil, 0, 1).await.is_err());
}

#[tokio::test]
async fn lister_lists_my_drive_by_its_real_id_once() {
    let fx = Fixture::new(Duration::ZERO).await;
    Mock::given(path("/drive/v3/files/root"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"id": "0AROOT", "name": "My Drive", "mimeType": "application/vnd.google-apps.folder"}),
        ))
        .expect(1)
        .mount(&fx.server)
        .await;
    Mock::given(path("/drive/v3/files"))
        .and(query_param("q", "'0AROOT' in parents and trashed = false"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({"files": [
            {"id": "d1", "name": "Docs", "mimeType": "application/vnd.google-apps.folder"},
            {"id": "f1", "name": "a/b.pdf", "mimeType": "application/pdf", "size": "5"}
        ]})))
        .expect(1)
        .mount(&fx.server)
        .await;

    let lister = Lister::new(fx.drive.clone(), Arc::clone(&fx.store), DocsMode::Shortcut);
    lister.resolve_my_drive().await.unwrap();
    lister.ensure_listed(MY_DRIVE_INODE).await.unwrap();
    // Fresh: no second listing.
    lister.ensure_listed(MY_DRIVE_INODE).await.unwrap();

    let names: Vec<_> = fx
        .store
        .children(MY_DRIVE_INODE)
        .unwrap()
        .into_iter()
        .map(|n| n.name)
        .collect();
    assert_eq!(names, ["Docs", "a\u{2215}b.pdf"]);
}
