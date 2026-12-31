//! Talking to `zyncd` over D-Bus (`zync_core::dbus`). Commands that need it say how to start
//! it when it is not running; `login`, `pin`, `unpin`, `cache clear`, `config` and
//! `accounts` also work without it.

use zync_core::dbus::{self, Daemon1Proxy, SERVICE, codes};

use crate::Context;
use crate::failure::Failure;
use crate::messages::Messages;

/// The daemon, if it is running or the bus can start it (D-Bus activation through the
/// systemd unit, `packaging/org.zync.Daemon1.service`). The bus answers `AlreadyRunning`
/// when the name has an owner and `ServiceUnknown` when it has none and cannot be activated.
pub async fn find() -> Option<Daemon1Proxy<'static>> {
    let connection = match dbus::connect().await {
        Ok(connection) => connection,
        Err(err) => {
            tracing::debug!(%err, "no session bus");
            return None;
        }
    };
    let bus = zbus::fdo::DBusProxy::new(&connection).await.ok()?;
    let name = zbus::names::WellKnownName::try_from(SERVICE).ok()?;
    if let Err(err) = bus.start_service_by_name(name, 0).await {
        tracing::debug!(%err, "the daemon is not running and could not be started");
        return None;
    }
    Daemon1Proxy::new(&connection).await.ok()
}

/// The daemon, or a message saying how to start it.
pub async fn require(ctx: &Context) -> Result<Daemon1Proxy<'static>, Failure> {
    find()
        .await
        .ok_or_else(|| Failure::User(ctx.msg.daemon_not_running.into()))
}

/// What an account state code means, in the user's language.
pub fn state_label(msg: &Messages, state: &str) -> &'static str {
    match state {
        "idle" => msg.state_idle,
        "syncing" => msg.state_syncing,
        "paused" => msg.state_paused,
        "offline" => msg.state_offline,
        "needs_reauth" => msg.state_needs_reauth,
        _ => msg.state_error,
    }
}

/// What an error code means, if the CLI knows it.
pub fn code_label(msg: &Messages, code: &str) -> Option<&'static str> {
    Some(match code {
        codes::QUOTA_EXCEEDED => msg.code_quota_exceeded,
        codes::AUTH_EXPIRED => msg.code_auth_expired,
        codes::PERMISSION_DENIED => msg.code_permission_denied,
        codes::UPLOAD_FAILED => msg.code_upload_failed,
        codes::MOUNT_FAILED => msg.code_mount_failed,
        _ => return None,
    })
}
