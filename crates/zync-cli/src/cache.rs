//! `zync cache clear`: removes what is cached for an account, keeping offline files.

use zync_core::fmt;

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;
use crate::session::{open_account, parse_email};

/// Through the daemon when it runs: it knows which files are open.
pub async fn clear(ctx: &Context, email: &str) -> Result<(), Failure> {
    let (freed, pinned) = match daemon::find().await {
        Some(proxy) => {
            let email = parse_email(ctx, email)?;
            proxy
                .clear_cache(email.as_str())
                .await
                .map_err(|err| Failure::daemon(ctx, err))?
        }
        None => {
            let (account, _) = open_account(ctx, email).await?;
            let report = account.content.clear()?;
            (report.freed, report.pinned)
        }
    };
    let freed = fmt::bytes(freed, ctx.lang);
    let pinned = fmt::bytes(pinned, ctx.lang);
    println!(
        "{}",
        fill(
            ctx.msg.cache_cleared,
            &[("freed", &freed), ("pinned", &pinned)]
        )
    );
    Ok(())
}
