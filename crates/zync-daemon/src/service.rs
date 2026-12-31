//! `org.zync.Daemon1` at `/org/zync/Daemon1`, on the session bus (or the bus in
//! `ZYNC_DBUS_ADDRESS`). Methods and signals as in `docs/02-arquitetura.md`; the signals are
//! declared here so introspection lists them, and emitted by [`Daemon`].

use std::collections::HashMap;
use std::sync::Arc;

use zbus::fdo::{RequestNameFlags, RequestNameReply};
use zbus::object_server::SignalEmitter;
use zync_core::dbus::{
    AccountDetailsRow, AccountRow, ActivityRow, DaemonError, FolderRow, OBJECT_PATH, PinRow,
    SERVICE, TransferRow, connection_builder,
};

use crate::daemon::Daemon;

pub struct Service {
    daemon: Arc<Daemon>,
}

#[zbus::interface(name = "org.zync.Daemon1")]
impl Service {
    async fn list_accounts(&self) -> Vec<AccountRow> {
        self.daemon.list_accounts().await
    }

    async fn add_account(&self) -> Result<String, DaemonError> {
        self.daemon.add_account().await
    }

    async fn cancel_add_account(&self) -> Result<(), DaemonError> {
        self.daemon.cancel_add_account()
    }

    async fn remove_account(&self, email: String) -> Result<(), DaemonError> {
        self.daemon.remove_account(&email).await
    }

    async fn set_paused(&self, email: String, paused: bool) -> Result<(), DaemonError> {
        self.daemon.set_paused(&email, paused).await
    }

    async fn pin(&self, email: String, path: String) -> Result<bool, DaemonError> {
        self.daemon.pin(&email, &path).await
    }

    async fn unpin(&self, email: String, path: String) -> Result<(), DaemonError> {
        self.daemon.unpin(&email, &path).await
    }

    async fn list_pins(&self, email: String) -> Result<Vec<PinRow>, DaemonError> {
        self.daemon.list_pins(&email).await
    }

    async fn transfers(&self) -> Vec<TransferRow> {
        self.daemon.transfers().await
    }

    async fn recent_activity(&self, limit: i32) -> Vec<ActivityRow> {
        self.daemon.recent_activity(limit)
    }

    async fn get_config(&self) -> Result<String, DaemonError> {
        self.daemon.get_config()
    }

    async fn set_config(&self, json: String) -> Result<(), DaemonError> {
        self.daemon.set_config(&json).await
    }

    async fn clear_cache(&self, email: String) -> Result<(u64, u64), DaemonError> {
        self.daemon.clear_cache(&email).await
    }

    async fn open_in_browser(&self, email: String, path: String) -> Result<(), DaemonError> {
        self.daemon.open_in_browser(&email, &path).await
    }

    async fn quit(&self) {
        self.daemon.request_quit();
    }

    async fn account_details(&self, email: String) -> Result<AccountDetailsRow, DaemonError> {
        self.daemon.account_details(&email).await
    }

    async fn drive_usage(&self, email: String) -> Result<u64, DaemonError> {
        self.daemon.drive_usage(&email).await
    }

    async fn cache_usage(&self) -> Result<(u64, u64, u64), DaemonError> {
        self.daemon.cache_usage().await
    }

    async fn queue_length(&self, email: String) -> Result<u32, DaemonError> {
        self.daemon.queue_length(&email).await
    }

    async fn retry_queue(&self, email: String) -> Result<u32, DaemonError> {
        self.daemon.retry_queue(&email).await
    }

    async fn list_folders(
        &self,
        email: String,
        path: String,
    ) -> Result<Vec<FolderRow>, DaemonError> {
        self.daemon.list_folders(&email, &path).await
    }

    async fn set_account_options(
        &self,
        email: String,
        mount_point: String,
        docs_mode: String,
    ) -> Result<(), DaemonError> {
        self.daemon
            .set_account_options(&email, &mount_point, &docs_mode)
            .await
    }

    #[zbus(signal)]
    async fn status_changed(
        emitter: &SignalEmitter<'_>,
        email: &str,
        state: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn transfer_progress(
        emitter: &SignalEmitter<'_>,
        email: &str,
        path: &str,
        direction: &str,
        done: u64,
        total: u64,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn account_added(emitter: &SignalEmitter<'_>, email: &str) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn conflict_detected(
        emitter: &SignalEmitter<'_>,
        email: &str,
        path: &str,
        copy_path: &str,
    ) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn error_raised(
        emitter: &SignalEmitter<'_>,
        email: &str,
        code: &str,
        args: HashMap<String, String>,
    ) -> zbus::Result<()>;
}

#[derive(Debug, thiserror::Error)]
pub enum ServeError {
    #[error("org.zync.Daemon1 is already taken on this bus (another zyncd?)")]
    NameTaken,
    #[error("D-Bus: {0}")]
    Bus(#[from] zbus::Error),
}

/// Publishes the interface and takes the well-known name (without queueing behind another
/// owner).
pub async fn serve(
    daemon: Arc<Daemon>,
    address: Option<&str>,
) -> Result<zbus::Connection, ServeError> {
    let builder = match address {
        Some(address) => zbus::connection::Builder::address(address)?,
        None => connection_builder()?,
    };
    let connection = builder
        .serve_at(OBJECT_PATH, Service { daemon })?
        .build()
        .await?;
    match connection
        .request_name_with_flags(SERVICE, RequestNameFlags::DoNotQueue.into())
        .await
    {
        Ok(RequestNameReply::PrimaryOwner | RequestNameReply::AlreadyOwner) => Ok(connection),
        Ok(_) | Err(zbus::Error::NameTaken) => Err(ServeError::NameTaken),
        Err(err) => Err(err.into()),
    }
}
