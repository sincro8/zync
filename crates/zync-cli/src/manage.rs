//! `zync pause`, `zync resume` and `zync logout`: through the daemon.

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;
use crate::session::parse_email;

pub async fn set_paused(ctx: &Context, email: &str, paused: bool) -> Result<(), Failure> {
    let email = parse_email(ctx, email)?;
    let proxy = daemon::require(ctx).await?;
    proxy
        .set_paused(email.as_str(), paused)
        .await
        .map_err(|err| Failure::daemon(ctx, err))?;
    let template = if paused {
        ctx.msg.paused_msg
    } else {
        ctx.msg.resumed_msg
    };
    println!("{}", fill(template, &[("email", email.as_str())]));
    Ok(())
}

pub async fn logout(ctx: &Context, email: &str) -> Result<(), Failure> {
    let email = parse_email(ctx, email)?;
    let proxy = daemon::require(ctx).await?;
    proxy
        .remove_account(email.as_str())
        .await
        .map_err(|err| Failure::daemon(ctx, err))?;
    println!("{}", fill(ctx.msg.logged_out, &[("email", email.as_str())]));
    Ok(())
}
