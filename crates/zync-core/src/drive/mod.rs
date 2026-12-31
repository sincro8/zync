//! Google Drive API v3 client (`docs/07-drive-api.md`).

mod client;
mod error;
mod limiter;
mod types;
mod upload;

pub use client::{
    ABOUT_FIELDS, DRIVE_API_BASE, DRIVE_UPLOAD_BASE, DriveClient, DriveOptions, FILE_FIELDS,
    UPLOAD_CHUNK_SIZE,
};
pub use error::DriveError;
pub use limiter::{DOWNLOAD_SLOTS, Limiter, METADATA_RATE, TokenBucket, UPLOAD_SLOTS};
pub use types::{
    About, Capabilities, Change, ChangeList, File, FileList, SharedDrive, ShortcutDetails,
    StorageQuota, User,
};
pub use upload::{FilePatch, NewFile, UploadProgress, is_transient};

/// Id alias of the "My Drive" root folder.
pub const MY_DRIVE_ROOT: &str = "root";

pub mod mime {
    pub const FOLDER: &str = "application/vnd.google-apps.folder";
    pub const SHORTCUT: &str = "application/vnd.google-apps.shortcut";
    pub const DOCUMENT: &str = "application/vnd.google-apps.document";
    pub const SPREADSHEET: &str = "application/vnd.google-apps.spreadsheet";
    pub const PRESENTATION: &str = "application/vnd.google-apps.presentation";
    pub const DRAWING: &str = "application/vnd.google-apps.drawing";
    pub const FORM: &str = "application/vnd.google-apps.form";

    const GOOGLE_APPS_PREFIX: &str = "application/vnd.google-apps.";

    /// Native Google files (Docs, Sheets…), which have no binary content to download.
    pub fn is_google_doc(mime: &str) -> bool {
        mime.starts_with(GOOGLE_APPS_PREFIX) && mime != FOLDER && mime != SHORTCUT
    }
}
