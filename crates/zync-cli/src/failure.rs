//! How errors reach the user: translated when Zync knows what happened, technical otherwise.

use std::process::ExitCode;

use zync_core::Email;
use zync_core::auth::AuthError;
use zync_core::config::ConfigError;
use zync_core::dbus::{self, DaemonError, codes};
use zync_core::drive::DriveError;
use zync_core::sync::SyncError;

use crate::Context;
use crate::messages::{Messages, fill};

pub enum Failure {
    /// Already translated.
    User(String),
    /// Ctrl+C.
    Cancelled,
    Other(anyhow::Error),
}

impl Failure {
    pub fn report(self, msg: &Messages) -> ExitCode {
        match self {
            Failure::User(text) => {
                eprintln!("{}: {text}", msg.error);
                ExitCode::FAILURE
            }
            Failure::Cancelled => {
                eprintln!("{}", msg.cancelled);
                ExitCode::from(130)
            }
            Failure::Other(err) => {
                eprintln!("{}: {err:#}", msg.error);
                ExitCode::FAILURE
            }
        }
    }

    pub fn config(ctx: &Context, err: ConfigError) -> Self {
        let config = ctx.paths.config_file().display().to_string();
        let missing = |field: &str| {
            Failure::User(fill(
                ctx.msg.err_oauth_missing,
                &[("field", field), ("config", &config)],
            ))
        };
        match err {
            ConfigError::MissingClientId => missing("client_id"),
            ConfigError::MissingClientSecret => missing("client_secret"),
            other => Failure::invalid_config(ctx.msg, &other),
        }
    }

    /// `ConfigError::Invalid` already says what is wrong; the prefix comes from the catalog.
    pub fn invalid_config(msg: &Messages, err: &ConfigError) -> Self {
        let detail = match err {
            ConfigError::Invalid(detail) => detail.clone(),
            other => other.to_string(),
        };
        Failure::User(fill(msg.err_config, &[("detail", &detail)]))
    }

    pub fn auth(ctx: &Context, err: AuthError, email: Option<&Email>) -> Self {
        tracing::debug!(%err, "auth failure");
        let msg = ctx.msg;
        match err {
            AuthError::Timeout => Failure::User(msg.err_timeout.into()),
            AuthError::Denied(_) => Failure::User(msg.err_denied.into()),
            AuthError::ScopeNotGranted => Failure::User(msg.err_scope.into()),
            AuthError::Http(_) => Failure::User(msg.err_network.into()),
            AuthError::Rejected { code, .. } => Failure::rejected(ctx, &code),
            AuthError::NeedsReauth => match email {
                Some(email) => Failure::User(fill(msg.err_reauth, &[("email", email.as_str())])),
                None => Failure::Other(AuthError::NeedsReauth.into()),
            },
            other => Failure::Other(other.into()),
        }
    }

    /// A sign-in through the daemon failed with one of the `LOGIN_*` codes of its
    /// `ErrorRaised` signal: the same messages as `auth` gives for the `AuthError` behind it.
    pub fn login(ctx: &Context, code: &str, detail: &str) -> Self {
        let msg = ctx.msg;
        match code {
            codes::LOGIN_TIMEOUT => Failure::User(msg.err_timeout.into()),
            codes::LOGIN_DENIED => Failure::User(msg.err_denied.into()),
            codes::LOGIN_SCOPE => Failure::User(msg.err_scope.into()),
            codes::LOGIN_NETWORK => Failure::User(msg.err_network.into()),
            codes::LOGIN_REJECTED => Failure::rejected(ctx, detail),
            _ => Failure::Other(anyhow::anyhow!("sign-in failed: {detail}")),
        }
    }

    /// Google refused the OAuth client: `detail` is its error code.
    fn rejected(ctx: &Context, detail: &str) -> Self {
        let config = ctx.paths.config_file().display().to_string();
        Failure::User(fill(
            ctx.msg.err_rejected,
            &[("detail", detail), ("config", &config)],
        ))
    }

    pub fn drive(ctx: &Context, err: DriveError, email: Option<&Email>) -> Self {
        match err {
            DriveError::Auth(err) => Failure::auth(ctx, err, email),
            DriveError::Network(_) | DriveError::Unreachable => {
                Failure::User(ctx.msg.err_network.into())
            }
            // A token without the Drive scope (granular consent).
            DriveError::PermissionDenied { reason } if reason == "insufficientPermissions" => {
                Failure::User(ctx.msg.err_scope.into())
            }
            DriveError::Unauthorized if email.is_some() => {
                Failure::auth(ctx, AuthError::NeedsReauth, email)
            }
            other => Failure::Other(other.into()),
        }
    }
}

impl Failure {
    /// A method of `org.zync.Daemon1` failed: its error name says what happened.
    pub fn daemon(ctx: &Context, err: zbus::Error) -> Self {
        let msg = ctx.msg;
        let one =
            |template: &str, key: &str, value: &str| Failure::User(fill(template, &[(key, value)]));
        match DaemonError::from(err) {
            DaemonError::NoSuchAccount(email) => one(msg.err_no_account, "email", &email),
            DaemonError::NotFound(path) => one(msg.err_path_not_found, "path", &path),
            DaemonError::NotPinned(path) => one(msg.err_not_pinned, "path", &path),
            DaemonError::NoLink(path) => one(msg.err_no_link, "path", &path),
            DaemonError::UnsyncedChanges(email) => one(msg.err_unsynced, "email", &email),
            DaemonError::InvalidConfig(detail) => one(msg.err_config, "detail", &detail),
            DaemonError::LoginInProgress(_) => Failure::User(msg.err_login_in_progress.into()),
            DaemonError::MissingOAuthClient(_) => {
                Failure::config(ctx, ConfigError::MissingClientId)
            }
            // The daemon went away between finding it and calling it.
            DaemonError::ZBus(ref err) if dbus::daemon_unavailable(err) => {
                Failure::User(msg.daemon_not_running.into())
            }
            other => Failure::Other(anyhow::anyhow!("{other}")),
        }
    }

    pub fn sync(ctx: &Context, err: SyncError, email: Option<&Email>) -> Self {
        match err {
            SyncError::Drive(err) => Failure::drive(ctx, err, email),
            other => Failure::Other(other.into()),
        }
    }
}

impl<E: Into<anyhow::Error>> From<E> for Failure {
    fn from(err: E) -> Self {
        Failure::Other(err.into())
    }
}
