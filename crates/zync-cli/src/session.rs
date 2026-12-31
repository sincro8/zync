//! Connecting to an account from the CLI: tokens from the keyring, a Drive client and,
//! for commands that touch the mount, the account database and cache.

use std::path::Path;
use std::sync::Arc;

use zync_core::Email;
use zync_core::account::{Account, AccountOptions};
use zync_core::auth::{OAuthClient, OAuthEndpoints, OAuthProvider, SystemTokenStore, TokenStore};
use zync_core::cache::CacheBudget;
use zync_core::config::AccountConfig;
use zync_core::drive::DriveClient;

use crate::Context;
use crate::failure::Failure;
use crate::messages::fill;

pub fn parse_email(ctx: &Context, raw: &str) -> Result<Email, Failure> {
    Email::parse(raw).map_err(|_| Failure::User(fill(ctx.msg.err_invalid_email, &[("email", raw)])))
}

/// A Drive client for a signed-in account.
pub async fn drive_for(ctx: &Context, email: &Email) -> Result<DriveClient, Failure> {
    let credentials = ctx
        .config
        .oauth_credentials()
        .map_err(|err| Failure::config(ctx, err))?;
    let oauth = OAuthClient::new(credentials, OAuthEndpoints::google())
        .map_err(|err| Failure::auth(ctx, err, Some(email)))?;
    let store: Arc<dyn TokenStore> = Arc::new(SystemTokenStore::system(&ctx.paths));
    let tokens = {
        let (store, email) = (Arc::clone(&store), email.clone());
        tokio::task::spawn_blocking(move || store.load(&email)).await??
    };
    let Some(tokens) = tokens else {
        return Err(not_signed_in(ctx, email));
    };
    let provider = Arc::new(OAuthProvider::new(email.clone(), tokens, oauth, store));
    DriveClient::new(provider).map_err(|err| Failure::drive(ctx, err, Some(email)))
}

fn not_signed_in(ctx: &Context, email: &Email) -> Failure {
    Failure::User(fill(
        ctx.msg.err_not_signed_in,
        &[("email", email.as_str())],
    ))
}

/// The account as the daemon sees it (same database and cache). The CLI never evicts:
/// its budget is unlimited.
pub async fn open_account(
    ctx: &Context,
    raw_email: &str,
) -> Result<(Account, AccountConfig), Failure> {
    let email = parse_email(ctx, raw_email)?;
    let config = ctx
        .config
        .account(&email)
        .cloned()
        .ok_or_else(|| not_signed_in(ctx, &email))?;
    let drive = drive_for(ctx, &email).await?;
    let options = AccountOptions {
        docs_mode: config.docs_mode.unwrap_or(ctx.config.defaults.docs_mode),
        delete_mode: ctx.config.defaults.delete_mode,
        ..AccountOptions::default()
    };
    let account = Account::open(&ctx.paths, email, drive, options, CacheBudget::unlimited())?;
    Ok((account, config))
}

/// A path relative to the account folder: as given, or cut from an absolute path inside
/// the mount point.
pub fn account_relative(ctx: &Context, input: &str, mount_point: &Path) -> Result<String, Failure> {
    let path = Path::new(input);
    if !path.is_absolute() {
        return Ok(input.to_owned());
    }
    path.strip_prefix(mount_point)
        .map(|rest| rest.to_string_lossy().into_owned())
        .map_err(|_| {
            Failure::User(fill(
                ctx.msg.err_outside_mount,
                &[
                    ("path", input),
                    ("mount", &mount_point.display().to_string()),
                ],
            ))
        })
}
