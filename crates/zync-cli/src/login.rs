//! `zync login`: OAuth in the browser, tokens in the keyring, account in config.toml. With
//! `zyncd` running the sign-in goes through it (`AddAccount`) and the account is mounted at
//! once; without it, the CLI signs in on its own.

use std::sync::Arc;
use std::time::Duration;

use futures_util::StreamExt;
use zync_core::dbus::{AccountInfo, Daemon1Proxy, codes};

use zync_core::Email;
use zync_core::auth::{
    LOGIN_TIMEOUT, OAuthClient, OAuthEndpoints, StaticTokenProvider, SystemTokenStore,
    TokenLocation, TokenStore,
};
use zync_core::drive::DriveClient;
use zync_core::fmt;

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;

pub async fn run(ctx: &Context, no_browser: bool) -> Result<(), Failure> {
    if let Some(proxy) = daemon::find().await {
        return through_daemon(ctx, &proxy, no_browser).await;
    }
    standalone(ctx, no_browser).await?;
    println!("{}", ctx.msg.login_daemon_down);
    Ok(())
}

fn show_link(ctx: &Context, url: &str, no_browser: bool) {
    let msg = ctx.msg;
    if !no_browser {
        println!("{}", msg.opening_browser);
    }
    println!("{}\n\n  {url}\n", msg.open_link);
    if !no_browser && let Err(err) = open::that_detached(url) {
        tracing::debug!(%err, "could not open the browser");
        eprintln!("{}", msg.browser_failed);
    }
    println!("{}", msg.scope_hint);
    println!("{}", msg.waiting);
}

/// The daemon runs the sign-in; its signals say how it ended.
async fn through_daemon(
    ctx: &Context,
    proxy: &Daemon1Proxy<'_>,
    no_browser: bool,
) -> Result<(), Failure> {
    let msg = ctx.msg;
    let daemon_err = |err| Failure::daemon(ctx, err);
    let mut added_signals = proxy.receive_account_added().await.map_err(daemon_err)?;
    let mut error_signals = proxy.receive_error_raised().await.map_err(daemon_err)?;
    let url = proxy.add_account().await.map_err(daemon_err)?;
    show_link(ctx, &url, no_browser);
    let added = async {
        let signal = added_signals.next().await;
        match signal.and_then(|signal| signal.args().ok().map(|a| a.email.to_owned())) {
            Some(email) => Ok(email),
            None => Err((codes::LOGIN_FAILED.to_owned(), String::new())),
        }
    };
    let failure = async {
        while let Some(signal) = error_signals.next().await {
            if let Ok(args) = signal.args()
                && args.email.is_empty()
            {
                let detail = args.args.get("detail").cloned().unwrap_or_default();
                return (args.code.to_owned(), detail);
            }
        }
        (codes::LOGIN_FAILED.to_owned(), String::new())
    };
    let outcome = tokio::select! {
        added = added => added,
        failure = failure => Err(failure),
        _ = tokio::signal::ctrl_c() => {
            let _ = proxy.cancel_add_account().await;
            return Err(Failure::Cancelled);
        }
        () = tokio::time::sleep(LOGIN_TIMEOUT + Duration::from_secs(30)) => {
            Err((codes::LOGIN_TIMEOUT.to_owned(), String::new()))
        }
    };
    match outcome {
        Ok(email) => {
            let mount = proxy
                .list_accounts()
                .await
                .map_err(daemon_err)?
                .into_iter()
                .map(AccountInfo::from)
                .find(|account| account.email == email)
                .map(|account| account.mount_point)
                .unwrap_or_default();
            println!(
                "\n{}",
                fill(msg.account_ready, &[("email", &email), ("mount", &mount)])
            );
            Ok(())
        }
        Err((code, detail)) => Err(Failure::login(ctx, &code, &detail)),
    }
}

async fn standalone(ctx: &Context, no_browser: bool) -> Result<(), Failure> {
    let msg = ctx.msg;
    let credentials = ctx
        .config
        .oauth_credentials()
        .map_err(|err| Failure::config(ctx, err))?;
    let oauth = OAuthClient::new(credentials, OAuthEndpoints::google())
        .map_err(|err| Failure::auth(ctx, err, None))?;
    let pending = oauth
        .start(ctx.lang)
        .await
        .map_err(|err| Failure::auth(ctx, err, None))?;
    let url = pending.url().to_string();
    show_link(ctx, &url, no_browser);

    let tokens = tokio::select! {
        result = pending.complete(LOGIN_TIMEOUT) => result.map_err(|err| Failure::auth(ctx, err, None))?,
        _ = tokio::signal::ctrl_c() => return Err(Failure::Cancelled),
    };

    let drive = DriveClient::new(Arc::new(StaticTokenProvider::new(
        tokens.access_token.clone(),
    )))
    .map_err(|err| Failure::drive(ctx, err, None))?;
    let about = drive
        .about()
        .await
        .map_err(|err| Failure::drive(ctx, err, None))?;
    let email = Email::parse(&about.user.email_address).map_err(|_| {
        Failure::User(fill(
            msg.err_invalid_email,
            &[("email", &about.user.email_address)],
        ))
    })?;

    let store = SystemTokenStore::system(&ctx.paths);
    let location = {
        let email = email.clone();
        tokio::task::spawn_blocking(move || store.save(&email, &tokens)).await??
    };

    let mut config = ctx.config.clone();
    let added = config.add_account(&email, &ctx.paths);
    if added {
        config
            .save(&ctx.paths.config_file())
            .map_err(|err| Failure::config(ctx, err))?;
    }

    let name = about.user.display_name.as_deref().unwrap_or(email.as_str());
    println!(
        "\n{}",
        fill(msg.signed_in, &[("name", name), ("email", email.as_str())])
    );
    let quota = &about.storage_quota;
    let used = fmt::bytes(quota.usage.unwrap_or(0), ctx.lang);
    match quota.limit {
        Some(limit) => {
            let total = fmt::bytes(limit, ctx.lang);
            println!("{}", fill(msg.quota, &[("used", &used), ("total", &total)]));
        }
        None => println!("{}", fill(msg.quota_unlimited, &[("used", &used)])),
    }
    match location {
        TokenLocation::SecretService => println!("{}", msg.saved_keyring),
        TokenLocation::File(path) => {
            println!(
                "{}",
                fill(msg.saved_file, &[("path", &path.display().to_string())])
            );
        }
    }
    if added {
        let mount = ctx.paths.default_mount_point(&email).display().to_string();
        let config = ctx.paths.config_file().display().to_string();
        println!(
            "{}",
            fill(msg.account_added, &[("config", &config), ("mount", &mount)])
        );
    } else {
        println!("{}", msg.account_known);
    }
    Ok(())
}
