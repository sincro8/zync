//! Access tokens for API calls, refreshed automatically.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use tokio::sync::Mutex;

use super::{AuthError, BoxFuture, OAuthClient, Secret, TokenStore, Tokens};
use crate::Email;
use crate::time::now_unix;

/// Refresh when the access token expires in less than this.
pub const REFRESH_MARGIN: Duration = Duration::from_secs(60);

/// Source of bearer tokens for the Drive client (object safe, hence the boxed futures).
pub trait AuthProvider: Send + Sync {
    /// A valid access token.
    fn access_token(&self) -> BoxFuture<'_, Result<Secret, AuthError>>;
    /// Called after a 401: if `rejected` is still the current token, the next
    /// [`AuthProvider::access_token`] refreshes it.
    fn invalidate<'a>(&'a self, rejected: &'a Secret) -> BoxFuture<'a, ()>;
}

/// A fixed token, e.g. right after the code exchange, before the e-mail is known.
#[derive(Debug, Clone)]
pub struct StaticTokenProvider(Secret);

impl StaticTokenProvider {
    pub fn new(token: Secret) -> Self {
        Self(token)
    }
}

impl AuthProvider for StaticTokenProvider {
    fn access_token(&self) -> BoxFuture<'_, Result<Secret, AuthError>> {
        Box::pin(async move { Ok(self.0.clone()) })
    }

    fn invalidate<'a>(&'a self, _rejected: &'a Secret) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// An account whose credentials are gone (never saved, or deleted from the keyring): every
/// call asks for a new sign-in. The daemon still mounts it, so cached files stay readable.
#[derive(Debug, Clone, Copy, Default)]
pub struct SignedOutProvider;

impl AuthProvider for SignedOutProvider {
    fn access_token(&self) -> BoxFuture<'_, Result<Secret, AuthError>> {
        Box::pin(async { Err(AuthError::NeedsReauth) })
    }

    fn invalidate<'a>(&'a self, _rejected: &'a Secret) -> BoxFuture<'a, ()> {
        Box::pin(async {})
    }
}

/// Tokens of one account. A single refresh runs at a time; concurrent callers wait for it.
/// A rejected refresh token (`invalid_grant`) marks the account as needing a new sign-in.
pub struct OAuthProvider {
    email: Email,
    oauth: OAuthClient,
    store: Arc<dyn TokenStore>,
    state: Mutex<TokenState>,
    needs_reauth: AtomicBool,
}

/// What the refresh lock guards.
struct TokenState {
    tokens: Tokens,
    /// The last refresh that could not reach Google: callers in the next
    /// [`REFRESH_RETRY_AFTER`] get its error at once instead of queueing for new attempts.
    /// Only written on that failure: a refresh starts only once the entry is gone or older
    /// than [`REFRESH_RETRY_AFTER`], so an entry left behind by a later outcome is never seen.
    refresh_failed: Option<(Instant, String)>,
}

impl TokenState {
    fn recent_refresh_failure(&self) -> Option<String> {
        self.refresh_failed
            .as_ref()
            .filter(|(at, _)| at.elapsed() < REFRESH_RETRY_AFTER)
            .map(|(_, message)| message.clone())
    }
}

/// After a refresh fails to reach Google (offline), how long new callers fail at once.
const REFRESH_RETRY_AFTER: Duration = Duration::from_secs(15);

impl OAuthProvider {
    pub fn new(
        email: Email,
        tokens: Tokens,
        oauth: OAuthClient,
        store: Arc<dyn TokenStore>,
    ) -> Self {
        Self {
            email,
            oauth,
            store,
            state: Mutex::new(TokenState {
                tokens,
                refresh_failed: None,
            }),
            needs_reauth: AtomicBool::new(false),
        }
    }

    pub fn email(&self) -> &Email {
        &self.email
    }

    pub fn needs_reauth(&self) -> bool {
        self.needs_reauth.load(Ordering::SeqCst)
    }

    async fn current(&self) -> Result<Secret, AuthError> {
        if self.needs_reauth() {
            return Err(AuthError::NeedsReauth);
        }
        let mut state = self.state.lock().await;
        if !state.tokens.expires_within(REFRESH_MARGIN, now_unix()) {
            return Ok(state.tokens.access_token.clone());
        }
        if let Some(message) = state.recent_refresh_failure() {
            return Err(AuthError::Http(message));
        }
        tracing::debug!(email = %self.email, "refreshing the access token");
        match self.oauth.refresh(&state.tokens.refresh_token).await {
            Ok(fresh) => {
                state.tokens = fresh.clone();
                self.persist(fresh).await;
                Ok(state.tokens.access_token.clone())
            }
            Err(AuthError::NeedsReauth) => {
                self.needs_reauth.store(true, Ordering::SeqCst);
                tracing::error!("refresh token rejected; the account must sign in again");
                Err(AuthError::NeedsReauth)
            }
            Err(AuthError::Http(message)) => {
                state.refresh_failed = Some((Instant::now(), message.clone()));
                Err(AuthError::Http(message))
            }
            Err(err) => Err(err),
        }
    }

    async fn persist(&self, tokens: Tokens) {
        let store = Arc::clone(&self.store);
        let email = self.email.clone();
        match tokio::task::spawn_blocking(move || store.save(&email, &tokens)).await {
            Ok(Ok(_)) => {}
            Ok(Err(err)) => tracing::warn!(%err, "could not save the refreshed tokens"),
            Err(err) => tracing::warn!(%err, "the token saving task failed"),
        }
    }
}

impl AuthProvider for OAuthProvider {
    fn access_token(&self) -> BoxFuture<'_, Result<Secret, AuthError>> {
        Box::pin(self.current())
    }

    fn invalidate<'a>(&'a self, rejected: &'a Secret) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let mut state = self.state.lock().await;
            if &state.tokens.access_token == rejected {
                state.tokens.expires_at = 0;
            }
        })
    }
}
