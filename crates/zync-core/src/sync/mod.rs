//! Keeping the local tree in step with Drive: folders listed on demand ([`Lister`]),
//! changes applied as they happen ([`poll_changes`]) and offline folders kept whole
//! ([`reconcile_pins`]).

mod changes;
mod lister;
mod pins;
mod upload;

pub use changes::{CHANGES_TOKEN_KEY, KernelCache, NoKernelCache, poll_changes};
pub use lister::{LISTING_MAX_AGE, Lister};
pub use pins::{PinReport, reconcile_pins};
pub use upload::{run_uploads, upload_pending};

use crate::cache::CacheError;
use crate::drive::DriveError;
use crate::store::StoreError;

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error(transparent)]
    Drive(#[from] DriveError),
    #[error(transparent)]
    Store(#[from] StoreError),
    #[error(transparent)]
    Cache(#[from] CacheError),
    #[error("node {0} does not exist")]
    NoSuchNode(u64),
    #[error("local file error: {0}")]
    Io(#[from] std::io::Error),
    #[error("waiting for the folder to reach Drive")]
    ParentPending,
}

impl SyncError {
    pub fn is_network(&self) -> bool {
        matches!(self, SyncError::Drive(err) if err.is_network())
    }
}
