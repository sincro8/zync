//! The window's and the tray's link to `zyncd` (`org.zync.Daemon1`): polls the state, follows
//! the signals and runs what the window asks. Results go back to the event loop through
//! [`crate::window::post`]; the window never touches the database or the cache.

use std::time::Duration;

use chrono::{DateTime, Local};
use futures_util::StreamExt;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};
use zync_core::config::{Config, Defaults};
use zync_core::dbus::{self, AccountInfo, ActivityInfo, Daemon1Proxy, PinInfo, TransferInfo};
use zync_core::paths::Paths;

use crate::folders::Folder;
use crate::model::{AccountData, ActivityData, Data, PinData, TransferData};
use crate::window::{Outcome, post};

/// Poll period while the window is open; hidden, the tray only needs the overall state.
const VISIBLE_POLL: Duration = Duration::from_secs(1);
const HIDDEN_POLL: Duration = Duration::from_secs(4);
const RECENT_LIMIT: i32 = 50;

#[derive(Debug)]
pub enum Command {
    Refresh,
    SetVisible(bool),
    SignIn,
    CancelSignIn,
    SetPaused {
        email: String,
        paused: bool,
    },
    PauseAll(bool),
    /// `None`: every account.
    ClearCache(Option<String>),
    RemoveAccount(String),
    SetAccountOptions {
        email: String,
        mount: String,
        docs: String,
        /// Report the new mount point (onboarding) instead of the Docs mode.
        mounted: bool,
    },
    Pin {
        email: String,
        paths: Vec<String>,
    },
    Unpin {
        email: String,
        path: String,
    },
    ListFolders {
        email: String,
        path: String,
    },
    /// A JSON object with the `[defaults]` keys that change.
    SetConfig(serde_json::Value),
    RetryQueue(String),
    /// Ends `zyncd` (the tray quits after).
    Quit,
}

pub fn spawn(runtime: &tokio::runtime::Handle, paths: Paths) -> UnboundedSender<Command> {
    let (tx, rx) = unbounded_channel();
    runtime.spawn(run(rx, paths));
    tx
}

/// The last segment of a D-Bus error name (`MissingOAuthClient`), or `daemon_down` when
/// nobody owns the name and the bus could not start the daemon.
fn error_code(err: &zbus::Error) -> &str {
    if dbus::daemon_unavailable(err) {
        return "daemon_down";
    }
    match err {
        zbus::Error::MethodError(name, _, _) => {
            let name = name.as_str();
            name.rsplit('.').next().unwrap_or(name)
        }
        _ => "failed",
    }
}

async fn run(mut commands: UnboundedReceiver<Command>, paths: Paths) {
    let conn = loop {
        match dbus::connect().await {
            Ok(conn) => break conn,
            Err(err) => {
                tracing::warn!(%err, "no session bus; trying again");
                let data = offline_data(&paths);
                post(move |c| c.update(data));
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
        }
    };
    let proxy = match Daemon1Proxy::new(&conn).await {
        Ok(proxy) => proxy,
        Err(err) => {
            tracing::error!(%err, "could not create the daemon proxy");
            return;
        }
    };
    // Signal streams survive daemon restarts: the bus routes by the well-known name.
    let (Ok(mut status), Ok(mut added), Ok(mut conflicts), Ok(mut errors)) = (
        proxy.receive_status_changed().await,
        proxy.receive_account_added().await,
        proxy.receive_conflict_detected().await,
        proxy.receive_error_raised().await,
    ) else {
        tracing::error!("could not follow the daemon signals");
        return;
    };
    let mut visible = false;
    let mut next_poll = tokio::time::Instant::now();
    loop {
        tokio::select! {
            command = commands.recv() => {
                let Some(command) = command else { break };
                match command {
                    Command::Refresh => {}
                    Command::SetVisible(now) => visible = now,
                    command => handle(&proxy, &paths, command).await,
                }
                next_poll = tokio::time::Instant::now();
            }
            () = tokio::time::sleep_until(next_poll) => {
                let data = snapshot(&proxy, &paths).await;
                post(move |c| c.update(data));
                next_poll = tokio::time::Instant::now() + if visible { VISIBLE_POLL } else { HIDDEN_POLL };
            }
            Some(_) = status.next() => {
                next_poll = tokio::time::Instant::now();
            }
            Some(signal) = added.next() => {
                if let Ok(args) = signal.args() {
                    let email = args.email.to_owned();
                    post(move |c| c.account_added(&email));
                }
                next_poll = tokio::time::Instant::now();
            }
            Some(signal) = conflicts.next() => {
                if let Ok(args) = signal.args() {
                    let (email, path, copy) = (args.email.to_owned(), args.path.to_owned(), args.copy_path.to_owned());
                    post(move |c| c.conflict(&email, &path, &copy));
                }
            }
            Some(signal) = errors.next() => {
                if let Ok(args) = signal.args() {
                    let email = args.email.to_owned();
                    let code = args.code.to_owned();
                    let path = args.args.get("path").cloned().unwrap_or_default();
                    if email.is_empty() {
                        post(move |c| c.login_failed(&code));
                    } else {
                        post(move |c| c.daemon_error(&email, &code, &path));
                    }
                }
            }
        }
    }
}

async fn handle(proxy: &Daemon1Proxy<'_>, paths: &Paths, command: Command) {
    let outcome = match command {
        Command::Refresh | Command::SetVisible(_) => return,
        Command::SignIn => {
            match proxy.add_account().await {
                Ok(url) => post(move |c| c.login_started(&url)),
                Err(err) => {
                    let code = match error_code(&err) {
                        "MissingOAuthClient" => "oauth_missing",
                        "LoginInProgress" => "login_busy",
                        "daemon_down" => "daemon_down",
                        _ => "login_failed",
                    };
                    tracing::warn!(%err, "could not start the sign-in");
                    post(move |c| c.login_failed(code));
                }
            }
            return;
        }
        Command::CancelSignIn => {
            let _ = proxy.cancel_add_account().await;
            return;
        }
        Command::SetPaused { email, paused } => proxy
            .set_paused(&email, paused)
            .await
            .map(|()| Outcome::Paused { email, paused }),
        Command::PauseAll(paused) => pause_all(proxy, paused).await,
        Command::ClearCache(email) => clear_cache(proxy, email).await,
        Command::RemoveAccount(email) => match proxy.remove_account(&email).await {
            Ok(()) => Ok(Outcome::Removed(email)),
            Err(err) if error_code(&err) == "UnsyncedChanges" => Ok(Outcome::RemoveRefused(email)),
            Err(err) => Err(err),
        },
        Command::SetAccountOptions {
            email,
            mount,
            docs,
            mounted,
        } => proxy
            .set_account_options(&email, &mount, &docs)
            .await
            .map(|()| {
                if mounted {
                    Outcome::Mounted(mount)
                } else {
                    Outcome::DocsChanged { email, mode: docs }
                }
            }),
        Command::Pin { email, paths } => {
            let mut added = 0;
            let mut result = Ok(());
            for path in &paths {
                match proxy.pin(&email, path).await {
                    Ok(true) => added += 1,
                    Ok(false) => {}
                    Err(err) => result = Err(err),
                }
            }
            result.map(|()| Outcome::PinsAdded(added))
        }
        Command::Unpin { email, path } => proxy
            .unpin(&email, &path)
            .await
            .map(|()| Outcome::PinRemoved(path)),
        Command::ListFolders { email, path } => {
            let rows = proxy.list_folders(&email, &path).await;
            let folders = match rows {
                Ok(rows) => rows
                    .into_iter()
                    .map(|(name, pinned, size)| Folder::new(&path, &name, pinned, size))
                    .collect(),
                Err(err) => {
                    tracing::warn!(%err, "could not list the folders");
                    Vec::new()
                }
            };
            post(move |c| c.folders_listed(&email, &path, folders));
            return;
        }
        Command::SetConfig(patch) => match proxy.set_config(&patch.to_string()).await {
            Ok(()) => return,
            Err(err) if error_code(&err) == "daemon_down" => {
                // Without the daemon the file is the settings (`zync config set` does the same).
                if let Err(err) = save_locally(paths, &patch) {
                    tracing::warn!(%err, "could not save the settings");
                    Ok(Outcome::Failed("failed".into()))
                } else {
                    return;
                }
            }
            Err(err) => Err(err),
        },
        Command::RetryQueue(email) => proxy.retry_queue(&email).await.map(Outcome::Retried),
        Command::Quit => {
            if let Err(err) = proxy.quit().await
                && error_code(&err) != "daemon_down"
            {
                tracing::warn!(%err, "could not stop zyncd");
            }
            post(|c| c.quit());
            return;
        }
    };
    let outcome = outcome.unwrap_or_else(|err| {
        tracing::warn!(%err, "a daemon call failed");
        Outcome::Failed(error_code(&err).to_owned())
    });
    post(move |c| c.outcome(outcome));
}

/// Pauses or resumes every account; a failure does not stop the others and the last one is
/// the result.
async fn pause_all(proxy: &Daemon1Proxy<'_>, paused: bool) -> zbus::Result<Outcome> {
    let mut result = Ok(Outcome::AllPaused(paused));
    for row in proxy.list_accounts().await? {
        if let Err(err) = proxy.set_paused(&row.0, paused).await {
            result = Err(err);
        }
    }
    result
}

/// Clears the cache of one account (`None`: of every account); a failure does not stop the
/// others and the last one is the result.
async fn clear_cache(proxy: &Daemon1Proxy<'_>, email: Option<String>) -> zbus::Result<Outcome> {
    let emails = match email {
        Some(email) => vec![email],
        None => proxy
            .list_accounts()
            .await?
            .into_iter()
            .map(|row| row.0)
            .collect(),
    };
    let mut freed = 0;
    let mut result = Ok(());
    for email in emails {
        match proxy.clear_cache(&email).await {
            Ok((bytes, _)) => freed += bytes,
            Err(err) => result = Err(err),
        }
    }
    result.map(|()| Outcome::CacheCleared(freed))
}

fn save_locally(paths: &Paths, patch: &serde_json::Value) -> anyhow::Result<()> {
    let file = paths.config_file();
    let mut config = Config::load(&file)?;
    config.defaults = config.defaults.merged(&patch.to_string())?;
    config.save(&file)?;
    Ok(())
}

/// Everything the window shows, read from the daemon (or the configuration when it is
/// not running).
async fn snapshot(proxy: &Daemon1Proxy<'_>, paths: &Paths) -> Data {
    let accounts = match proxy.list_accounts().await {
        Ok(rows) => rows,
        Err(err) => {
            tracing::debug!(%err, "zyncd is not answering");
            return offline_data(paths);
        }
    };
    let mut data = Data {
        daemon_running: true,
        ..Data::default()
    };
    if let Ok(json) = proxy.get_config().await {
        data.settings = serde_json::from_str::<Defaults>(&json).unwrap_or_default();
    }
    for row in accounts {
        let info = AccountInfo::from(row);
        let mut account = AccountData {
            email: info.email.clone(),
            mount: info.mount_point,
            state: info.state,
            error_code: info.error_code,
            paused: info.paused,
            ..AccountData::default()
        };
        if let Ok((name, used, limit, docs, cache, last_sync)) =
            proxy.account_details(&info.email).await
        {
            account.name = name;
            account.quota_used = used;
            account.quota_limit = limit;
            account.docs_mode = docs;
            account.cache_bytes = cache;
            account.last_sync = last_sync;
        }
        // Missing in a daemon older than this window: the grid then goes by the quota.
        account.in_drive = proxy.drive_usage(&info.email).await.unwrap_or(0);
        if let Ok(pins) = proxy.list_pins(&info.email).await {
            data.pins
                .extend(pins.into_iter().map(PinInfo::from).map(|pin| PinData {
                    email: info.email.clone(),
                    ready: pin.state == dbus::states::READY,
                    path: pin.path,
                    size: pin.size,
                    downloaded: pin.downloaded,
                }));
        }
        data.queue_length += proxy.queue_length(&info.email).await.unwrap_or(0);
        data.accounts.push(account);
    }
    if let Ok(rows) = proxy.transfers().await {
        data.transfers = rows
            .into_iter()
            .map(TransferInfo::from)
            .map(|t| TransferData {
                paused: data.accounts.iter().any(|a| a.email == t.email && a.paused),
                email: t.email,
                path: t.path,
                up: t.direction == "up",
                done: t.done,
                total: t.total,
                speed: u64::try_from(t.speed).unwrap_or(0),
            })
            .collect();
    }
    if let Ok(rows) = proxy.recent_activity(RECENT_LIMIT).await {
        data.activity = rows
            .into_iter()
            .map(ActivityInfo::from)
            .filter_map(|a| {
                let time = DateTime::parse_from_rfc3339(&a.time).ok()?;
                Some(ActivityData {
                    time: time.with_timezone(&Local),
                    email: a.email,
                    path: a.path,
                    action: a.action,
                    state: a.state,
                })
            })
            .collect();
    }
    if let Ok((used, limit, pinned)) = proxy.cache_usage().await {
        data.cache_used = used;
        data.cache_limit = limit;
        data.pinned_total = pinned;
    }
    data
}

/// The accounts of `config.toml`, flagged as unreachable, when `zyncd` is not running.
fn offline_data(paths: &Paths) -> Data {
    let config = Config::load(&paths.config_file()).unwrap_or_default();
    let docs_default = config.defaults.docs_mode;
    let accounts = config
        .accounts
        .iter()
        .map(|account| AccountData {
            email: account.email.as_str().to_owned(),
            mount: account.mount_point.display().to_string(),
            state: "error".to_owned(),
            error_code: "daemon_down".to_owned(),
            paused: account.paused,
            docs_mode: account
                .docs_mode
                .unwrap_or(docs_default)
                .as_str()
                .to_owned(),
            ..AccountData::default()
        })
        .collect();
    Data {
        daemon_running: false,
        accounts,
        cache_limit: config.defaults.cache_limit_bytes(),
        settings: config.defaults,
        ..Data::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_names_become_codes() {
        let name = |n: &str| {
            zbus::Error::MethodError(
                zbus::names::OwnedErrorName::try_from(n).unwrap(),
                None,
                zbus::message::Message::method_call("/a", "b")
                    .unwrap()
                    .build(&())
                    .unwrap(),
            )
        };
        assert_eq!(
            error_code(&name("org.zync.Daemon1.Error.UnsyncedChanges")),
            "UnsyncedChanges"
        );
        assert_eq!(
            error_code(&name("org.freedesktop.DBus.Error.ServiceUnknown")),
            "daemon_down"
        );
        assert_eq!(
            error_code(&name("org.freedesktop.DBus.Error.Spawn.ChildExited")),
            "daemon_down"
        );
        let fdo = zbus::Error::FDO(Box::new(zbus::fdo::Error::SpawnChildExited(
            "exit 1".into(),
        )));
        assert_eq!(error_code(&fdo), "daemon_down");
    }

    #[test]
    fn without_the_daemon_the_config_accounts_show() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        std::fs::create_dir_all(paths.config_dir()).unwrap();
        std::fs::write(
            paths.config_file(),
            "[[accounts]]\nemail = \"a@b.c\"\nmount_point = \"/home/a/Google Drive/a@b.c\"\n",
        )
        .unwrap();
        let data = offline_data(&paths);
        assert!(!data.daemon_running);
        assert_eq!(data.accounts[0].email, "a@b.c");
        assert_eq!(data.accounts[0].error_code, "daemon_down");
        assert_eq!(data.accounts[0].docs_mode, "shortcut");
    }
}
