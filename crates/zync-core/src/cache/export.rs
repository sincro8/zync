//! Exported Google Docs (`docs_mode = "export"`): `export/<id>` plus `export/<id>.tag` with
//! the content tag it was exported at. Exports are small (Drive caps them at 10 MB) and do
//! not count against the cache limit.

use std::collections::HashMap;
use std::fs::File as StdFile;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use super::{CacheError, check_id, io_err, lock};
use crate::config::{create_private_dir, write_private};
use crate::docs::export_mime;
use crate::drive::DriveClient;

pub struct ExportStore {
    dir: PathBuf,
    drive: DriveClient,
    /// One export per document at a time.
    locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl ExportStore {
    pub fn new(dir: &Path, drive: DriveClient) -> Result<Self, CacheError> {
        create_private_dir(dir).map_err(io_err(dir))?;
        Ok(Self {
            dir: dir.to_owned(),
            drive,
            locks: Mutex::new(HashMap::new()),
        })
    }

    fn paths(&self, id: &str) -> Result<(PathBuf, PathBuf), CacheError> {
        check_id(id)?;
        Ok((self.dir.join(id), self.dir.join(format!("{id}.tag"))))
    }

    /// The exported file, if it was made from the current version (`tag`).
    pub fn cached(&self, id: &str, tag: &str) -> Option<PathBuf> {
        let (data, tag_path) = self.paths(id).ok()?;
        let saved = std::fs::read_to_string(tag_path).ok()?;
        (saved == tag && data.is_file()).then_some(data)
    }

    /// Exports the document unless the current version is already on disk.
    pub async fn ensure(
        &self,
        id: &str,
        mime_type: &str,
        tag: &str,
    ) -> Result<PathBuf, CacheError> {
        let export_lock = Arc::clone(lock(&self.locks).entry(id.to_owned()).or_default());
        let _guard = export_lock.lock().await;
        if let Some(path) = self.cached(id, tag) {
            return Ok(path);
        }
        let Some(target) = export_mime(mime_type) else {
            return Err(CacheError::InvalidId(id.to_owned()));
        };
        let (data, tag_path) = self.paths(id)?;
        let bytes = self.drive.export(id, target).await?;
        write_private(&data, &bytes).map_err(io_err(&data))?;
        write_private(&tag_path, tag.as_bytes()).map_err(io_err(&tag_path))?;
        tracing::debug!(bytes = bytes.len(), "document exported");
        Ok(data)
    }

    /// Forgets the export of a document that changed.
    pub fn invalidate(&self, id: &str) {
        if let Ok((data, tag_path)) = self.paths(id) {
            let _ = std::fs::remove_file(tag_path);
            let _ = std::fs::remove_file(data);
        }
    }
}

/// `len` bytes of a local file at `offset` (shorter at the end of the file).
pub fn read_file_range(path: &Path, offset: u64, len: u32) -> Result<Vec<u8>, CacheError> {
    let file = StdFile::open(path).map_err(io_err(path))?;
    let size = file.metadata().map_err(io_err(path))?.len();
    let end = offset.saturating_add(u64::from(len)).min(size);
    if offset >= end {
        return Ok(Vec::new());
    }
    let mut buffer = vec![0; usize::try_from(end - offset).unwrap_or(0)];
    match file.read_exact_at(&mut buffer, offset) {
        Ok(()) => Ok(buffer),
        Err(err) if err.kind() == io::ErrorKind::UnexpectedEof => Ok(Vec::new()),
        Err(source) => Err(io_err(path)(source)),
    }
}
