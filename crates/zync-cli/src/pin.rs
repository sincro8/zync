//! `zync pin` / `zync unpin`: records which folders stay offline. The daemon downloads
//! them on its next pass (`reconcile_pins`), so this works whether it is running or not.

use zync_core::account::PathError;
use zync_core::mounts::is_mount_point;

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;
use crate::session::{account_relative, open_account, parse_email};

pub async fn run(ctx: &Context, email: &str, path: &str, pin: bool) -> Result<(), Failure> {
    if let Some(proxy) = daemon::find().await {
        return through_daemon(ctx, &proxy, email, path, pin).await;
    }
    let msg = ctx.msg;
    let (account, config) = open_account(ctx, email).await?;
    let relative = account_relative(ctx, path, &config.mount_point)?;
    let node = account
        .resolve_path(&relative)
        .await
        .map_err(|err| match err {
            PathError::NotFound(_) | PathError::NotADirectory(_) => {
                Failure::User(fill(msg.err_path_not_found, &[("path", &relative)]))
            }
            PathError::Sync(err) => Failure::sync(ctx, err, Some(&account.email)),
        })?;
    let shown = account.store.path_of(node.inode)?.unwrap_or(relative);
    if pin {
        let template = if account.store.add_pin(node.inode)? {
            msg.pinned
        } else {
            msg.already_pinned
        };
        println!("{}", fill(template, &[("path", &shown)]));
        if !is_mount_point(&config.mount_point).unwrap_or(false) {
            println!("{}", msg.daemon_down);
        }
    } else if account.store.remove_pin(node.inode)? {
        println!("{}", fill(msg.unpinned, &[("path", &shown)]));
    } else {
        return Err(Failure::User(fill(msg.err_not_pinned, &[("path", &shown)])));
    }
    Ok(())
}

/// The daemon resolves the path and downloads at once.
async fn through_daemon(
    ctx: &Context,
    proxy: &zync_core::dbus::Daemon1Proxy<'_>,
    email: &str,
    path: &str,
    pin: bool,
) -> Result<(), Failure> {
    let msg = ctx.msg;
    let email = parse_email(ctx, email)?;
    let config = ctx
        .config
        .account(&email)
        .ok_or_else(|| Failure::User(fill(msg.err_no_account, &[("email", email.as_str())])))?;
    let relative = account_relative(ctx, path, &config.mount_point)?;
    if pin {
        let added = proxy
            .pin(email.as_str(), &relative)
            .await
            .map_err(|err| Failure::daemon(ctx, err))?;
        let template = if added {
            msg.pinned
        } else {
            msg.already_pinned
        };
        println!("{}", fill(template, &[("path", &relative)]));
    } else {
        proxy
            .unpin(email.as_str(), &relative)
            .await
            .map_err(|err| Failure::daemon(ctx, err))?;
        println!("{}", fill(msg.unpinned, &[("path", &relative)]));
    }
    Ok(())
}
