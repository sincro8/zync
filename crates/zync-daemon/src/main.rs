//! `zyncd`: mounts every account of `config.toml`, syncs them (remote changes, offline
//! folders, the upload queue) and serves `org.zync.Daemon1` on the session bus for the CLI
//! and the tray (`docs/02-arquitetura.md`, ADR 0011). Started by `zync.service`
//! (`systemctl --user`); one instance per user.

use std::process::ExitCode;
use std::sync::Arc;

use anyhow::Context;
use tokio::signal::unix::{SignalKind, signal};
use zync_core::account::UPLOAD_DELAY;
use zync_core::auth::{OAuthEndpoints, SystemTokenStore};
use zync_core::config::Config;
use zync_core::drive::DriveOptions;
use zync_core::paths::Paths;
use zync_daemon::{Daemon, DaemonOptions, lock, logging, service};

#[tokio::main]
async fn main() -> ExitCode {
    logging::init();
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            tracing::error!("{err:#}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> anyhow::Result<()> {
    let paths = Paths::from_env()?;
    let _lock = lock::acquire(&paths.lock_file())?;
    let config = Config::load(&paths.config_file())?;
    let options = DaemonOptions {
        tokens: Arc::new(SystemTokenStore::system(&paths)),
        drive: DriveOptions::default(),
        oauth: OAuthEndpoints::google(),
        upload_delay: UPLOAD_DELAY,
    };
    let daemon = Daemon::new(paths, config, options);
    // Registered before mounting, so a signal that arrives meanwhile is not lost.
    let mut terminate = signal(SignalKind::terminate())?;
    let connection = service::serve(Arc::clone(&daemon), None)
        .await
        .context("could not publish org.zync.Daemon1")?;
    daemon.attach_bus(connection.clone());
    daemon.start_all().await;
    let monitor = tokio::spawn(Arc::clone(&daemon).monitor());
    tracing::info!("ready");

    tokio::select! {
        _ = terminate.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
        () = daemon.quit_requested() => {}
    }
    tracing::info!("stopping; unmounting");
    monitor.abort();
    daemon.shutdown().await;
    drop(connection);
    tracing::info!("stopped");
    Ok(())
}
