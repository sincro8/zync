//! Core errors as errno values (`docs/02-arquitetura.md`, "Mapeamento de erros").

use std::io;

use fuser::Errno;
use zync_core::auth::AuthError;
use zync_core::cache::CacheError;
use zync_core::drive::DriveError;
use zync_core::store::LocalError;
use zync_core::sync::SyncError;
use zync_core::write::WriteError;

pub fn drive(err: &DriveError) -> Errno {
    match err {
        DriveError::NotFound => Errno::ENOENT,
        DriveError::QuotaExceeded => Errno::EDQUOT,
        // The token could not be refreshed because Google is unreachable: an I/O error, not
        // a permission problem.
        DriveError::Auth(AuthError::Http(_)) => Errno::EIO,
        DriveError::PermissionDenied { .. } | DriveError::Unauthorized | DriveError::Auth(_) => {
            Errno::EACCES
        }
        DriveError::Network(_)
        | DriveError::Unreachable
        | DriveError::Api { .. }
        | DriveError::Decode(_)
        | DriveError::UploadSessionExpired => Errno::EIO,
    }
}

pub fn sync(err: &SyncError) -> Errno {
    match err {
        SyncError::Drive(err) => drive(err),
        SyncError::NoSuchNode(_) => Errno::ENOENT,
        SyncError::Cache(err) => cache(err),
        SyncError::Io(err) => io(err),
        SyncError::Store(_) | SyncError::ParentPending => Errno::EIO,
    }
}

pub fn cache(err: &CacheError) -> Errno {
    match err {
        CacheError::Drive(err) => drive(err),
        CacheError::Io { source, .. } => io(source),
        _ => Errno::EIO,
    }
}

pub fn local(err: &LocalError) -> Errno {
    match err {
        LocalError::NotFound => Errno::ENOENT,
        LocalError::Exists => Errno::EEXIST,
        LocalError::NotEmpty => Errno::ENOTEMPTY,
        LocalError::IsDir => Errno::EISDIR,
        LocalError::NotDir => Errno::ENOTDIR,
        LocalError::ReadOnly => Errno::EACCES,
        LocalError::CrossDevice => Errno::EXDEV,
        LocalError::Invalid => Errno::EINVAL,
        LocalError::NameTooLong => Errno::ENAMETOOLONG,
        LocalError::Store(_) => Errno::EIO,
    }
}

pub fn write(err: &WriteError) -> Errno {
    match err {
        WriteError::Local(err) => local(err),
        WriteError::Cache(err) => cache(err),
        WriteError::Sync(err) => sync(err),
        WriteError::Io(err) => io(err),
        WriteError::QuotaExceeded => Errno::EDQUOT,
    }
}

/// The error of a local file operation (`ENOSPC` when the disk is full, and so on).
pub fn io(err: &io::Error) -> Errno {
    err.raw_os_error().map_or(Errno::EIO, Errno::from_i32)
}
