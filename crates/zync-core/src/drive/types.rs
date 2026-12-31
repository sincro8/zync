//! API resources, limited to the fields Zync asks for.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Deserializer};

use super::mime;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub user: User,
    pub storage_quota: StorageQuota,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub email_address: String,
    pub display_name: Option<String>,
    pub photo_link: Option<String>,
}

/// Bytes. `limit` is absent on unlimited plans.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageQuota {
    #[serde(default, deserialize_with = "int64")]
    pub limit: Option<u64>,
    #[serde(default, deserialize_with = "int64")]
    pub usage: Option<u64>,
    #[serde(default, deserialize_with = "int64")]
    pub usage_in_drive: Option<u64>,
    #[serde(default, deserialize_with = "int64")]
    pub usage_in_drive_trash: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub id: String,
    pub name: String,
    pub mime_type: String,
    /// Absent for Google Docs and folders.
    #[serde(default, deserialize_with = "int64")]
    pub size: Option<u64>,
    pub modified_time: Option<DateTime<Utc>>,
    pub created_time: Option<DateTime<Utc>>,
    pub md5_checksum: Option<String>,
    #[serde(default, deserialize_with = "int64")]
    pub version: Option<u64>,
    #[serde(default)]
    pub parents: Vec<String>,
    #[serde(default)]
    pub trashed: bool,
    pub drive_id: Option<String>,
    pub shortcut_details: Option<ShortcutDetails>,
    pub capabilities: Option<Capabilities>,
    pub web_view_link: Option<String>,
}

impl File {
    pub fn is_folder(&self) -> bool {
        self.mime_type == mime::FOLDER
    }

    pub fn is_shortcut(&self) -> bool {
        self.mime_type == mime::SHORTCUT
    }

    pub fn is_google_doc(&self) -> bool {
        mime::is_google_doc(&self.mime_type)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ShortcutDetails {
    pub target_id: String,
    pub target_mime_type: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    #[serde(default)]
    pub can_edit: bool,
    #[serde(default)]
    pub can_download: bool,
    /// Folders only.
    pub can_add_children: Option<bool>,
}

/// A shared drive (`drives.list`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedDrive {
    pub id: String,
    pub name: String,
    pub created_time: Option<DateTime<Utc>>,
    pub capabilities: Option<Capabilities>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SharedDriveList {
    #[serde(default)]
    pub drives: Vec<SharedDrive>,
    pub next_page_token: Option<String>,
}

/// One entry of `changes.list`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Change {
    /// `file` or `drive` (a shared drive itself changed).
    pub change_type: Option<String>,
    /// Deleted for good, or access lost.
    #[serde(default)]
    pub removed: bool,
    pub file_id: Option<String>,
    pub drive_id: Option<String>,
    pub file: Option<File>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeList {
    #[serde(default)]
    pub changes: Vec<Change>,
    pub next_page_token: Option<String>,
    /// Only on the last page: where the next poll starts.
    pub new_start_page_token: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FileList {
    #[serde(default)]
    pub files: Vec<File>,
    pub next_page_token: Option<String>,
}

/// The API encodes int64 values as JSON strings (`"size": "1024"`); numbers are accepted too.
fn int64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<u64>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Raw {
        Text(String),
        Number(u64),
    }
    match Option::<Raw>::deserialize(deserializer)? {
        None => Ok(None),
        Some(Raw::Number(value)) => Ok(Some(value)),
        Some(Raw::Text(text)) => text.parse().map(Some).map_err(serde::de::Error::custom),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_file_with_string_integers() {
        let file: File = serde_json::from_str(
            r#"{"id":"f1","name":"a.pdf","mimeType":"application/pdf","size":"2048",
                "version":"7","modifiedTime":"2026-11-06T09:12:00.000Z","parents":["root"],
                "capabilities":{"canEdit":true,"canDownload":true}}"#,
        )
        .unwrap();
        assert_eq!(file.size, Some(2048));
        assert_eq!(file.version, Some(7));
        assert_eq!(
            file.modified_time.unwrap().to_rfc3339(),
            "2026-11-06T09:12:00+00:00"
        );
        assert!(file.capabilities.unwrap().can_edit);
        assert!(!file.is_folder() && !file.is_google_doc());
    }

    #[test]
    fn google_doc_has_no_size() {
        let file: File = serde_json::from_str(
            r#"{"id":"d1","name":"Plano","mimeType":"application/vnd.google-apps.document"}"#,
        )
        .unwrap();
        assert_eq!(file.size, None);
        assert!(file.is_google_doc());
        assert!(file.parents.is_empty());
    }

    #[test]
    fn rejects_bad_integer() {
        let result = serde_json::from_str::<File>(
            r#"{"id":"x","name":"x","mimeType":"text/plain","size":"many"}"#,
        );
        assert!(result.is_err());
    }
}
