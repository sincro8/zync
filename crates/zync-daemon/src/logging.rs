//! Logs go to stderr. Under systemd that is the journal, which adds its own timestamps; in
//! a terminal they get colors.

use std::io::IsTerminal;
use std::os::fd::AsFd;

use tracing_subscriber::EnvFilter;

/// `JOURNAL_STREAM` names the journal socket as `<device>:<inode>`; it is only ours if
/// stderr is that socket (a terminal started from a systemd unit inherits the variable).
fn stderr_is_journal() -> bool {
    let Some(expected) = std::env::var_os("JOURNAL_STREAM") else {
        return false;
    };
    let Ok(stat) = rustix::fs::fstat(std::io::stderr().as_fd()) else {
        return false;
    };
    expected.to_str() == Some(format!("{}:{}", stat.st_dev, stat.st_ino).as_str())
}

pub fn init() {
    // `fuser` logs mount paths (which contain the e-mail) at info: keep it at warn.
    let filter =
        EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,fuser=warn"));
    let builder = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal());
    if stderr_is_journal() {
        builder.without_time().with_target(false).init();
    } else {
        builder.init();
    }
}
