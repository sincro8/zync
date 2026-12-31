//! Sign-in with Google (OAuth 2.0, PKCE, loopback redirect) and token storage.
//! See `docs/06-google-oauth.md`.

mod callback;
mod oauth;
mod provider;
mod store;
mod tokens;

use std::future::Future;
use std::pin::Pin;
use std::time::Duration;

pub use oauth::{OAuthClient, OAuthEndpoints, PendingAuth};
pub use provider::{AuthProvider, OAuthProvider, SignedOutProvider, StaticTokenProvider};
pub use store::{
    FallbackTokenStore, FileTokenStore, KeyringTokenStore, SystemTokenStore, TokenLocation,
    TokenStore, TokenStoreError,
};
pub use tokens::{Secret, Tokens};

/// Full Drive access, needed for writing and for shared drives.
pub const DRIVE_SCOPE: &str = "https://www.googleapis.com/auth/drive";
/// Requested scopes; `openid email` adds the e-mail to the token response.
pub const SCOPES: [&str; 3] = [DRIVE_SCOPE, "openid", "email"];
/// How long the browser has to come back with the sign-in (`docs/06-google-oauth.md`).
pub const LOGIN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("could not start the local sign-in listener: {0}")]
    Listener(#[source] std::io::Error),
    #[error("timed out waiting for the browser sign-in")]
    Timeout,
    #[error("sign-in was refused in the browser ({0})")]
    Denied(String),
    #[error("the sign-in listener stopped before receiving a response")]
    Aborted,
    #[error("the account must sign in again (refresh token rejected)")]
    NeedsReauth,
    #[error("the token endpoint rejected the request: {code}{}", description.as_deref().map(|d| format!(" ({d})")).unwrap_or_default())]
    Rejected {
        code: String,
        description: Option<String>,
    },
    #[error("could not reach the token endpoint: {0}")]
    Http(String),
    #[error("unexpected response from the token endpoint: {0}")]
    InvalidResponse(String),
    #[error("the token response has no refresh token")]
    MissingRefreshToken,
    /// The consent screen is granular: the user can untick the Drive permission.
    #[error("the Google Drive permission was not granted on the consent screen")]
    ScopeNotGranted,
    #[error("invalid OAuth endpoint URL: {0}")]
    Url(String),
    #[error(transparent)]
    Store(#[from] TokenStoreError),
}
