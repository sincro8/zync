//! `DriveClient`: typed calls with explicit `fields`, retries with backoff and rate limiting.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::header::{HeaderMap, HeaderName, RANGE, RETRY_AFTER};
use reqwest::{Method, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use super::error::{ApiError, Disposition, disposition};
use super::types::SharedDriveList;
use super::{About, ChangeList, DriveError, File, FileList, Limiter, METADATA_RATE, SharedDrive};
use crate::auth::{AuthProvider, Secret};
use crate::retry::RetryPolicy;

pub const DRIVE_API_BASE: &str = "https://www.googleapis.com/drive/v3/";
/// Resumable uploads go here (`docs/07-drive-api.md`).
pub const DRIVE_UPLOAD_BASE: &str = "https://www.googleapis.com/upload/drive/v3/";
/// Bytes per resumable upload request; a multiple of 256 KiB.
pub const UPLOAD_CHUNK_SIZE: u64 = 8 * 1024 * 1024;

pub const FILE_FIELDS: &str = "id,name,mimeType,size,modifiedTime,createdTime,md5Checksum,\
version,parents,trashed,driveId,shortcutDetails(targetId,targetMimeType),\
capabilities(canEdit,canDownload,canAddChildren),webViewLink";

pub const ABOUT_FIELDS: &str = "user(emailAddress,displayName,photoLink),\
storageQuota(limit,usage,usageInDrive,usageInDriveTrash)";

const PAGE_SIZE: &str = "1000";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// Whole-request limit for metadata calls.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);
/// Idle limit while reading a body; downloads have no whole-request limit.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// What a call carries, which picks its HTTP client. Metadata calls go through the
/// request-rate limiter and have a whole-request limit; downloads and uploads are limited
/// by the caller with [`Limiter::download`] and [`Limiter::upload`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Metadata,
    /// File contents (`alt=media`, exports).
    Media,
    /// Requests to a resumable upload session.
    Upload,
}

/// One API request, sent (and retried) by [`DriveClient::execute`].
pub(super) struct Call<'a> {
    pub kind: Kind,
    pub method: Method,
    pub url: Url,
    pub query: &'a [(&'a str, &'a str)],
    pub range: Option<(u64, u64)>,
    pub headers: Vec<(HeaderName, String)>,
    /// JSON body.
    pub json: Option<serde_json::Value>,
    /// Raw body (upload chunks).
    pub bytes: Option<bytes::Bytes>,
    /// Statuses handed back as they are (the `308` of resumable uploads).
    pub pass: &'a [u16],
    /// Fewer attempts than the policy (a chunk is never resent blindly).
    pub max_attempts: Option<u32>,
}

impl<'a> Call<'a> {
    pub fn new(kind: Kind, method: Method, url: Url, query: &'a [(&'a str, &'a str)]) -> Self {
        Self {
            kind,
            method,
            url,
            query,
            range: None,
            headers: Vec::new(),
            json: None,
            bytes: None,
            pass: &[],
            max_attempts: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct DriveOptions {
    /// Ends with `/drive/v3/`; tests point it at a mock server.
    pub base_url: Url,
    pub retry: RetryPolicy,
    /// Metadata requests per second.
    pub metadata_rate: f64,
    /// Bytes per upload request (tests use small chunks).
    pub upload_chunk: u64,
    /// While offline, the wait for an answer to the single attempt.
    pub offline_timeout: Duration,
}

impl Default for DriveOptions {
    fn default() -> Self {
        Self {
            base_url: Url::parse(DRIVE_API_BASE).expect("constant URL"),
            retry: RetryPolicy::default(),
            metadata_rate: METADATA_RATE,
            upload_chunk: UPLOAD_CHUNK_SIZE,
            offline_timeout: OFFLINE_SEND_TIMEOUT,
        }
    }
}

/// `…/drive/v3/` → `…/upload/drive/v3/` on the same host.
fn upload_base(base: &Url) -> Url {
    if base.as_str() == DRIVE_API_BASE {
        return Url::parse(DRIVE_UPLOAD_BASE).expect("constant URL");
    }
    let mut url = base.clone();
    let path = base.path();
    let upload = match path.strip_suffix("drive/v3/") {
        Some(prefix) => format!("{prefix}upload/drive/v3/"),
        None => format!("{}/upload/", path.trim_end_matches('/')),
    };
    url.set_path(&upload);
    url
}

/// Cheap to clone; clones share the HTTP pool and the limiter.
#[derive(Clone)]
pub struct DriveClient {
    pub(super) inner: Arc<Inner>,
}

pub(super) struct Inner {
    http: reqwest::Client,
    /// HTTP/1.1 only, for file contents (`alt=media`, exports): [`Kind::Media`] calls.
    download_http: reqwest::Client,
    /// Without redirects, for [`Kind::Upload`] calls: a resumable upload answers `308`
    /// while incomplete.
    upload_http: reqwest::Client,
    auth: Arc<dyn AuthProvider>,
    base: Url,
    pub upload_base: Url,
    retry: RetryPolicy,
    pub upload_chunk: u64,
    limiter: Limiter,
    /// Set when a request gave up on a network error: while recent, requests make a single
    /// attempt so that being offline fails fast instead of stacking retries.
    offline_since: Mutex<Option<Instant>>,
    offline_timeout: Duration,
}

/// How long the client stays in single-attempt mode after giving up on the network. Any
/// answer from Drive ends it sooner; the poller keeps probing meanwhile.
const OFFLINE_WINDOW: Duration = Duration::from_secs(120);
/// Attempts for "connection refused", DNS failures and connect timeouts, which retrying
/// rarely fixes.
const CONNECT_ATTEMPTS: u32 = 2;
/// While offline, how long the single attempt waits for the response headers (a network that
/// drops packets would otherwise hold a file manager on each folder for the full timeouts).
const OFFLINE_SEND_TIMEOUT: Duration = Duration::from_secs(4);

impl DriveClient {
    pub fn new(auth: Arc<dyn AuthProvider>) -> Result<Self, DriveError> {
        Self::with_options(auth, DriveOptions::default())
    }

    pub fn with_options(
        auth: Arc<dyn AuthProvider>,
        options: DriveOptions,
    ) -> Result<Self, DriveError> {
        let builder = || {
            reqwest::Client::builder()
                .user_agent(concat!("zync/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(CONNECT_TIMEOUT)
                .read_timeout(READ_TIMEOUT)
        };
        let http = builder().build().map_err(DriveError::Network)?;
        // File contents over HTTP/1.1: parallel ranges get a connection each instead of
        // sharing one HTTP/2 connection (measured ~2x faster; ADR 0014). One idle
        // connection is kept per download slot.
        let download_http = builder()
            .http1_only()
            .pool_max_idle_per_host(super::DOWNLOAD_SLOTS)
            .build()
            .map_err(DriveError::Network)?;
        let upload_http = builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(DriveError::Network)?;
        let chunk = options.upload_chunk.max(256 * 1024) / (256 * 1024) * (256 * 1024);
        Ok(Self {
            inner: Arc::new(Inner {
                http,
                download_http,
                upload_http,
                auth,
                upload_base: upload_base(&options.base_url),
                base: options.base_url,
                retry: options.retry,
                upload_chunk: chunk,
                limiter: Limiter::new(options.metadata_rate),
                offline_since: Mutex::new(None),
                offline_timeout: options.offline_timeout,
            }),
        })
    }

    pub fn limiter(&self) -> &Limiter {
        &self.inner.limiter
    }

    /// Backoff used by the client, for callers that retry whole operations.
    pub fn retry_policy(&self) -> RetryPolicy {
        self.inner.retry
    }

    /// Whether a request recently gave up because Drive was unreachable.
    pub fn is_offline(&self) -> bool {
        let since = *self
            .inner
            .offline_since
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        since.is_some_and(|at| at.elapsed() < OFFLINE_WINDOW)
    }

    fn set_offline(&self, offline: bool) {
        let mut since = self
            .inner
            .offline_since
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        *since = offline.then(Instant::now);
    }

    /// Account e-mail, name and quota.
    pub async fn about(&self) -> Result<About, DriveError> {
        self.get_json(&["about"], &[("fields", ABOUT_FIELDS)]).await
    }

    /// The real "My Drive" folder (its id is what `parents` and changes refer to).
    pub async fn root_folder(&self) -> Result<File, DriveError> {
        self.get_file(super::MY_DRIVE_ROOT).await
    }

    /// Bytes `start..=end` of a binary file (`alt=media` with `Range`). The body is read
    /// by the caller, chunk by chunk.
    pub async fn download_range(
        &self,
        id: &str,
        start: u64,
        end: u64,
    ) -> Result<reqwest::Response, DriveError> {
        let url = self.url(&["files", id])?;
        let query = [("alt", "media"), ("supportsAllDrives", "true")];
        let mut call = Call::new(Kind::Media, Method::GET, url, &query);
        call.range = Some((start, end));
        let response = self.execute(call).await?;
        if response.status() == StatusCode::OK && start > 0 {
            return Err(DriveError::Decode(
                "the server ignored the byte range".into(),
            ));
        }
        Ok(response)
    }

    pub async fn get_file(&self, id: &str) -> Result<File, DriveError> {
        self.get_json(
            &["files", id],
            &[("fields", FILE_FIELDS), ("supportsAllDrives", "true")],
        )
        .await
    }

    /// One page of the non-trashed children of `parent_id`, oldest first.
    pub async fn list_children(
        &self,
        parent_id: &str,
        page_token: Option<&str>,
    ) -> Result<FileList, DriveError> {
        self.list(&children_query(parent_id), page_token, None)
            .await
    }

    /// Every page of [`DriveClient::list_children`].
    pub async fn list_all_children(&self, parent_id: &str) -> Result<Vec<File>, DriveError> {
        self.list_folder(parent_id, None).await
    }

    /// Every non-trashed child of a folder; inside a shared drive the listing is scoped to
    /// it (`corpora=drive`), as `docs/07-drive-api.md` asks.
    pub async fn list_folder(
        &self,
        folder_id: &str,
        shared_drive: Option<&str>,
    ) -> Result<Vec<File>, DriveError> {
        self.list_all_in(&children_query(folder_id), shared_drive)
            .await
    }

    /// Top-level items shared with the user ("Shared with me").
    pub async fn list_shared_with_me(&self) -> Result<Vec<File>, DriveError> {
        self.list_all("sharedWithMe = true and trashed = false")
            .await
    }

    /// Shared drives the user is a member of.
    pub async fn shared_drives(&self) -> Result<Vec<SharedDrive>, DriveError> {
        let mut drives = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let mut query = vec![
                ("pageSize", "100"),
                (
                    "fields",
                    "nextPageToken,drives(id,name,createdTime,capabilities(canAddChildren))",
                ),
            ];
            if let Some(token) = page_token.as_deref() {
                query.push(("pageToken", token));
            }
            let page: SharedDriveList = self.get_json(&["drives"], &query).await?;
            drives.extend(page.drives);
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(drives),
            }
        }
    }

    /// Cursor for [`DriveClient::changes`] that starts now.
    pub async fn changes_start_token(&self) -> Result<String, DriveError> {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Start {
            start_page_token: String,
        }
        let query = [("supportsAllDrives", "true"), ("fields", "startPageToken")];
        let start: Start = self
            .get_json(&["changes", "startPageToken"], &query)
            .await?;
        Ok(start.start_page_token)
    }

    /// One page of changes since `page_token`, across My Drive and shared drives.
    pub async fn changes(&self, page_token: &str) -> Result<ChangeList, DriveError> {
        let fields = format!(
            "nextPageToken,newStartPageToken,\
             changes(changeType,removed,fileId,driveId,time,file({FILE_FIELDS}))"
        );
        let query = [
            ("pageToken", page_token),
            ("pageSize", PAGE_SIZE),
            ("includeRemoved", "true"),
            ("includeItemsFromAllDrives", "true"),
            ("supportsAllDrives", "true"),
            ("restrictToMyDrive", "false"),
            ("fields", fields.as_str()),
        ];
        self.get_json(&["changes"], &query).await
    }

    /// A Google Docs file converted to `mime` (`files.export`, up to 10 MB).
    pub async fn export(&self, id: &str, mime: &str) -> Result<Vec<u8>, DriveError> {
        let url = self.url(&["files", id, "export"])?;
        let query = [("mimeType", mime)];
        let response = self
            .execute(Call::new(Kind::Media, Method::GET, url, &query))
            .await?;
        let body = response.bytes().await.map_err(DriveError::Network)?;
        Ok(body.to_vec())
    }

    /// Children of `parent_id` named exactly `name` (Drive allows duplicates), oldest first.
    pub async fn find_children_named(
        &self,
        parent_id: &str,
        name: &str,
    ) -> Result<Vec<File>, DriveError> {
        let q = format!(
            "'{}' in parents and name = '{}' and trashed = false",
            escape_query(parent_id),
            escape_query(name)
        );
        self.list_all(&q).await
    }

    async fn list_all(&self, q: &str) -> Result<Vec<File>, DriveError> {
        self.list_all_in(q, None).await
    }

    async fn list_all_in(
        &self,
        q: &str,
        shared_drive: Option<&str>,
    ) -> Result<Vec<File>, DriveError> {
        let mut files = Vec::new();
        let mut page_token: Option<String> = None;
        loop {
            let page = self.list(q, page_token.as_deref(), shared_drive).await?;
            files.extend(page.files);
            match page.next_page_token {
                Some(token) if !token.is_empty() => page_token = Some(token),
                _ => return Ok(files),
            }
        }
    }

    async fn list(
        &self,
        q: &str,
        page_token: Option<&str>,
        shared_drive: Option<&str>,
    ) -> Result<FileList, DriveError> {
        let fields = format!("nextPageToken,files({FILE_FIELDS})");
        let mut query = vec![
            ("q", q),
            ("fields", fields.as_str()),
            ("pageSize", PAGE_SIZE),
            ("orderBy", "createdTime"),
            ("supportsAllDrives", "true"),
            ("includeItemsFromAllDrives", "true"),
        ];
        if let Some(token) = page_token {
            query.push(("pageToken", token));
        }
        if let Some(drive) = shared_drive {
            query.extend([("corpora", "drive"), ("driveId", drive)]);
        }
        self.get_json(&["files"], &query).await
    }

    async fn get_json<T: DeserializeOwned>(
        &self,
        segments: &[&str],
        query: &[(&str, &str)],
    ) -> Result<T, DriveError> {
        let url = self.url(segments)?;
        let response = self
            .execute(Call::new(Kind::Metadata, Method::GET, url, query))
            .await?;
        decode(response).await
    }

    pub(super) fn url(&self, segments: &[&str]) -> Result<Url, DriveError> {
        join(&self.inner.base, segments, "base")
    }

    /// One attempt at `call`, authorized with `token`.
    fn build_request(
        &self,
        http: &reqwest::Client,
        call: &Call<'_>,
        token: &Secret,
    ) -> RequestBuilder {
        let mut request = http
            .request(call.method.clone(), call.url.clone())
            .query(call.query)
            .bearer_auth(token.expose());
        if call.kind == Kind::Metadata {
            request = request.timeout(REQUEST_TIMEOUT);
        }
        if let Some((start, end)) = call.range {
            request = request.header(RANGE, format!("bytes={start}-{end}"));
        }
        for (name, value) in &call.headers {
            request = request.header(name.clone(), value.as_str());
        }
        if let Some(json) = &call.json {
            request = request.json(json);
        }
        if let Some(bytes) = &call.bytes {
            request = request.body(bytes.clone());
        }
        request
    }

    /// Sends the request until it succeeds, fails for good or runs out of attempts.
    pub(super) async fn execute(&self, call: Call<'_>) -> Result<reqwest::Response, DriveError> {
        let inner = &self.inner;
        let http = match call.kind {
            Kind::Metadata => &inner.http,
            Kind::Media => &inner.download_http,
            Kind::Upload => &inner.upload_http,
        };
        let mut attempt = 0;
        let mut reauthorized = false;
        loop {
            attempt += 1;
            if call.kind == Kind::Metadata {
                inner.limiter.metadata().await;
            }
            let token = inner.auth.access_token().await?;
            tracing::debug!(
                method = %call.method,
                path = call.url.path(),
                attempt,
                range = ?call.range,
                "Drive API request"
            );
            let request = self.build_request(http, &call, &token);
            let offline = self.is_offline();
            let sent = if offline {
                match tokio::time::timeout(inner.offline_timeout, request.send()).await {
                    Ok(sent) => sent,
                    Err(_) => {
                        self.set_offline(true);
                        tracing::warn!("Drive API did not answer while offline; giving up");
                        return Err(DriveError::Unreachable);
                    }
                }
            } else {
                request.send().await
            };
            let mut max_attempts = if offline {
                1
            } else {
                call.max_attempts.unwrap_or(inner.retry.max_attempts)
            };
            if !matches!(sent, Err(ref err) if err.is_connect() || err.is_timeout()) {
                self.set_offline(false);
            }
            let (error, hint) = match sent {
                Ok(response) if response.status().is_success() => return Ok(response),
                Ok(response) if call.pass.contains(&response.status().as_u16()) => {
                    return Ok(response);
                }
                Ok(response) => {
                    let status = response.status().as_u16();
                    let retry_after = retry_after(response.headers());
                    let body = response.bytes().await.unwrap_or_default();
                    let api = ApiError::parse(status, &body);
                    match disposition(status, api.reason.as_deref()) {
                        Disposition::Reauthorize if !reauthorized => {
                            tracing::debug!("HTTP 401; refreshing the token once");
                            reauthorized = true;
                            inner.auth.invalidate(&token).await;
                            continue;
                        }
                        Disposition::Reauthorize => return Err(DriveError::Unauthorized),
                        Disposition::Fail => return Err(api.into_error()),
                        Disposition::Retry => (api.into_error(), retry_after),
                        Disposition::RetryLong => (api.into_error(), Some(inner.retry.max_delay)),
                    }
                }
                Err(err) if err.is_builder() => return Err(DriveError::Network(err)),
                Err(err) => {
                    if err.is_connect() {
                        max_attempts = max_attempts.min(CONNECT_ATTEMPTS);
                    }
                    (DriveError::Network(err), None)
                }
            };
            if attempt >= max_attempts {
                if error.is_network() {
                    self.set_offline(true);
                }
                tracing::warn!(attempt, %error, "Drive API request failed; giving up");
                return Err(error);
            }
            let backoff = inner.retry.delay(attempt);
            let delay = hint.map_or(backoff, |hint| hint.max(backoff).min(inner.retry.max_delay));
            tracing::warn!(attempt, delay_ms = delay.as_millis(), %error, "Drive API request failed; retrying");
            tokio::time::sleep(delay).await;
        }
    }
}

/// Reads a JSON response body.
pub(super) async fn decode<T: DeserializeOwned>(
    response: reqwest::Response,
) -> Result<T, DriveError> {
    let body = response.bytes().await.map_err(DriveError::Network)?;
    serde_json::from_slice(&body).map_err(|err| DriveError::Decode(err.to_string()))
}

/// `Retry-After` in seconds (the HTTP-date form is not used by Google).
fn retry_after(headers: &HeaderMap) -> Option<Duration> {
    let value = headers.get(RETRY_AFTER)?.to_str().ok()?;
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// `base` with `segments` appended; `what` names the URL in the error.
pub(super) fn join(base: &Url, segments: &[&str], what: &str) -> Result<Url, DriveError> {
    let mut url = base.clone();
    url.path_segments_mut()
        .map_err(|()| DriveError::Decode(format!("the {what} URL cannot take a path")))?
        .pop_if_empty()
        .extend(segments);
    Ok(url)
}

/// `q` for the non-trashed children of a folder.
fn children_query(id: &str) -> String {
    format!("'{}' in parents and trashed = false", escape_query(id))
}

/// Escapes a value for a single-quoted string in a `q` query.
fn escape_query(value: &str) -> String {
    value.replace('\\', "\\\\").replace('\'', "\\'")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upload_base_follows_the_api_base() {
        let real = Url::parse(DRIVE_API_BASE).unwrap();
        assert_eq!(upload_base(&real).as_str(), DRIVE_UPLOAD_BASE);
        let mock = Url::parse("http://127.0.0.1:9/drive/v3/").unwrap();
        assert_eq!(
            upload_base(&mock).as_str(),
            "http://127.0.0.1:9/upload/drive/v3/"
        );
    }

    #[test]
    fn escapes_quotes_and_backslashes() {
        assert_eq!(escape_query("O'Brien"), "O\\'Brien");
        assert_eq!(escape_query("a\\b"), "a\\\\b");
        assert_eq!(escape_query("plain"), "plain");
    }

    #[test]
    fn parses_retry_after_seconds() {
        let mut headers = HeaderMap::new();
        assert_eq!(retry_after(&headers), None);
        headers.insert(RETRY_AFTER, "3".parse().unwrap());
        assert_eq!(retry_after(&headers), Some(Duration::from_secs(3)));
        headers.insert(
            RETRY_AFTER,
            "Wed, 21 Oct 2015 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after(&headers), None);
    }
}
