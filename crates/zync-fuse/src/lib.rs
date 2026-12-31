//! FUSE filesystem of one account (`docs/02-arquitetura.md`, "Filesystem").
//! Read-write since M4: writes go to staging files and reach Drive through the upload
//! queue (ADR 0010).

mod errno;
mod fs;
mod mount;

pub use fs::DriveFs;
pub use mount::{FuseKernelCache, MountError, Mounted, clean_stale_mount, mount};
pub use zync_core::mounts::is_mount_point;
