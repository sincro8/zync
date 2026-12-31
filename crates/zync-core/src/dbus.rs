//! The D-Bus contract between `zyncd` and its clients (the CLI now, the tray in M6): names,
//! state, action and error codes, and the client proxy (`docs/02-arquitetura.md`, "Daemon
//! (zyncd) e D-Bus"; ADR 0011).
//!
//! The daemon sends no UI text: clients translate the codes. Error descriptions are
//! technical English, for logs.

use std::collections::HashMap;

pub const SERVICE: &str = "org.zync.Daemon1";
pub const OBJECT_PATH: &str = "/org/zync/Daemon1";
/// Bus address for the daemon and its clients instead of the session bus (tests and
/// development: a private bus keeps the session's `org.zync.Daemon1` free).
pub const ADDRESS_ENV: &str = "ZYNC_DBUS_ADDRESS";

/// Connection builder for the session bus, or the bus in [`ADDRESS_ENV`].
pub fn connection_builder() -> zbus::Result<zbus::connection::Builder<'static>> {
    match std::env::var(ADDRESS_ENV) {
        Ok(address) if !address.is_empty() => zbus::connection::Builder::address(address.as_str()),
        _ => zbus::connection::Builder::session(),
    }
}

pub async fn connect() -> zbus::Result<zbus::Connection> {
    connection_builder()?.build().await
}

/// Whether the error means the daemon is not running and the bus could not start it.
///
/// `ServiceUnknown`: not running and not activatable. `NameHasNoOwner` (dbus-broker) and
/// `Spawn.*` (dbus-daemon): activation was tried and the daemon did not come up. Other bus
/// errors (a timeout, a denied call) say something else about a daemon that may be running.
pub fn daemon_unavailable(err: &zbus::Error) -> bool {
    fn missing(name: &str) -> bool {
        name.ends_with(".ServiceUnknown")
            || name.ends_with(".NameHasNoOwner")
            || name.contains(".Error.Spawn.")
    }
    match err {
        zbus::Error::MethodError(name, ..) => missing(name.as_str()),
        zbus::Error::FDO(fdo) => missing(zbus::DBusError::name(&**fdo).as_str()),
        _ => false,
    }
}

/// How an account is doing (`StatusChanged`, `ListAccounts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountState {
    /// Everything synced.
    Idle,
    /// Changes waiting or being sent, files being downloaded.
    Syncing,
    /// Sync paused by the user (files stay reachable).
    Paused,
    /// Drive cannot be reached.
    Offline,
    /// Something needs attention (see the error code).
    Error,
    /// The sign-in expired: `zync login` again.
    NeedsReauth,
}

impl AccountState {
    pub fn as_str(self) -> &'static str {
        match self {
            AccountState::Idle => "idle",
            AccountState::Syncing => "syncing",
            AccountState::Paused => "paused",
            AccountState::Offline => "offline",
            AccountState::Error => "error",
            AccountState::NeedsReauth => "needs_reauth",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "idle" => AccountState::Idle,
            "syncing" => AccountState::Syncing,
            "paused" => AccountState::Paused,
            "offline" => AccountState::Offline,
            "error" => AccountState::Error,
            "needs_reauth" => AccountState::NeedsReauth,
            _ => return None,
        })
    }
}

/// Codes of `ErrorRaised` and of the error column of `ListAccounts`.
pub mod codes {
    pub const QUOTA_EXCEEDED: &str = "quota_exceeded";
    pub const AUTH_EXPIRED: &str = "auth_expired";
    pub const PERMISSION_DENIED: &str = "permission_denied";
    pub const UPLOAD_FAILED: &str = "upload_failed";
    pub const MOUNT_FAILED: &str = "mount_failed";
    /// `AddAccount`: the browser did not come back in time.
    pub const LOGIN_TIMEOUT: &str = "login_timeout";
    /// `AddAccount`: the user said no in the browser.
    pub const LOGIN_DENIED: &str = "login_denied";
    /// `AddAccount`: Drive access was not granted (granular consent).
    pub const LOGIN_SCOPE: &str = "login_scope";
    pub const LOGIN_NETWORK: &str = "login_network";
    /// `AddAccount`: Google refused the OAuth client (`args`: `detail`).
    pub const LOGIN_REJECTED: &str = "login_rejected";
    pub const LOGIN_FAILED: &str = "login_failed";
}

/// Codes of the `action` column of `RecentActivity`.
pub mod actions {
    pub const UPLOADED: &str = "uploaded";
    pub const DOWNLOADED: &str = "downloaded";
    pub const MOVED: &str = "moved";
    /// Taken out of Drive's trash (restored from the desktop trash).
    pub const RESTORED: &str = "restored";
    pub const TRASHED: &str = "trashed";
    pub const DELETED: &str = "deleted";
    pub const FOLDER_CREATED: &str = "folder_created";
    pub const CONFLICT: &str = "conflict";
}

/// States of activity entries (`ok`, `warning`, `error`) and pins (`ready`, `downloading`).
pub mod states {
    pub const OK: &str = "ok";
    pub const WARNING: &str = "warning";
    pub const ERROR: &str = "error";
    pub const READY: &str = "ready";
    pub const DOWNLOADING: &str = "downloading";
}

/// Errors of the methods: `org.zync.Daemon1.Error.<Variant>`.
#[derive(Debug, zbus::DBusError)]
#[zbus(prefix = "org.zync.Daemon1.Error")]
pub enum DaemonError {
    #[zbus(error)]
    ZBus(zbus::Error),
    /// The e-mail is not an account of the daemon.
    NoSuchAccount(String),
    /// The path does not exist in the account.
    NotFound(String),
    /// `Unpin` of something that is not offline.
    NotPinned(String),
    /// `AddAccount` while another sign-in waits for the browser.
    LoginInProgress(String),
    /// `CancelAddAccount` with no sign-in waiting.
    NoLogin(String),
    /// `RemoveAccount` of an account with changes Drive does not have yet.
    UnsyncedChanges(String),
    /// `SetConfig` with a configuration that does not validate.
    InvalidConfig(String),
    /// The OAuth client is missing from `config.toml`.
    MissingOAuthClient(String),
    /// The item has no web page to open.
    NoLink(String),
    Failed(String),
}

/// `ListAccounts` row on the wire: `(email, mount_point, state, paused, error_code)`.
pub type AccountRow = (String, String, String, bool, String);
/// `ListPins` row: `(path, state, size, downloaded)`.
pub type PinRow = (String, String, u64, u64);
/// `Transfers` row: `(email, path, direction, done, total, speed)`.
pub type TransferRow = (String, String, String, u64, u64, i32);
/// `RecentActivity` row: `(time, email, path, action, state)`.
pub type ActivityRow = (String, String, String, String, String);
/// `AccountDetails`: `(display_name, quota_used, quota_limit, docs_mode, cache_bytes,
/// last_sync)`; a limit of 0 is unlimited, a `last_sync` of 0 is never.
pub type AccountDetailsRow = (String, u64, u64, String, u64, i64);
/// `ListFolders` row: `(name, pinned, size known under it)`.
pub type FolderRow = (String, bool, u64);

/// `ListAccounts` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountInfo {
    pub email: String,
    pub mount_point: String,
    pub state: String,
    pub paused: bool,
    /// Empty when there is none.
    pub error_code: String,
}

impl From<AccountRow> for AccountInfo {
    fn from(row: AccountRow) -> Self {
        let (email, mount_point, state, paused, error_code) = row;
        Self {
            email,
            mount_point,
            state,
            paused,
            error_code,
        }
    }
}

/// `ListPins` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinInfo {
    pub path: String,
    pub state: String,
    pub size: u64,
    pub downloaded: u64,
}

impl From<PinRow> for PinInfo {
    fn from((path, state, size, downloaded): PinRow) -> Self {
        Self {
            path,
            state,
            size,
            downloaded,
        }
    }
}

/// `Transfers` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferInfo {
    pub email: String,
    pub path: String,
    /// `up` or `down`.
    pub direction: String,
    pub done: u64,
    pub total: u64,
    /// Bytes per second.
    pub speed: i32,
}

impl From<TransferRow> for TransferInfo {
    fn from(row: TransferRow) -> Self {
        let (email, path, direction, done, total, speed) = row;
        Self {
            email,
            path,
            direction,
            done,
            total,
            speed,
        }
    }
}

/// `RecentActivity` row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityInfo {
    /// RFC 3339.
    pub time: String,
    pub email: String,
    pub path: String,
    pub action: String,
    pub state: String,
}

impl From<ActivityRow> for ActivityInfo {
    fn from(row: ActivityRow) -> Self {
        let (time, email, path, action, state) = row;
        Self {
            time,
            email,
            path,
            action,
            state,
        }
    }
}

/// Client side of `org.zync.Daemon1`.
#[zbus::proxy(
    interface = "org.zync.Daemon1",
    default_service = "org.zync.Daemon1",
    default_path = "/org/zync/Daemon1"
)]
pub trait Daemon1 {
    /// `(email, mount_point, state, paused, error_code)`.
    fn list_accounts(&self) -> zbus::Result<Vec<AccountRow>>;
    /// Starts a sign-in in the browser and returns its URL; `AccountAdded` (or
    /// `ErrorRaised` with an empty e-mail and a `login_*` code) tells how it ended.
    fn add_account(&self) -> zbus::Result<String>;
    fn cancel_add_account(&self) -> zbus::Result<()>;
    /// Unmounts and forgets the account: cache, database, tokens and its entry in the
    /// configuration. Refused while it has unsynced changes.
    fn remove_account(&self, email: &str) -> zbus::Result<()>;
    fn set_paused(&self, email: &str, paused: bool) -> zbus::Result<()>;
    /// Path relative to the account folder (`My Drive/Projetos`). Returns `false` when it
    /// was already offline.
    fn pin(&self, email: &str, path: &str) -> zbus::Result<bool>;
    fn unpin(&self, email: &str, path: &str) -> zbus::Result<()>;
    /// `(path, state, size, downloaded)`.
    fn list_pins(&self, email: &str) -> zbus::Result<Vec<PinRow>>;
    /// `(email, path, direction, done, total, speed)`.
    fn transfers(&self) -> zbus::Result<Vec<TransferRow>>;
    /// `(time, email, path, action, state)`, newest first.
    fn recent_activity(&self, limit: i32) -> zbus::Result<Vec<ActivityRow>>;
    /// The `[defaults]` of `config.toml`, as JSON.
    fn get_config(&self) -> zbus::Result<String>;
    fn set_config(&self, json: &str) -> zbus::Result<()>;
    /// Returns `(freed, pinned)` bytes.
    fn clear_cache(&self, email: &str) -> zbus::Result<(u64, u64)>;
    fn open_in_browser(&self, email: &str, path: &str) -> zbus::Result<()>;
    fn quit(&self) -> zbus::Result<()>;
    /// Name, quota, Docs mode, cache use and last sync of an account.
    fn account_details(&self, email: &str) -> zbus::Result<AccountDetailsRow>;
    /// Bytes of the account in Drive itself, without Gmail and Photos (0: not known yet).
    fn drive_usage(&self, email: &str) -> zbus::Result<u64>;
    /// `(used, limit, pinned)` bytes of the cache, all accounts together.
    fn cache_usage(&self) -> zbus::Result<(u64, u64, u64)>;
    /// Changes waiting to reach Drive.
    fn queue_length(&self, email: &str) -> zbus::Result<u32>;
    /// Sends the changes that failed again now, without waiting for their next attempt;
    /// returns how many.
    fn retry_queue(&self, email: &str) -> zbus::Result<u32>;
    /// Folders inside `path` (empty: the top of the account), for choosing offline folders.
    fn list_folders(&self, email: &str, path: &str) -> zbus::Result<Vec<FolderRow>>;
    /// Mount point and Docs mode (`shortcut`, `export`, or empty for the global setting);
    /// the account is mounted again.
    fn set_account_options(
        &self,
        email: &str,
        mount_point: &str,
        docs_mode: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    fn status_changed(&self, email: &str, state: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn transfer_progress(
        &self,
        email: &str,
        path: &str,
        direction: &str,
        done: u64,
        total: u64,
    ) -> zbus::Result<()>;
    #[zbus(signal)]
    fn account_added(&self, email: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn conflict_detected(&self, email: &str, path: &str, copy_path: &str) -> zbus::Result<()>;
    #[zbus(signal)]
    fn error_raised(
        &self,
        email: &str,
        code: &str,
        args: HashMap<String, String>,
    ) -> zbus::Result<()>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_round_trip() {
        for state in [
            AccountState::Idle,
            AccountState::Syncing,
            AccountState::Paused,
            AccountState::Offline,
            AccountState::Error,
            AccountState::NeedsReauth,
        ] {
            assert_eq!(AccountState::parse(state.as_str()), Some(state));
        }
        assert_eq!(AccountState::parse("synced"), None);
    }

    #[test]
    fn only_a_missing_daemon_is_unavailable() {
        let method_error = |name: &str| {
            zbus::Error::MethodError(
                zbus::names::OwnedErrorName::try_from(name).unwrap(),
                None,
                zbus::message::Message::method_call("/a", "b")
                    .unwrap()
                    .build(&())
                    .unwrap(),
            )
        };
        assert!(daemon_unavailable(&method_error(
            "org.freedesktop.DBus.Error.ServiceUnknown"
        )));
        assert!(daemon_unavailable(&method_error(
            "org.freedesktop.DBus.Error.NameHasNoOwner"
        )));
        assert!(daemon_unavailable(&method_error(
            "org.freedesktop.DBus.Error.Spawn.ChildExited"
        )));
        let spawn = zbus::Error::FDO(Box::new(zbus::fdo::Error::SpawnChildExited(
            "exit 1".into(),
        )));
        assert!(daemon_unavailable(&spawn));
        // A hung daemon, a denied call or an unknown method are not "not running".
        for name in [
            "org.freedesktop.DBus.Error.NoReply",
            "org.freedesktop.DBus.Error.AccessDenied",
            "org.freedesktop.DBus.Error.UnknownMethod",
            "org.zync.Daemon1.Error.NoSuchAccount",
        ] {
            assert!(!daemon_unavailable(&method_error(name)), "{name}");
        }
    }

    #[test]
    fn method_errors_come_back_typed() {
        let reply = zbus::Error::MethodError(
            "org.zync.Daemon1.Error.NoSuchAccount".try_into().unwrap(),
            Some("x@example.com".into()),
            zbus::message::Message::method_call("/", "Ping")
                .unwrap()
                .build(&())
                .unwrap(),
        );
        assert!(matches!(
            DaemonError::from(reply),
            DaemonError::NoSuchAccount(email) if email == "x@example.com"
        ));
    }
}
