//! `DriveFs`: answers from the store, the cache and the staging files on the FUSE threads;
//! whatever needs the network (a folder never listed, a missing chunk, an export, the copy
//! of a file opened for writing) runs as a task on the tokio runtime and replies when done,
//! so a slow download never blocks browsing (ADR 0008).
//!
//! Writes go to the staging file of the node and Drive learns about them from the upload
//! queue (M4, ADR 0010).

use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::File as StdFile;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use fuser::{
    Errno, FileAttr, FileHandle, FileType, Filesystem, FopenFlags, Generation, INodeNo, InitFlags,
    KernelConfig, LockOwner, OpenAccMode, OpenFlags, RenameFlags, ReplyAttr, ReplyCreate,
    ReplyData, ReplyDirectory, ReplyEmpty, ReplyEntry, ReplyLseek, ReplyOpen, ReplyStatfs,
    ReplyWrite, ReplyXattr, Request, TimeOrNow, WriteFlags,
};
use tokio::runtime::Handle;
use zync_core::account::Account;
use zync_core::cache::{CacheError, FileRef, read_file_range};
use zync_core::docs::{is_exported, shortcut_json};
use zync_core::store::{MAX_NAME_BYTES, Node, NodeKind, ROOT_INODE, Zone};

use crate::errno;

/// Attribute and entry cache time in the kernel.
const TTL: Duration = Duration::from_secs(1);
const BLOCK_SIZE: u32 = 4096;
const MAX_READAHEAD: u32 = 1024 * 1024;
const MAX_WRITE: u32 = 1024 * 1024;
const QUOTA_MAX_AGE: Duration = Duration::from_secs(60);
/// Free space shown when the plan has no quota limit.
const UNLIMITED_FREE: u64 = 1 << 50;
const O_TRUNC: i32 = 0o1000;

/// Owner of every file in the mount: the user running the daemon.
#[derive(Debug, Clone, Copy)]
struct Owner {
    uid: u32,
    gid: u32,
}

#[derive(Debug, Default)]
struct Quota {
    limit: Option<u64>,
    usage: u64,
    fetched: Option<Instant>,
    refreshing: bool,
}

/// What an open file handle reads from (and writes to).
enum OpenFile {
    /// Drive content through the cache, as it was when opened.
    Remote(FileRef),
    /// The node's staging file (a new, edited or local-only file).
    Staged {
        inode: u64,
        file: StdFile,
        writer: bool,
    },
    /// Google Docs (read through the node) and unreachable shortcuts.
    Plain,
}

pub struct DriveFs {
    account: Arc<Account>,
    runtime: Handle,
    owner: Owner,
    quota: Arc<Mutex<Quota>>,
    /// Open file handles, so `read`/`release` work even if the node is gone.
    handles: Arc<Mutex<HashMap<u64, Arc<OpenFile>>>>,
    next_handle: AtomicU64,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Keeps `open` under `handle` until `release`.
fn register(
    handles: &Mutex<HashMap<u64, Arc<OpenFile>>>,
    handle: u64,
    open: OpenFile,
) -> FileHandle {
    lock(handles).insert(handle, Arc::new(open));
    FileHandle(handle)
}

impl DriveFs {
    pub fn new(account: Arc<Account>, runtime: Handle) -> Self {
        let owner = Owner {
            uid: rustix::process::getuid().as_raw(),
            gid: rustix::process::getgid().as_raw(),
        };
        let fs = Self {
            account,
            runtime,
            owner,
            quota: Arc::new(Mutex::new(Quota::default())),
            handles: Arc::new(Mutex::new(HashMap::new())),
            next_handle: AtomicU64::new(1),
        };
        fs.refresh_quota();
        fs
    }

    fn node(&self, ino: INodeNo) -> Result<Node, Errno> {
        node(&self.account, ino.0)
    }

    fn dir(&self, ino: INodeNo) -> Result<Node, Errno> {
        let node = self.node(ino)?;
        if node.kind.is_dir() {
            Ok(node)
        } else {
            Err(Errno::ENOTDIR)
        }
    }

    /// Runs `done` once the children of `dir` are in the store: inline when it was listed
    /// before (refreshed in the background if stale), otherwise on the runtime after listing
    /// it, with the errno of the listing if that fails.
    fn when_listed<F>(&self, dir: Node, done: F)
    where
        F: FnOnce(&Account, Owner, Result<&Node, Errno>) + Send + 'static,
    {
        if !self.account.lister.needs_listing(&dir) {
            self.account.lister.refresh_if_stale(&dir);
            return done(&self.account, self.owner, Ok(&dir));
        }
        let (account, owner) = (Arc::clone(&self.account), self.owner);
        self.runtime.spawn(async move {
            match account.lister.ensure_listed(dir.inode).await {
                Ok(()) => done(&account, owner, Ok(&dir)),
                Err(err) => {
                    tracing::warn!(%err, inode = dir.inode, "listing failed");
                    done(&account, owner, Err(errno::sync(&err)));
                }
            }
        });
    }

    fn handle(&self, fh: FileHandle) -> Option<Arc<OpenFile>> {
        lock(&self.handles).get(&fh.0).cloned()
    }

    fn new_handle(&self) -> u64 {
        self.next_handle.fetch_add(1, Ordering::Relaxed)
    }

    /// Fetches the quota in the background when it is missing or old.
    fn refresh_quota(&self) {
        {
            let mut quota = lock(&self.quota);
            let fresh = quota.fetched.is_some_and(|at| at.elapsed() < QUOTA_MAX_AGE);
            if fresh || quota.refreshing {
                return;
            }
            quota.refreshing = true;
        }
        let (account, quota) = (Arc::clone(&self.account), Arc::clone(&self.quota));
        self.runtime.spawn(async move {
            let about = account.drive.about().await;
            let mut quota = lock(&quota);
            quota.refreshing = false;
            match about {
                Ok(about) => {
                    quota.limit = about.storage_quota.limit;
                    quota.usage = about.storage_quota.usage.unwrap_or(0);
                    quota.fetched = Some(Instant::now());
                }
                Err(err) => tracing::warn!(%err, "could not read the storage quota"),
            }
        });
    }

    /// A Google Docs file: its `.gdoc` JSON, or the exported file.
    fn read_doc(&self, node: Node, offset: u64, size: u32, reply: ReplyData) {
        if !is_exported(&node, self.account.docs_mode) {
            let json = shortcut_json(&node, &self.account.email).unwrap_or_default();
            let bytes = json.as_bytes();
            let start = usize::try_from(offset)
                .unwrap_or(usize::MAX)
                .min(bytes.len());
            let end = start.saturating_add(size as usize).min(bytes.len());
            return reply.data(&bytes[start..end]);
        }
        let account = Arc::clone(&self.account);
        self.runtime.spawn(async move {
            let read = match export(&account, &node).await {
                Ok(path) => read_file_range(&path, offset, size),
                Err(err) => Err(err),
            };
            match read {
                Ok(bytes) => reply.data(&bytes),
                Err(err) => {
                    tracing::warn!(%err, inode = node.inode, "reading the export failed");
                    reply.error(errno::cache(&err));
                }
            }
        });
    }

    fn read_remote(&self, file: FileRef, inode: u64, offset: u64, size: u32, reply: ReplyData) {
        match self.account.content.read_cached(&file, offset, size) {
            Ok(Some(bytes)) => reply.data(&bytes),
            Ok(None) => {
                let account = Arc::clone(&self.account);
                self.runtime.spawn(async move {
                    match account.content.read(&file, offset, size).await {
                        Ok(bytes) => reply.data(&bytes),
                        Err(err) => {
                            tracing::warn!(%err, inode, "read failed");
                            reply.error(errno::cache(&err));
                        }
                    }
                });
            }
            Err(err) => {
                tracing::warn!(%err, inode, "read failed");
                reply.error(errno::cache(&err));
            }
        }
    }

    /// Opens a node for reading.
    fn open_read(&self, node: Node, reply: ReplyOpen) {
        let handle = self.new_handle();
        if let Some(file) = self.account.staged_file(&node) {
            let open = OpenFile::Staged {
                inode: node.inode,
                file,
                writer: false,
            };
            return reply.opened(register(&self.handles, handle, open), FopenFlags::empty());
        }
        if is_exported(&node, self.account.docs_mode) {
            // Exported on open. Direct I/O: the kernel would cut reads at the size it knew
            // before the export (0 the first time).
            let account = Arc::clone(&self.account);
            let handles = Arc::clone(&self.handles);
            self.runtime.spawn(async move {
                match export(&account, &node).await {
                    Ok(_) => {
                        let handle = register(&handles, handle, OpenFile::Plain);
                        reply.opened(handle, FopenFlags::FOPEN_DIRECT_IO);
                    }
                    Err(err) => {
                        tracing::warn!(%err, inode = node.inode, "export failed");
                        reply.error(errno::cache(&err));
                    }
                }
            });
            return;
        }
        let open = match FileRef::of(&node) {
            Some(file) => {
                if let Err(err) = self.account.content.open(&file) {
                    tracing::warn!(%err, inode = node.inode, "could not open the cache file");
                    return reply.error(errno::cache(&err));
                }
                OpenFile::Remote(file)
            }
            None => OpenFile::Plain,
        };
        reply.opened(register(&self.handles, handle, open), FopenFlags::empty());
    }

    /// Whether new content would go over the Drive storage limit.
    fn quota_full(&self) -> bool {
        if self.account.quota_full.load(Ordering::Relaxed) {
            return true;
        }
        let quota = lock(&self.quota);
        quota.limit.is_some_and(|limit| quota.usage >= limit)
    }
}

/// Exports the document (unless the current version is on disk) and records its size.
async fn export(account: &Account, node: &Node) -> Result<PathBuf, CacheError> {
    let id = node.remote_id().unwrap_or_default();
    let mime_type = node.mime.as_deref().unwrap_or_default();
    let path = account
        .export
        .ensure(id, mime_type, &node.content_tag())
        .await?;
    if let Ok(meta) = std::fs::metadata(&path)
        && meta.len() != node.size
    {
        account.store.set_size(node.inode, meta.len())?;
    }
    Ok(path)
}

fn node(account: &Account, inode: u64) -> Result<Node, Errno> {
    match account.store.node(inode) {
        Ok(Some(node)) => Ok(node),
        Ok(None) => Err(Errno::ENOENT),
        Err(err) => {
            tracing::warn!(%err, inode, "store lookup failed");
            Err(Errno::EIO)
        }
    }
}

fn file_type(kind: NodeKind) -> FileType {
    if kind.is_dir() {
        FileType::Directory
    } else {
        FileType::RegularFile
    }
}

fn to_time(ms: i64) -> SystemTime {
    UNIX_EPOCH + Duration::from_millis(u64::try_from(ms).unwrap_or(0))
}

fn to_ms(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, zync_core::time::millis)
}

/// Bytes a node shows: a binary file its size, a Google Docs shortcut its JSON, an export
/// the size of the last export (0 before the first one).
fn content_size(account: &Account, node: &Node) -> u64 {
    match node.kind {
        NodeKind::File => node.size,
        NodeKind::GDoc if is_exported(node, account.docs_mode) => node.size,
        NodeKind::GDoc => shortcut_json(node, &account.email).map_or(0, |json| json.len() as u64),
        _ => 0,
    }
}

/// Permission bits: what may be changed where (`default_permissions` enforces them).
fn perm(account: &Account, node: &Node) -> u16 {
    let dir = node.kind.is_dir();
    let zone = account.store.zone(node.inode).unwrap_or(Zone::ReadOnly);
    let writable = match zone {
        Zone::Root => true,
        // The desktop trash expects 0700 folders.
        Zone::Trash => return if dir { 0o700 } else { 0o600 },
        Zone::ReadOnly => false,
        Zone::Drive => node.writable && !matches!(node.kind, NodeKind::GDoc | NodeKind::Shortcut),
    };
    match (dir, writable) {
        (true, true) => 0o755,
        (true, false) => 0o555,
        (false, true) => 0o644,
        (false, false) => 0o444,
    }
}

fn attr(account: &Account, owner: Owner, node: &Node) -> FileAttr {
    let dir = node.kind.is_dir();
    let (size, mtime_ms) = account
        .staged_attr(node)
        .unwrap_or_else(|| (content_size(account, node), node.mtime_ms));
    let mtime = to_time(mtime_ms);
    FileAttr {
        ino: INodeNo(node.inode),
        size,
        blocks: size.div_ceil(512),
        atime: mtime,
        mtime,
        ctime: mtime,
        crtime: to_time(node.ctime_ms),
        kind: file_type(node.kind),
        perm: perm(account, node),
        nlink: if dir { 2 } else { 1 },
        uid: owner.uid,
        gid: owner.gid,
        rdev: 0,
        flags: 0,
        blksize: BLOCK_SIZE,
    }
}

fn reply_entry(account: &Account, owner: Owner, parent: u64, name: &str, reply: ReplyEntry) {
    match account.store.child(parent, name) {
        Ok(Some(node)) => reply.entry(&TTL, &attr(account, owner, &node), Generation(0)),
        Ok(None) => reply.error(Errno::ENOENT),
        Err(err) => {
            tracing::warn!(%err, parent, "store lookup failed");
            reply.error(Errno::EIO);
        }
    }
}

fn reply_attr(account: &Account, owner: Owner, inode: u64, reply: ReplyAttr) {
    match node(account, inode) {
        Ok(node) => reply.attr(&TTL, &attr(account, owner, &node)),
        Err(err) => reply.error(err),
    }
}

fn reply_dir(account: &Account, dir: &Node, offset: u64, mut reply: ReplyDirectory) {
    let children = match account.store.children(dir.inode) {
        Ok(children) => children,
        Err(err) => {
            tracing::warn!(%err, inode = dir.inode, "store listing failed");
            return reply.error(Errno::EIO);
        }
    };
    let parent = dir.parent.unwrap_or(ROOT_INODE);
    let entries = [
        (dir.inode, FileType::Directory, "."),
        (parent, FileType::Directory, ".."),
    ]
    .into_iter()
    .chain(
        children
            .iter()
            .map(|c| (c.inode, file_type(c.kind), c.name.as_str())),
    );
    let skip = usize::try_from(offset).unwrap_or(usize::MAX);
    for (index, (inode, kind, name)) in entries.enumerate().skip(skip) {
        // The offset of an entry is where the next readdir resumes.
        if reply.add(INodeNo(inode), index as u64 + 1, kind, name) {
            break;
        }
    }
    reply.ok();
}

fn apply_mtime(account: &Account, inode: u64, mtime_ms: Option<i64>) -> Result<(), Errno> {
    match mtime_ms {
        Some(ms) => account
            .set_mtime(inode, ms)
            .map_err(|err| errno::write(&err)),
        None => Ok(()),
    }
}

/// Applies the new mtime (if any), then replies with the attributes or the error.
fn reply_attr_after_mtime(
    account: &Account,
    owner: Owner,
    inode: u64,
    mtime_ms: Option<i64>,
    reply: ReplyAttr,
) {
    match apply_mtime(account, inode, mtime_ms) {
        Ok(()) => reply_attr(account, owner, inode, reply),
        Err(err) => reply.error(err),
    }
}

fn name_of(name: &OsStr) -> Result<&str, Errno> {
    name.to_str().ok_or(Errno::EINVAL)
}

impl Filesystem for DriveFs {
    fn init(&mut self, _req: &Request, config: &mut KernelConfig) -> io::Result<()> {
        if let Err(nearest) = config.set_max_readahead(MAX_READAHEAD) {
            let _ = config.set_max_readahead(nearest);
        }
        if let Err(nearest) = config.set_max_write(MAX_WRITE) {
            let _ = config.set_max_write(nearest);
        }
        // `O_TRUNC` reaches `open`, so overwriting a file does not download it first.
        if config
            .add_capabilities(InitFlags::FUSE_ATOMIC_O_TRUNC)
            .is_err()
        {
            tracing::debug!("the kernel does not pass O_TRUNC to open");
        }
        Ok(())
    }

    fn lookup(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEntry) {
        let Some(name) = name.to_str().map(str::to_owned) else {
            return reply.error(Errno::ENOENT);
        };
        let dir = match self.dir(parent) {
            Ok(dir) => dir,
            Err(err) => return reply.error(err),
        };
        self.when_listed(dir, move |account, owner, listed| match listed {
            Ok(dir) => reply_entry(account, owner, dir.inode, &name, reply),
            Err(err) => reply.error(err),
        });
    }

    fn getattr(&self, _req: &Request, ino: INodeNo, _fh: Option<FileHandle>, reply: ReplyAttr) {
        reply_attr(&self.account, self.owner, ino.0, reply);
    }

    fn setattr(
        &self,
        _req: &Request,
        ino: INodeNo,
        _mode: Option<u32>,
        _uid: Option<u32>,
        _gid: Option<u32>,
        size: Option<u64>,
        _atime: Option<TimeOrNow>,
        mtime: Option<TimeOrNow>,
        _ctime: Option<SystemTime>,
        fh: Option<FileHandle>,
        _crtime: Option<SystemTime>,
        _chgtime: Option<SystemTime>,
        _bkuptime: Option<SystemTime>,
        _flags: Option<fuser::BsdFileFlags>,
        reply: ReplyAttr,
    ) {
        // Mode and owner are not Drive's to keep: accepted and ignored (`cp -p`, rsync).
        let mtime_ms = mtime.map(|time| match time {
            TimeOrNow::SpecificTime(time) => to_ms(time),
            TimeOrNow::Now => to_ms(SystemTime::now()),
        });
        let Some(size) = size else {
            return reply_attr_after_mtime(&self.account, self.owner, ino.0, mtime_ms, reply);
        };
        let handle = fh.and_then(|fh| self.handle(fh));
        if let Some(OpenFile::Staged {
            file, writer: true, ..
        }) = handle.as_deref()
        {
            if let Err(err) = file.set_len(size) {
                return reply.error(errno::io(&err));
            }
            return reply_attr_after_mtime(&self.account, self.owner, ino.0, mtime_ms, reply);
        }
        let (account, owner) = (Arc::clone(&self.account), self.owner);
        self.runtime.spawn(async move {
            match account.truncate(ino.0, size).await {
                Ok(()) => reply_attr_after_mtime(&account, owner, ino.0, mtime_ms, reply),
                Err(err) => reply.error(errno::write(&err)),
            }
        });
    }

    fn mkdir(
        &self,
        req: &Request,
        parent: INodeNo,
        name: &OsStr,
        _mode: u32,
        _umask: u32,
        reply: ReplyEntry,
    ) {
        let Ok(name) = name_of(name) else {
            return reply.error(Errno::EINVAL);
        };
        match self.account.make_dir(parent.0, name, req.uid()) {
            Ok(node) => reply.entry(&TTL, &attr(&self.account, self.owner, &node), Generation(0)),
            Err(err) => reply.error(errno::write(&err)),
        }
    }

    fn unlink(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        let Ok(name) = name_of(name) else {
            return reply.error(Errno::EINVAL);
        };
        match self.account.unlink(parent.0, name) {
            Ok(()) => reply.ok(),
            Err(err) => reply.error(errno::write(&err)),
        }
    }

    fn rmdir(&self, _req: &Request, parent: INodeNo, name: &OsStr, reply: ReplyEmpty) {
        let Ok(name) = name_of(name).map(str::to_owned) else {
            return reply.error(Errno::EINVAL);
        };
        let account = Arc::clone(&self.account);
        self.runtime.spawn(async move {
            match account.rmdir(parent.0, &name).await {
                Ok(()) => reply.ok(),
                Err(err) => reply.error(errno::write(&err)),
            }
        });
    }

    fn rename(
        &self,
        _req: &Request,
        parent: INodeNo,
        name: &OsStr,
        newparent: INodeNo,
        newname: &OsStr,
        flags: RenameFlags,
        reply: ReplyEmpty,
    ) {
        if flags.contains(RenameFlags::RENAME_EXCHANGE)
            || flags.contains(RenameFlags::RENAME_WHITEOUT)
        {
            return reply.error(Errno::EINVAL);
        }
        let (name, newname) = match (name_of(name), name_of(newname)) {
            (Ok(name), Ok(newname)) => (name, newname),
            _ => return reply.error(Errno::EINVAL),
        };
        let no_replace = flags.contains(RenameFlags::RENAME_NOREPLACE);
        match self
            .account
            .rename(parent.0, name, newparent.0, newname, no_replace)
        {
            Ok(()) => reply.ok(),
            Err(err) => reply.error(errno::write(&err)),
        }
    }

    fn opendir(&self, _req: &Request, ino: INodeNo, _flags: OpenFlags, reply: ReplyOpen) {
        match self.dir(ino) {
            Ok(_) => reply.opened(FileHandle(0), FopenFlags::empty()),
            Err(err) => reply.error(err),
        }
    }

    fn readdir(
        &self,
        _req: &Request,
        ino: INodeNo,
        _fh: FileHandle,
        offset: u64,
        reply: ReplyDirectory,
    ) {
        let dir = match self.dir(ino) {
            Ok(dir) => dir,
            Err(err) => return reply.error(err),
        };
        self.when_listed(dir, move |account, _owner, listed| match listed {
            Ok(dir) => reply_dir(account, dir, offset, reply),
            Err(err) => reply.error(err),
        });
    }

    fn open(&self, _req: &Request, ino: INodeNo, flags: OpenFlags, reply: ReplyOpen) {
        let node = match self.node(ino) {
            Ok(node) if node.kind.is_dir() => return reply.error(Errno::EISDIR),
            Ok(node) => node,
            Err(err) => return reply.error(err),
        };
        if matches!(flags.acc_mode(), OpenAccMode::O_RDONLY) {
            return self.open_read(node, reply);
        }
        if matches!(node.kind, NodeKind::GDoc | NodeKind::Shortcut) {
            return reply.error(Errno::EACCES);
        }
        let truncate = flags.0 & O_TRUNC != 0;
        let handle = self.new_handle();
        let account = Arc::clone(&self.account);
        let handles = Arc::clone(&self.handles);
        // May download the file first: off the FUSE threads.
        self.runtime.spawn(async move {
            match account.open_for_write(node.inode, truncate).await {
                Ok(file) => {
                    let open = OpenFile::Staged {
                        inode: node.inode,
                        file,
                        writer: true,
                    };
                    reply.opened(register(&handles, handle, open), FopenFlags::empty());
                }
                Err(err) => {
                    tracing::debug!(%err, inode = node.inode, "open for writing refused");
                    reply.error(errno::write(&err));
                }
            }
        });
    }

    fn create(
        &self,
        req: &Request,
        parent: INodeNo,
        name: &OsStr,
        _mode: u32,
        _umask: u32,
        _flags: i32,
        reply: ReplyCreate,
    ) {
        let Ok(name) = name_of(name) else {
            return reply.error(Errno::EINVAL);
        };
        match self.account.create_file(parent.0, name, req.uid()) {
            Ok((node, file)) => {
                let open = OpenFile::Staged {
                    inode: node.inode,
                    file,
                    writer: true,
                };
                let handle = register(&self.handles, self.new_handle(), open);
                reply.created(
                    &TTL,
                    &attr(&self.account, self.owner, &node),
                    Generation(0),
                    handle,
                    FopenFlags::empty(),
                );
            }
            Err(err) => reply.error(errno::write(&err)),
        }
    }

    fn read(
        &self,
        _req: &Request,
        ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        size: u32,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyData,
    ) {
        match self.handle(fh).as_deref() {
            Some(OpenFile::Staged { file, .. }) => {
                let mut buffer = vec![0; size as usize];
                let mut filled = 0;
                while filled < buffer.len() {
                    match file.read_at(&mut buffer[filled..], offset + filled as u64) {
                        Ok(0) => break,
                        Ok(n) => filled += n,
                        Err(err) if err.kind() == io::ErrorKind::Interrupted => {}
                        Err(err) => return reply.error(errno::io(&err)),
                    }
                }
                return reply.data(&buffer[..filled]);
            }
            Some(OpenFile::Remote(file)) => {
                return self.read_remote(file.clone(), ino.0, offset, size, reply);
            }
            Some(OpenFile::Plain) | None => {}
        }
        let node = match self.node(ino) {
            Ok(node) if node.kind.is_dir() => return reply.error(Errno::EISDIR),
            Ok(node) => node,
            Err(err) => return reply.error(err),
        };
        if node.kind == NodeKind::GDoc {
            return self.read_doc(node, offset, size, reply);
        }
        match FileRef::of(&node) {
            Some(file) => self.read_remote(file, ino.0, offset, size, reply),
            // A shortcut whose target is out of reach is an empty file.
            None => reply.data(&[]),
        }
    }

    fn write(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        offset: u64,
        data: &[u8],
        _write_flags: WriteFlags,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        reply: ReplyWrite,
    ) {
        let handle = self.handle(fh);
        let Some(OpenFile::Staged {
            file, writer: true, ..
        }) = handle.as_deref()
        else {
            return reply.error(Errno::EBADF);
        };
        if self.quota_full() {
            return reply.error(Errno::EDQUOT);
        }
        match file.write_all_at(data, offset) {
            Ok(()) => reply.written(u32::try_from(data.len()).unwrap_or(u32::MAX)),
            Err(err) => reply.error(errno::io(&err)),
        }
    }

    fn release(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        _flags: OpenFlags,
        _lock_owner: Option<LockOwner>,
        _flush: bool,
        reply: ReplyEmpty,
    ) {
        let open = lock(&self.handles).remove(&fh.0);
        match open.as_deref() {
            Some(OpenFile::Remote(file)) => self.account.content.release(&file.drive_id),
            Some(OpenFile::Staged {
                inode,
                writer: true,
                ..
            }) => self.account.release_writer(*inode),
            _ => {}
        }
        reply.ok();
    }

    /// Uploads start after the last writer closes ([`DriveFs::release`]).
    fn flush(
        &self,
        _req: &Request,
        _ino: INodeNo,
        _fh: FileHandle,
        _lock_owner: LockOwner,
        reply: ReplyEmpty,
    ) {
        reply.ok();
    }

    /// The bytes are safe on the local disk; Drive gets them from the upload queue.
    fn fsync(
        &self,
        _req: &Request,
        _ino: INodeNo,
        fh: FileHandle,
        datasync: bool,
        reply: ReplyEmpty,
    ) {
        if let Some(OpenFile::Staged { file, .. }) = self.handle(fh).as_deref() {
            let synced = if datasync {
                file.sync_data()
            } else {
                file.sync_all()
            };
            if let Err(err) = synced {
                return reply.error(errno::io(&err));
            }
        }
        reply.ok();
    }

    /// No extended attributes (no POSIX ACLs either). `ENOSYS` makes the kernel stop
    /// asking and answer by itself ("no ACL", `EOPNOTSUPP`).
    fn getxattr(
        &self,
        _req: &Request,
        _ino: INodeNo,
        _name: &OsStr,
        _size: u32,
        reply: ReplyXattr,
    ) {
        reply.error(Errno::ENOSYS);
    }

    fn listxattr(&self, _req: &Request, _ino: INodeNo, _size: u32, reply: ReplyXattr) {
        reply.error(Errno::ENOSYS);
    }

    /// No `SEEK_DATA`/`SEEK_HOLE`: with `ENOSYS` the kernel uses its generic lseek.
    fn lseek(
        &self,
        _req: &Request,
        _ino: INodeNo,
        _fh: FileHandle,
        _offset: i64,
        _whence: i32,
        reply: ReplyLseek,
    ) {
        reply.error(Errno::ENOSYS);
    }

    fn statfs(&self, _req: &Request, _ino: INodeNo, reply: ReplyStatfs) {
        self.refresh_quota();
        let quota = lock(&self.quota);
        let block = u64::from(BLOCK_SIZE);
        let (total, free) = match (quota.limit, quota.fetched) {
            (Some(limit), _) => (limit, limit.saturating_sub(quota.usage)),
            (None, Some(_)) => (quota.usage.saturating_add(UNLIMITED_FREE), UNLIMITED_FREE),
            (None, None) => (0, 0),
        };
        let name_max = u32::try_from(MAX_NAME_BYTES).unwrap_or(255);
        reply.statfs(
            total / block,
            free / block,
            free / block,
            0,
            0,
            BLOCK_SIZE,
            name_max,
            BLOCK_SIZE,
        );
    }
}
