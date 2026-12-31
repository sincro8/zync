//! `zyncd` as a library, so the D-Bus service can be tested against a private bus
//! (`tests/service.rs`). The binary is `src/main.rs`.

pub mod daemon;
pub mod lock;
pub mod logging;
mod login;
pub mod service;

pub use daemon::{Daemon, DaemonOptions};
