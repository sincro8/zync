//! `AddAccount`: the sign-in runs in the daemon (its loopback listener) and the client opens
//! the URL. `AccountAdded`, or `ErrorRaised` with an empty e-mail and a `login_*` code, tell
//! how it ended. A new account is mounted at once. Signing in again an account that runs
//! only updates its credentials, or restarts it if they had expired.

use std::fmt::Display;
use std::sync::Arc;

use zync_core::Email;
use zync_core::auth::{AuthError, LOGIN_TIMEOUT, OAuthClient, PendingAuth, StaticTokenProvider};
use zync_core::config::Config;
use zync_core::dbus::{DaemonError, codes};
use zync_core::drive::{DriveClient, DriveError};
use zync_core::i18n::Lang;

use crate::daemon::{Daemon, failed, lock};

fn login_code(err: &AuthError) -> &'static str {
    match err {
        AuthError::Timeout => codes::LOGIN_TIMEOUT,
        AuthError::Denied(_) => codes::LOGIN_DENIED,
        AuthError::ScopeNotGranted => codes::LOGIN_SCOPE,
        AuthError::Http(_) => codes::LOGIN_NETWORK,
        AuthError::Rejected { .. } => codes::LOGIN_REJECTED,
        _ => codes::LOGIN_FAILED,
    }
}

fn drive_code(err: &DriveError) -> &'static str {
    match err {
        DriveError::Auth(err) => login_code(err),
        DriveError::Network(_) | DriveError::Unreachable => codes::LOGIN_NETWORK,
        DriveError::PermissionDenied { reason } if reason == "insufficientPermissions" => {
            codes::LOGIN_SCOPE
        }
        _ => codes::LOGIN_FAILED,
    }
}

type LoginFailure = (&'static str, String);

fn login_failed(err: impl Display) -> LoginFailure {
    (codes::LOGIN_FAILED, err.to_string())
}

impl Daemon {
    pub async fn add_account(self: &Arc<Self>) -> Result<String, DaemonError> {
        if lock(&self.login)
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            return Err(DaemonError::LoginInProgress(
                "a sign-in is waiting for the browser".into(),
            ));
        }
        let (credentials, lang) = {
            let mut config = self.config();
            if config.oauth_credentials().is_err() {
                // The error asks the user to fill [oauth] in config.toml by hand and try
                // again, with the daemon running: read that section anew.
                match Config::load(&self.paths.config_file()) {
                    Ok(on_disk) => config.oauth = on_disk.oauth,
                    Err(err) => tracing::warn!(%err, "could not read config.toml again"),
                }
            }
            let credentials = config
                .oauth_credentials()
                .map_err(|err| DaemonError::MissingOAuthClient(err.to_string()))?;
            (credentials, Lang::resolve(config.defaults.language))
        };
        let oauth = OAuthClient::new(credentials, self.options.oauth.clone()).map_err(failed)?;
        let pending = oauth.start(lang).await.map_err(failed)?;
        let url = pending.url().to_string();
        let daemon = Arc::clone(self);
        let task = tokio::spawn(async move { daemon.finish_login(pending).await });
        if let Some(previous) = lock(&self.login).replace(task) {
            previous.abort();
        }
        Ok(url)
    }

    pub fn cancel_add_account(&self) -> Result<(), DaemonError> {
        match lock(&self.login).take() {
            Some(task) if !task.is_finished() => {
                task.abort();
                tracing::info!("sign-in cancelled");
                Ok(())
            }
            _ => Err(DaemonError::NoLogin("no sign-in is waiting".into())),
        }
    }

    async fn finish_login(self: Arc<Self>, pending: PendingAuth) {
        match self.complete_login(pending).await {
            Ok(email) => {
                tracing::info!("account signed in");
                self.signal("AccountAdded", &email.as_str()).await;
            }
            Err((code, detail)) => {
                tracing::warn!(code, %detail, "sign-in failed");
                self.error_raised("", code, &[("detail", detail.as_str())])
                    .await;
            }
        }
    }

    async fn complete_login(self: &Arc<Self>, pending: PendingAuth) -> Result<Email, LoginFailure> {
        let tokens = pending
            .complete(LOGIN_TIMEOUT)
            .await
            .map_err(|err| (login_code(&err), err.to_string()))?;
        let provider = Arc::new(StaticTokenProvider::new(tokens.access_token.clone()));
        let drive = DriveClient::with_options(provider, self.options.drive.clone())
            .map_err(login_failed)?;
        let about = drive
            .about()
            .await
            .map_err(|err| (drive_code(&err), err.to_string()))?;
        let email = Email::parse(&about.user.email_address).map_err(login_failed)?;
        {
            let (store, email) = (Arc::clone(&self.options.tokens), email.clone());
            tokio::task::spawn_blocking(move || store.save(&email, &tokens))
                .await
                .map_err(login_failed)?
                .map_err(login_failed)?;
        }
        {
            let mut config = self.config();
            if config.add_account(&email, &self.paths) {
                config
                    .save(&self.paths.config_file())
                    .map_err(login_failed)?;
            }
        }
        if self.needs_reauth(&email).await || !self.is_running(&email).await {
            self.restart_account(&email).await;
        }
        Ok(email)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use zync_core::auth::{FileTokenStore, OAuthEndpoints};
    use zync_core::config::Config;
    use zync_core::dbus::DaemonError;
    use zync_core::drive::DriveOptions;
    use zync_core::paths::Paths;

    use crate::daemon::{Daemon, DaemonOptions};

    #[tokio::test]
    async fn an_oauth_client_written_by_hand_is_used_on_the_next_try() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        let options = DaemonOptions {
            tokens: Arc::new(FileTokenStore::new(paths.tokens_dir())),
            drive: DriveOptions::default(),
            oauth: OAuthEndpoints::google(),
            upload_delay: Duration::ZERO,
        };
        let daemon = Daemon::new(paths.clone(), Config::default(), options);
        assert!(matches!(
            daemon.add_account().await,
            Err(DaemonError::MissingOAuthClient(_))
        ));

        let mut config = Config::default();
        config.oauth.client_id = Some("test-client".into());
        config.oauth.client_secret = Some("test-secret".into());
        config.save(&paths.config_file()).unwrap();
        let url = daemon.add_account().await.unwrap();
        assert!(url.starts_with("https://accounts.google.com/"), "{url}");
        assert!(url.contains("client_id=test-client"), "{url}");
        daemon.cancel_add_account().unwrap();
    }
}
