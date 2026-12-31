//! Writing to Drive: resumable uploads, folders, metadata, trash and delete
//! (`docs/07-drive-api.md`, "Resumable upload").

use chrono::{DateTime, SecondsFormat, Utc};
use reqwest::Method;
use reqwest::header::{CONTENT_RANGE, HeaderName, LOCATION};
use serde_json::{Map, Value, json};
use url::Url;

use super::client::{Call, Kind, decode, join};
use super::{DriveClient, DriveError, FILE_FIELDS, File, mime};

const UPLOAD_CONTENT_LENGTH: HeaderName = HeaderName::from_static("x-upload-content-length");
/// "Resume Incomplete".
const RESUME_INCOMPLETE: u16 = 308;

/// Where a resumable upload stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadProgress {
    /// Drive has the bytes before `next`.
    Incomplete {
        next: u64,
    },
    Done(Box<File>),
}

/// A file to be created by an upload.
#[derive(Debug, Clone, Copy)]
pub struct NewFile<'a> {
    pub name: &'a str,
    pub parent: &'a str,
    pub modified: Option<DateTime<Utc>>,
}

/// A metadata change: rename, move, `modifiedTime`, trash or restore.
#[derive(Debug, Clone, Copy, Default)]
pub struct FilePatch<'a> {
    pub name: Option<&'a str>,
    pub modified: Option<DateTime<Utc>>,
    pub trashed: Option<bool>,
    pub add_parent: Option<&'a str>,
    pub remove_parent: Option<&'a str>,
}

fn rfc3339(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Whether trying again later may succeed.
pub fn is_transient(err: &DriveError) -> bool {
    match err {
        DriveError::Api { status, .. } => *status == 429 || *status == 403 || *status >= 500,
        other => other.is_network(),
    }
}

impl DriveClient {
    /// Bytes per upload request.
    pub fn upload_chunk_size(&self) -> u64 {
        self.inner.upload_chunk
    }

    /// Opens a resumable session that creates a file of `size` bytes. Returns its URI.
    pub async fn start_create_upload(
        &self,
        file: &NewFile<'_>,
        size: u64,
    ) -> Result<String, DriveError> {
        let mut metadata = Map::new();
        metadata.insert("name".into(), json!(file.name));
        metadata.insert("parents".into(), json!([file.parent]));
        if let Some(modified) = file.modified {
            metadata.insert("modifiedTime".into(), json!(rfc3339(modified)));
        }
        let url = self.upload_url(&["files"])?;
        self.start_upload(Method::POST, url, Value::Object(metadata), size)
            .await
    }

    /// Opens a resumable session that uploads a new version of `id`.
    pub async fn start_update_upload(
        &self,
        id: &str,
        modified: Option<DateTime<Utc>>,
        size: u64,
    ) -> Result<String, DriveError> {
        let mut metadata = Map::new();
        if let Some(modified) = modified {
            metadata.insert("modifiedTime".into(), json!(rfc3339(modified)));
        }
        let url = self.upload_url(&["files", id])?;
        self.start_upload(Method::PATCH, url, Value::Object(metadata), size)
            .await
    }

    async fn start_upload(
        &self,
        method: Method,
        url: Url,
        metadata: Value,
        size: u64,
    ) -> Result<String, DriveError> {
        let query = [
            ("uploadType", "resumable"),
            ("supportsAllDrives", "true"),
            ("fields", FILE_FIELDS),
        ];
        let mut call = Call::new(Kind::Metadata, method, url, &query);
        call.headers.push((UPLOAD_CONTENT_LENGTH, size.to_string()));
        call.json = Some(metadata);
        let response = self.execute(call).await?;
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| DriveError::Decode("the upload session has no Location".into()))?;
        Ok(location.to_owned())
    }

    /// Sends `data`, the bytes at `offset` of a `total`-byte upload. One request: after a
    /// failure, ask [`DriveClient::upload_status`] where to go on.
    pub async fn upload_chunk(
        &self,
        session: &str,
        offset: u64,
        data: bytes::Bytes,
        total: u64,
    ) -> Result<UploadProgress, DriveError> {
        let range = if data.is_empty() {
            format!("bytes */{total}")
        } else {
            let end = offset + data.len() as u64 - 1;
            format!("bytes {offset}-{end}/{total}")
        };
        self.session_request(session, range, data).await
    }

    /// How much of the upload Drive has (after a failure or a restart).
    pub async fn upload_status(
        &self,
        session: &str,
        total: u64,
    ) -> Result<UploadProgress, DriveError> {
        self.session_request(session, format!("bytes */{total}"), bytes::Bytes::new())
            .await
    }

    async fn session_request(
        &self,
        session: &str,
        content_range: String,
        data: bytes::Bytes,
    ) -> Result<UploadProgress, DriveError> {
        let url = Url::parse(session)
            .map_err(|err| DriveError::Decode(format!("bad upload session URI: {err}")))?;
        let mut call = Call::new(Kind::Upload, Method::PUT, url, &[]);
        call.headers.push((CONTENT_RANGE, content_range));
        call.bytes = Some(data);
        call.pass = &[RESUME_INCOMPLETE];
        call.max_attempts = Some(1);
        let response = self.execute(call).await.map_err(|err| match err {
            DriveError::NotFound | DriveError::Api { status: 410, .. } => {
                DriveError::UploadSessionExpired
            }
            err => err,
        })?;
        if response.status().as_u16() == RESUME_INCOMPLETE {
            // `Range: bytes=0-<last>`; absent when Drive has nothing yet.
            let next = response
                .headers()
                .get(reqwest::header::RANGE)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.rsplit('-').next())
                .and_then(|last| last.trim().parse::<u64>().ok())
                .map_or(0, |last| last + 1);
            return Ok(UploadProgress::Incomplete { next });
        }
        let file: File = decode(response).await?;
        Ok(UploadProgress::Done(Box::new(file)))
    }

    /// Creates a folder. A single attempt: retrying a create blindly could make two.
    pub async fn create_folder(&self, name: &str, parent: &str) -> Result<File, DriveError> {
        let url = self.url(&["files"])?;
        let query = [("supportsAllDrives", "true"), ("fields", FILE_FIELDS)];
        let mut call = Call::new(Kind::Metadata, Method::POST, url, &query);
        call.json = Some(json!({"name": name, "mimeType": mime::FOLDER, "parents": [parent]}));
        call.max_attempts = Some(1);
        decode(self.execute(call).await?).await
    }

    /// Renames, moves, sets `modifiedTime`, trashes or restores (`files.update`).
    pub async fn update_metadata(
        &self,
        id: &str,
        patch: &FilePatch<'_>,
    ) -> Result<File, DriveError> {
        let url = self.url(&["files", id])?;
        let mut query = vec![("supportsAllDrives", "true"), ("fields", FILE_FIELDS)];
        if let Some(parent) = patch.add_parent {
            query.push(("addParents", parent));
        }
        if let Some(parent) = patch.remove_parent {
            query.push(("removeParents", parent));
        }
        let mut body = Map::new();
        if let Some(name) = patch.name {
            body.insert("name".into(), json!(name));
        }
        if let Some(modified) = patch.modified {
            body.insert("modifiedTime".into(), json!(rfc3339(modified)));
        }
        if let Some(trashed) = patch.trashed {
            body.insert("trashed".into(), json!(trashed));
        }
        let mut call = Call::new(Kind::Metadata, Method::PATCH, url, &query);
        call.json = Some(Value::Object(body));
        decode(self.execute(call).await?).await
    }

    /// Moves to Drive's trash. An item already gone counts as done.
    pub async fn trash(&self, id: &str) -> Result<(), DriveError> {
        let patch = FilePatch {
            trashed: Some(true),
            ..FilePatch::default()
        };
        match self.update_metadata(id, &patch).await {
            Ok(_) | Err(DriveError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }

    /// Deletes for good (`delete_mode = "permanent"`). An item already gone counts as done.
    pub async fn delete_file(&self, id: &str) -> Result<(), DriveError> {
        let url = self.url(&["files", id])?;
        let query = [("supportsAllDrives", "true")];
        match self
            .execute(Call::new(Kind::Metadata, Method::DELETE, url, &query))
            .await
        {
            Ok(_) | Err(DriveError::NotFound) => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn upload_url(&self, segments: &[&str]) -> Result<Url, DriveError> {
        join(&self.inner.upload_base, segments, "upload")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::AuthError;

    #[test]
    fn a_token_refresh_that_cannot_reach_google_is_transient() {
        // Offline, the refresh fails before the request is even sent; retrying soon works
        // once the network is back, and it must not be reported as an expired sign-in.
        let offline = DriveError::Auth(AuthError::Http("connection refused".into()));
        assert!(is_transient(&offline));
        assert!(is_transient(&DriveError::Unreachable));
    }

    #[test]
    fn a_rejected_sign_in_is_not_transient() {
        assert!(!is_transient(&DriveError::Unauthorized));
        assert!(!is_transient(&DriveError::NotFound));
        assert!(!is_transient(&DriveError::QuotaExceeded));
    }
}
