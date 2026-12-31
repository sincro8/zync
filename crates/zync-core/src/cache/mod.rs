//! Content cache: one sparse file per Drive file, filled in 4 MiB chunks on demand
//! (`docs/02-arquitetura.md`, "Cache de conteúdo").
//!
//! - Missing chunks are fetched with HTTP `Range`, contiguous ones in a single request.
//! - Two reads of the same chunk start one download: the second waits for the first.
//! - Sequential reads prefetch the next chunks in the background.
//! - The chunk bitmap lives in `cache_entries`, so the cache survives restarts.
//! - One [`CacheBudget`] is shared by every account: before a download, the least recently
//!   used files are evicted until it fits. Open files and pinned (offline) files are never
//!   evicted, and pinned files do not count against the limit.

mod bitmap;
mod export;
pub mod staging;

use std::collections::HashMap;
use std::fs::{File as StdFile, OpenOptions};
use std::io;
use std::ops::RangeInclusive;
use std::os::unix::fs::{FileExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

use tokio::runtime::Handle;
use tokio::sync::watch;

pub use bitmap::Bitmap;
pub use export::{ExportStore, read_file_range};
pub use staging::Staging;

use crate::config::create_private_dir;
use crate::drive::{DriveClient, DriveError};
use crate::store::{CacheEntry, Node, NodeKind, Store, StoreError};
use crate::time::now_ms;

pub const CHUNK_SIZE: u64 = 4 * 1024 * 1024;
/// Upper bound of one coalesced request, in chunks (32 MiB).
const MAX_RUN_CHUNKS: u64 = 8;
/// Readahead after a sequential read, in chunks: it starts small and doubles on each
/// sequential read up to the maximum, so a scan of a big file keeps several requests going
/// while a program that reads a header does not pull megabytes (ADR 0014).
const READAHEAD_MIN: u64 = 2;
const READAHEAD_MAX: u64 = 32;
/// Chunks per prefetch request: each run is its own request, downloaded in parallel. Drive
/// takes ~1 s to start every response, so a few large requests in flight beat many small
/// ones in sequence.
const PREFETCH_RUN: u64 = 4;
/// Attempts to finish a range whose body broke off midway.
const BODY_ATTEMPTS: u32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    #[error("cache I/O error at {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error(transparent)]
    Drive(#[from] DriveError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error("invalid Drive id {0:?}")]
    InvalidId(String),
    #[error("the download ended before the requested range")]
    ShortBody,
}

/// The remote file a read refers to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileRef {
    /// Id of the bytes on Drive (a shortcut's target).
    pub drive_id: String,
    pub size: u64,
    /// [`Node::content_tag`]: a different tag invalidates the cached bytes.
    pub tag: String,
}

impl FileRef {
    /// Only binary files (and shortcuts to them) have downloadable content.
    pub fn of(node: &Node) -> Option<Self> {
        match (node.remote_id(), node.kind) {
            (Some(drive_id), NodeKind::File) => Some(Self {
                drive_id: drive_id.to_owned(),
                size: node.size,
                tag: node.content_tag(),
            }),
            _ => None,
        }
    }

    fn chunks(&self) -> u64 {
        self.size.div_ceil(CHUNK_SIZE)
    }

    /// Exclusive end of chunk `index`.
    fn chunk_end(&self, index: u64) -> u64 {
        ((index + 1) * CHUNK_SIZE).min(self.size)
    }
}

/// Bytes of `file` present on disk according to `bits`.
fn cached_bytes(file: &FileRef, bits: &Bitmap) -> u64 {
    (0..bits.len())
        .filter(|&chunk| bits.get(chunk))
        .map(|chunk| file.chunk_end(chunk) - chunk * CHUNK_SIZE)
        .sum()
}

/// Cache size limit shared by every account of the daemon (`cache_limit_gib`).
pub struct CacheBudget {
    limit: AtomicU64,
    stores: Mutex<Vec<Weak<Inner>>>,
    /// One eviction pass at a time.
    evicting: Mutex<()>,
}

impl CacheBudget {
    pub fn new(limit_bytes: u64) -> Arc<Self> {
        Arc::new(Self {
            limit: AtomicU64::new(limit_bytes),
            stores: Mutex::new(Vec::new()),
            evicting: Mutex::new(()),
        })
    }

    /// No limit (the CLI, tests).
    pub fn unlimited() -> Arc<Self> {
        Self::new(u64::MAX)
    }

    pub fn limit(&self) -> u64 {
        self.limit.load(Ordering::Relaxed)
    }

    pub fn set_limit(&self, limit_bytes: u64) {
        self.limit.store(limit_bytes, Ordering::Relaxed);
    }

    fn register(&self, inner: &Arc<Inner>) {
        let mut stores = lock(&self.stores);
        stores.retain(|store| store.strong_count() > 0);
        stores.push(Arc::downgrade(inner));
    }

    fn live(&self) -> Vec<Arc<Inner>> {
        lock(&self.stores)
            .iter()
            .filter_map(Weak::upgrade)
            .collect()
    }

    /// Bytes that count against the limit, across accounts.
    pub fn used(&self) -> Result<u64, CacheError> {
        let mut total = 0_u64;
        for inner in self.live() {
            total = total.saturating_add(inner.store.unpinned_cache_bytes()?);
        }
        Ok(total)
    }

    /// Evicts the least recently used idle, unpinned files (of any account) until `needed`
    /// more bytes fit. Returns the bytes freed; it may fall short when what is left is open
    /// or being downloaded.
    pub fn make_room(&self, needed: u64) -> Result<u64, CacheError> {
        let _pass = lock(&self.evicting);
        let limit = self.limit();
        let mut used = self.used()?;
        if used.saturating_add(needed) <= limit {
            return Ok(0);
        }
        let mut candidates = Vec::new();
        for inner in self.live() {
            for entry in inner.store.cache_entries()? {
                if !entry.pinned && entry.bytes > 0 {
                    candidates.push((
                        entry.last_used,
                        entry.bytes,
                        entry.drive_id,
                        Arc::clone(&inner),
                    ));
                }
            }
        }
        candidates.sort_by_key(|(last_used, ..)| *last_used);
        let mut freed = 0;
        for (_, bytes, drive_id, inner) in candidates {
            if used.saturating_add(needed) <= limit {
                break;
            }
            if inner.try_evict(&drive_id)? {
                used = used.saturating_sub(bytes);
                freed += bytes;
            }
        }
        if freed > 0 {
            tracing::debug!(freed, used, limit, "cache evicted");
        }
        Ok(freed)
    }
}

/// Result of [`ContentStore::clear`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ClearReport {
    pub freed: u64,
    /// Bytes kept because they belong to offline (pinned) files.
    pub pinned: u64,
}

#[derive(Clone)]
pub struct ContentStore {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    drive: DriveClient,
    store: Arc<Store>,
    budget: Arc<CacheBudget>,
    runtime: Handle,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
}

impl Inner {
    /// Removes a cached file unless it is open or being downloaded.
    fn try_evict(&self, drive_id: &str) -> Result<bool, CacheError> {
        let mut slots = lock(&self.slots);
        if !detach_idle(&mut slots, drive_id) {
            return Ok(false);
        }
        let path = self.dir.join(drive_id);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(source) => return Err(io_err(&path)(source)),
        }
        self.store.delete_cache_entry(drive_id)?;
        Ok(true)
    }
}

/// An open cache file and what is known about its chunks.
struct Slot {
    file: FileRef,
    path: PathBuf,
    data: StdFile,
    state: Mutex<SlotState>,
}

struct SlotState {
    bits: Bitmap,
    /// Offline file: never evicted, not counted against the limit.
    pinned: bool,
    /// Chunks being downloaded. Waiters subscribe; the sender is dropped when done.
    inflight: HashMap<u64, watch::Sender<()>>,
    opens: usize,
    /// End of the previous read, to spot sequential access.
    last_end: u64,
    /// Current readahead, in chunks.
    window: u64,
}

impl SlotState {
    /// Open, or some chunk is being downloaded.
    fn is_busy(&self) -> bool {
        self.opens > 0 || !self.inflight.is_empty()
    }
}

impl Slot {
    fn lock(&self) -> MutexGuard<'_, SlotState> {
        lock(&self.state)
    }
}

/// Forgets the slot of `id`, if any, unless it is busy; returns `false` (keeping it) when busy.
fn detach_idle(slots: &mut HashMap<String, Arc<Slot>>, id: &str) -> bool {
    if slots.get(id).is_some_and(|slot| slot.lock().is_busy()) {
        return false;
    }
    slots.remove(id);
    true
}

/// Removes the chunks from `inflight` when the owner finishes, fails or is cancelled.
struct InflightGuard {
    slot: Arc<Slot>,
    chunks: Vec<u64>,
}

impl Drop for InflightGuard {
    fn drop(&mut self) {
        let mut state = self.slot.lock();
        for chunk in &self.chunks {
            state.inflight.remove(chunk);
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Maps an I/O error at `path` (copied only when an error happens).
fn io_err(path: &Path) -> impl FnOnce(io::Error) -> CacheError + '_ {
    move |source| CacheError::Io {
        path: path.to_owned(),
        source,
    }
}

/// Drive ids become file names: only plain tokens are accepted, so none can escape the
/// directory (`..`, `/`).
fn check_id(id: &str) -> Result<(), CacheError> {
    if id.is_empty()
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(CacheError::InvalidId(id.to_owned()));
    }
    Ok(())
}

impl ContentStore {
    /// Must be called inside a tokio runtime (background prefetches run on it).
    pub fn new(
        dir: &Path,
        drive: DriveClient,
        store: Arc<Store>,
        budget: Arc<CacheBudget>,
    ) -> Result<Self, CacheError> {
        create_private_dir(dir).map_err(io_err(dir))?;
        let inner = Arc::new(Inner {
            dir: dir.to_owned(),
            drive,
            store,
            budget: Arc::clone(&budget),
            runtime: Handle::current(),
            slots: Mutex::new(HashMap::new()),
        });
        budget.register(&inner);
        let this = Self { inner };
        this.recount()?;
        Ok(this)
    }

    /// Fills `bytes` for entries that lack it (databases from before schema v2).
    fn recount(&self) -> Result<(), CacheError> {
        for mut entry in self.inner.store.cache_entries()? {
            let file = FileRef {
                drive_id: entry.drive_id.clone(),
                size: entry.size,
                tag: String::new(),
            };
            let Some(bits) = Bitmap::from_bytes(file.chunks(), entry.chunk_bits.clone()) else {
                continue;
            };
            let bytes = cached_bytes(&file, &bits);
            if bytes != entry.bytes {
                entry.bytes = bytes;
                self.inner.store.save_cache_entry(&entry)?;
            }
        }
        Ok(())
    }

    /// Called on `open`: keeps the cache file open until the matching [`ContentStore::release`].
    pub fn open(&self, file: &FileRef) -> Result<(), CacheError> {
        let slot = self.slot(file)?;
        slot.lock().opens += 1;
        self.inner
            .store
            .touch_cache_entry(&file.drive_id, now_ms())?;
        Ok(())
    }

    pub fn release(&self, drive_id: &str) {
        let mut slots = lock(&self.inner.slots);
        let idle = slots.get(drive_id).is_some_and(|slot| {
            let mut state = slot.lock();
            state.opens = state.opens.saturating_sub(1);
            !state.is_busy()
        });
        if idle {
            slots.remove(drive_id);
        }
    }

    /// Forgets the in-memory state of a file nobody has open (after a background download).
    pub fn close_idle(&self, drive_id: &str) {
        detach_idle(&mut lock(&self.inner.slots), drive_id);
    }

    /// Marks the file as offline: it stays on disk and stops counting against the limit.
    pub fn pin(&self, file: &FileRef) -> Result<(), CacheError> {
        let slot = self.slot(file)?;
        slot.lock().pinned = true;
        self.inner.store.set_cache_pinned(&file.drive_id, true)?;
        Ok(())
    }

    /// Drops the cached bytes of a file that changed remotely, unless it is open (an open
    /// file keeps the content it was opened with). Returns whether it was dropped.
    pub fn invalidate(&self, drive_id: &str) -> Result<bool, CacheError> {
        self.inner.try_evict(drive_id)
    }

    /// Removes every cached file that is not pinned, open or being downloaded.
    pub fn clear(&self) -> Result<ClearReport, CacheError> {
        let mut freed = 0;
        for entry in self.inner.store.cache_entries()? {
            if !entry.pinned && self.inner.try_evict(&entry.drive_id)? {
                freed += entry.bytes;
            }
        }
        Ok(ClearReport {
            freed,
            pinned: self.inner.store.pinned_cache_bytes()?,
        })
    }

    /// Serves the read from disk when every chunk is already there (no network, no await).
    pub fn read_cached(
        &self,
        file: &FileRef,
        offset: u64,
        len: u32,
    ) -> Result<Option<Vec<u8>>, CacheError> {
        let Some((start, end)) = clamp(file, offset, len) else {
            return Ok(Some(Vec::new()));
        };
        let slot = self.slot(file)?;
        let complete = {
            let state = slot.lock();
            chunk_range(start, end).all(|chunk| state.bits.get(chunk))
        };
        if !complete {
            return Ok(None);
        }
        self.after_read(&slot, start, end);
        read_at(&slot, start, end).map(Some)
    }

    /// Reads `len` bytes at `offset`, downloading the missing chunks first.
    pub async fn read(&self, file: &FileRef, offset: u64, len: u32) -> Result<Vec<u8>, CacheError> {
        let Some((start, end)) = clamp(file, offset, len) else {
            return Ok(Vec::new());
        };
        let slot = self.slot(file)?;
        self.ensure(&slot, chunk_range(start, end)).await?;
        self.after_read(&slot, start, end);
        read_at(&slot, start, end)
    }

    /// Downloads every missing chunk (pins, and writes from M4).
    pub async fn ensure_complete(&self, file: &FileRef) -> Result<(), CacheError> {
        if file.size == 0 {
            return Ok(());
        }
        let slot = self.slot(file)?;
        self.ensure(&slot, 0..=file.chunks() - 1).await
    }

    /// Path of the cached file once every chunk is on disk (with the current tag).
    pub fn complete_path(&self, file: &FileRef) -> Result<Option<PathBuf>, CacheError> {
        let slot = self.slot(file)?;
        let full = slot.lock().bits.is_full();
        Ok(full.then(|| slot.path.clone()))
    }

    /// Takes `from` (the uploaded bytes of a staging file) as the cached content of `file`,
    /// so reading it back does not download it again. Declines (returns `false`) when the
    /// file is open or being downloaded, or when `from` is on another filesystem.
    pub fn adopt(&self, file: &FileRef, from: &Path) -> Result<bool, CacheError> {
        let mut slots = lock(&self.inner.slots);
        if !detach_idle(&mut slots, &file.drive_id) {
            return Ok(false);
        }
        let path = self.cache_path(&file.drive_id)?;
        let pinned = self
            .inner
            .store
            .cache_entry(&file.drive_id)?
            .is_some_and(|entry| entry.pinned);
        match std::fs::rename(from, &path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::CrossesDevices => return Ok(false),
            Err(source) => return Err(io_err(&path)(source)),
        }
        self.persist(file, &Bitmap::full(file.chunks()), pinned)?;
        Ok(true)
    }

    /// Chunks on disk and total chunks, from the database.
    pub fn cached_chunks(&self, file: &FileRef) -> Result<(u64, u64), CacheError> {
        let cached = self
            .inner
            .store
            .cache_entry(&file.drive_id)?
            .filter(|entry| entry.tag.as_deref() == Some(file.tag.as_str()))
            .and_then(|entry| Bitmap::from_bytes(file.chunks(), entry.chunk_bits))
            .map_or(0, |bits| bits.count());
        Ok((cached, file.chunks()))
    }

    fn slot(&self, file: &FileRef) -> Result<Arc<Slot>, CacheError> {
        let mut slots = lock(&self.inner.slots);
        if let Some(slot) = slots.get(&file.drive_id) {
            // While open, a file keeps the content it was opened with (consistent reads).
            if slot.file == *file || slot.lock().is_busy() {
                return Ok(Arc::clone(slot));
            }
        }
        let slot = Arc::new(self.load_slot(file)?);
        slots.insert(file.drive_id.clone(), Arc::clone(&slot));
        Ok(slot)
    }

    /// Where the bytes of a Drive id live; ids that are not plain tokens never become paths.
    fn cache_path(&self, id: &str) -> Result<PathBuf, CacheError> {
        check_id(id)?;
        Ok(self.inner.dir.join(id))
    }

    fn load_slot(&self, file: &FileRef) -> Result<Slot, CacheError> {
        let id = &file.drive_id;
        let path = self.cache_path(id)?;
        let data = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .map_err(io_err(&path))?;
        let on_disk = data.metadata().map_err(io_err(&path))?.len();
        let entry = self.inner.store.cache_entry(id)?;
        let pinned = entry.as_ref().is_some_and(|entry| entry.pinned);
        let known = entry
            .filter(|entry| entry.size == file.size && entry.tag.as_deref() == Some(&file.tag))
            .filter(|_| on_disk == file.size)
            .and_then(|entry| Bitmap::from_bytes(file.chunks(), entry.chunk_bits));
        let bits = match known {
            Some(bits) => bits,
            None => {
                // New, changed remotely or damaged: start over with an empty sparse file.
                data.set_len(0).map_err(io_err(&path))?;
                data.set_len(file.size).map_err(io_err(&path))?;
                let bits = Bitmap::new(file.chunks());
                self.persist(file, &bits, pinned)?;
                bits
            }
        };
        Ok(Slot {
            file: file.clone(),
            path,
            data,
            state: Mutex::new(SlotState {
                bits,
                pinned,
                inflight: HashMap::new(),
                opens: 0,
                last_end: u64::MAX,
                window: READAHEAD_MIN,
            }),
        })
    }

    fn persist(&self, file: &FileRef, bits: &Bitmap, pinned: bool) -> Result<(), CacheError> {
        self.inner.store.save_cache_entry(&CacheEntry {
            drive_id: file.drive_id.clone(),
            size: file.size,
            chunk_bits: bits.as_bytes().to_vec(),
            complete: bits.is_full(),
            last_used: now_ms(),
            pinned,
            tag: Some(file.tag.clone()),
            bytes: cached_bytes(file, bits),
        })?;
        Ok(())
    }

    /// Notes the read and, when it continues the previous one, prefetches what follows:
    /// the missing chunks of the readahead window, in parallel runs of [`PREFETCH_RUN`].
    fn after_read(&self, slot: &Arc<Slot>, start: u64, end: u64) {
        let next = (end - 1) / CHUNK_SIZE + 1;
        let requests = {
            let mut state = slot.lock();
            let sequential = state.last_end == start;
            state.last_end = end;
            if !sequential {
                state.window = READAHEAD_MIN;
                return;
            }
            let last = slot
                .file
                .chunks()
                .saturating_sub(1)
                .min(next + state.window - 1);
            if next > last {
                return;
            }
            let missing: Vec<u64> = (next..=last)
                .filter(|chunk| !state.bits.get(*chunk) && !state.inflight.contains_key(chunk))
                .collect();
            if missing.is_empty() {
                return;
            }
            state.window = (state.window * 2).min(READAHEAD_MAX);
            runs(&missing, PREFETCH_RUN)
        };
        for run in requests {
            let (this, slot) = (self.clone(), Arc::clone(slot));
            self.inner.runtime.spawn(async move {
                if let Err(err) = this.ensure(&slot, run).await {
                    tracing::debug!(%err, "readahead failed");
                }
            });
        }
    }

    /// Makes sure `chunks` are on disk, downloading the ones nobody else is fetching.
    async fn ensure(
        &self,
        slot: &Arc<Slot>,
        chunks: RangeInclusive<u64>,
    ) -> Result<(), CacheError> {
        loop {
            let mut owned = Vec::new();
            let mut waits = Vec::new();
            {
                let mut state = slot.lock();
                for chunk in chunks.clone() {
                    if state.bits.get(chunk) {
                        continue;
                    }
                    match state.inflight.get(&chunk) {
                        Some(sender) => waits.push(sender.subscribe()),
                        None => {
                            let (sender, _) = watch::channel(());
                            state.inflight.insert(chunk, sender);
                            owned.push(chunk);
                        }
                    }
                }
            }
            if owned.is_empty() && waits.is_empty() {
                return Ok(());
            }
            if !owned.is_empty() {
                let _guard = InflightGuard {
                    slot: Arc::clone(slot),
                    chunks: owned.clone(),
                };
                for run in runs(&owned, MAX_RUN_CHUNKS) {
                    self.download(slot, run).await?;
                }
            }
            for mut wait in waits {
                // Resolves when the owner drops the sender (done or failed); then re-check.
                let _ = wait.changed().await;
            }
        }
    }

    /// Downloads the contiguous chunks `run` with one `Range` request (resuming if the
    /// body breaks off) and marks each chunk as soon as it is complete. Room is made in
    /// the cache budget first, unless the file is pinned.
    async fn download(&self, slot: &Slot, run: RangeInclusive<u64>) -> Result<(), CacheError> {
        let file = &slot.file;
        let start = run.start() * CHUNK_SIZE;
        let end = file.chunk_end(*run.end()); // exclusive
        if !slot.lock().pinned {
            self.inner.budget.make_room(end - start)?;
        }
        let mut pos = start;
        let mut next_chunk = *run.start();
        let mut attempt = 0;
        while pos < end {
            attempt += 1;
            let _permit = self.inner.drive.limiter().download().await;
            tracing::debug!(start = pos, end, "downloading range");
            // The request itself is retried by the Drive client; a failure here is final.
            let mut response = self
                .inner
                .drive
                .download_range(&file.drive_id, pos, end - 1)
                .await?;
            let result: Result<(), CacheError> = async {
                while pos < end {
                    let Some(bytes) = response.chunk().await.map_err(DriveError::Network)? else {
                        return Err(CacheError::ShortBody);
                    };
                    let take = usize::try_from(end - pos)
                        .unwrap_or(usize::MAX)
                        .min(bytes.len());
                    slot.data
                        .write_all_at(&bytes[..take], pos)
                        .map_err(io_err(&slot.path))?;
                    pos += take as u64;
                    let mut completed = false;
                    let mut state = slot.lock();
                    while next_chunk <= *run.end() && pos >= file.chunk_end(next_chunk) {
                        state.bits.set(next_chunk);
                        next_chunk += 1;
                        completed = true;
                    }
                    let snapshot = completed.then(|| (state.bits.clone(), state.pinned));
                    drop(state);
                    if let Some((bits, pinned)) = snapshot {
                        self.persist(file, &bits, pinned)?;
                    }
                }
                Ok(())
            }
            .await;
            match result {
                Ok(()) => {}
                // The body broke off midway: resume from where it stopped.
                Err(err @ (CacheError::ShortBody | CacheError::Drive(DriveError::Network(_))))
                    if attempt < BODY_ATTEMPTS =>
                {
                    tracing::warn!(%err, attempt, "download interrupted; resuming");
                }
                Err(err) => return Err(err),
            }
        }
        Ok(())
    }
}

/// `[start, end)` inside the file, or `None` for an empty read.
fn clamp(file: &FileRef, offset: u64, len: u32) -> Option<(u64, u64)> {
    let end = offset.saturating_add(u64::from(len)).min(file.size);
    (offset < end).then_some((offset, end))
}

fn chunk_range(start: u64, end: u64) -> RangeInclusive<u64> {
    start / CHUNK_SIZE..=(end - 1) / CHUNK_SIZE
}

/// Groups sorted chunk indexes into contiguous runs of at most `max_len` chunks (one
/// request each).
fn runs(chunks: &[u64], max_len: u64) -> Vec<RangeInclusive<u64>> {
    let mut runs: Vec<RangeInclusive<u64>> = Vec::new();
    for &chunk in chunks {
        match runs.last_mut() {
            Some(run) if *run.end() + 1 == chunk && run.end() - run.start() + 1 < max_len => {
                *run = *run.start()..=chunk;
            }
            _ => runs.push(chunk..=chunk),
        }
    }
    runs
}

fn read_at(slot: &Slot, start: u64, end: u64) -> Result<Vec<u8>, CacheError> {
    let mut buffer = vec![0; usize::try_from(end - start).unwrap_or(0)];
    slot.data
        .read_exact_at(&mut buffer, start)
        .map_err(io_err(&slot.path))?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn coalesces_contiguous_chunks_up_to_the_cap() {
        assert_eq!(
            runs(&[0, 1, 2, 5, 6, 9], MAX_RUN_CHUNKS),
            [0..=2, 5..=6, 9..=9]
        );
        let long: Vec<u64> = (0..20).collect();
        assert_eq!(runs(&long, MAX_RUN_CHUNKS), [0..=7, 8..=15, 16..=19]);
        assert!(runs(&[], MAX_RUN_CHUNKS).is_empty());
        // Prefetch splits the readahead into parallel requests.
        assert_eq!(runs(&[3, 4, 5, 6, 7, 8], PREFETCH_RUN), [3..=6, 7..=8]);
        assert_eq!(runs(&[1, 2, 5], PREFETCH_RUN), [1..=2, 5..=5]);
        assert!(runs(&[], PREFETCH_RUN).is_empty());
    }

    #[test]
    fn counts_cached_bytes_with_a_short_last_chunk() {
        let file = FileRef {
            drive_id: "x".into(),
            size: 2 * CHUNK_SIZE + 10,
            tag: "t".into(),
        };
        let mut bits = Bitmap::new(3);
        assert_eq!(cached_bytes(&file, &bits), 0);
        bits.set(0);
        bits.set(2);
        assert_eq!(cached_bytes(&file, &bits), CHUNK_SIZE + 10);
    }

    #[test]
    fn clamps_reads_to_the_file() {
        let file = FileRef {
            drive_id: "x".into(),
            size: 10,
            tag: "t".into(),
        };
        assert_eq!(clamp(&file, 0, 4), Some((0, 4)));
        assert_eq!(clamp(&file, 8, 100), Some((8, 10)));
        assert_eq!(clamp(&file, 10, 4), None);
        assert_eq!(clamp(&file, 3, 0), None);
        assert_eq!(chunk_range(0, CHUNK_SIZE), 0..=0);
        assert_eq!(chunk_range(CHUNK_SIZE - 1, CHUNK_SIZE + 1), 0..=1);
    }
}
