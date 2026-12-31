//! `zync accounts` and `zync status`.

use std::collections::BTreeMap;

use serde_json::json;
use zync_core::dbus::{AccountInfo, TransferInfo};
use zync_core::fmt;

use crate::Context;
use crate::daemon::{self, code_label, state_label};
use crate::failure::Failure;
use crate::messages::fill;

fn state_text(ctx: &Context, account: &AccountInfo) -> String {
    let state = state_label(ctx.msg, &account.state);
    match code_label(ctx.msg, &account.error_code) {
        Some(detail) => format!("{state} ({detail})"),
        None => state.to_owned(),
    }
}

fn print_table(rows: &[(String, String, String)]) {
    let email_width = rows
        .iter()
        .map(|(email, ..)| email.chars().count())
        .max()
        .unwrap_or(0);
    let state_width = rows
        .iter()
        .map(|(_, state, _)| state.chars().count())
        .max()
        .unwrap_or(0);
    for (email, state, mount) in rows {
        println!("{email:email_width$}  {state:state_width$}  {mount}");
    }
}

pub async fn accounts(ctx: &Context) -> Result<(), Failure> {
    let rows: Vec<(String, String, String)> = match daemon::find().await {
        Some(proxy) => proxy
            .list_accounts()
            .await
            .map_err(|err| Failure::daemon(ctx, err))?
            .into_iter()
            .map(AccountInfo::from)
            .map(|account| {
                let state = state_text(ctx, &account);
                (account.email, state, account.mount_point)
            })
            .collect(),
        None => ctx
            .config
            .accounts
            .iter()
            .map(|account| {
                (
                    account.email.to_string(),
                    ctx.msg.state_stopped.to_owned(),
                    account.mount_point.display().to_string(),
                )
            })
            .collect(),
    };
    if rows.is_empty() {
        println!("{}", ctx.msg.no_accounts);
    } else {
        print_table(&rows);
    }
    Ok(())
}

pub async fn status(ctx: &Context, as_json: bool) -> Result<(), Failure> {
    let proxy = daemon::require(ctx).await?;
    let accounts: Vec<AccountInfo> = proxy
        .list_accounts()
        .await
        .map_err(|err| Failure::daemon(ctx, err))?
        .into_iter()
        .map(Into::into)
        .collect();
    let transfers: Vec<TransferInfo> = proxy
        .transfers()
        .await
        .map_err(|err| Failure::daemon(ctx, err))?
        .into_iter()
        .map(Into::into)
        .collect();
    if as_json {
        let accounts: Vec<_> = accounts
            .iter()
            .map(|a| {
                json!({
                    "email": a.email, "mount_point": a.mount_point, "state": a.state,
                    "paused": a.paused, "error": a.error_code,
                })
            })
            .collect();
        let transfers: Vec<_> = transfers
            .iter()
            .map(|t| {
                json!({
                    "email": t.email, "path": t.path, "direction": t.direction,
                    "done": t.done, "total": t.total, "speed": t.speed,
                })
            })
            .collect();
        let report = json!({"accounts": accounts, "transfers": transfers});
        println!("{}", serde_json::to_string_pretty(&report)?);
        return Ok(());
    }
    if accounts.is_empty() {
        println!("{}", ctx.msg.no_accounts);
        return Ok(());
    }
    let mut by_account: BTreeMap<&str, Vec<&TransferInfo>> = BTreeMap::new();
    for transfer in &transfers {
        by_account
            .entry(&transfer.email)
            .or_default()
            .push(transfer);
    }
    for account in &accounts {
        println!(
            "{}  {}  {}",
            account.email,
            state_text(ctx, account),
            account.mount_point
        );
        for transfer in by_account.get(account.email.as_str()).into_iter().flatten() {
            let direction = if transfer.direction == "up" {
                ctx.msg.uploading
            } else {
                ctx.msg.downloading
            };
            let speed = u64::try_from(transfer.speed).unwrap_or(0);
            println!(
                "{}",
                fill(
                    ctx.msg.transfer_line,
                    &[
                        ("direction", direction),
                        ("path", &transfer.path),
                        ("done", &fmt::bytes(transfer.done, ctx.lang)),
                        ("total", &fmt::bytes(transfer.total, ctx.lang)),
                        ("speed", &fmt::bytes(speed, ctx.lang)),
                    ]
                )
            );
        }
    }
    Ok(())
}
