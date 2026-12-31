//! OAuth client: authorization URL with PKCE, code exchange and refresh.
//!
//! `oauth2` builds and parses the requests; the HTTP goes through our `reqwest` (0.13) with
//! retries on 5xx and network errors (`docs/06-google-oauth.md`).

use std::future::Future;
use std::net::Ipv4Addr;
use std::pin::Pin;
use std::time::Duration;

use oauth2::basic::{BasicClient, BasicErrorResponse, BasicErrorResponseType, BasicTokenResponse};
use oauth2::{
    AsyncHttpClient, AuthType, AuthUrl, AuthorizationCode, ClientId, ClientSecret, CsrfToken,
    EndpointNotSet, EndpointSet, HttpRequest, HttpResponse, PkceCodeChallenge, PkceCodeVerifier,
    RedirectUrl, RefreshToken, RequestTokenError, Scope, TokenResponse, TokenUrl,
};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use tokio::task::JoinHandle;
use url::Url;

use super::{AuthError, DRIVE_SCOPE, SCOPES, Secret, Tokens, callback};
use crate::config::OAuthCredentials;
use crate::i18n::Lang;
use crate::retry::RetryPolicy;
use crate::time::now_unix;

type GoogleClient =
    BasicClient<EndpointSet, EndpointNotSet, EndpointNotSet, EndpointNotSet, EndpointSet>;

/// Used when the token response has no `expires_in`.
const DEFAULT_TOKEN_TTL_SECS: i64 = 3600;
const HTTP_TIMEOUT: Duration = Duration::from_secs(30);
/// Revoking is best effort and someone is waiting for the account to go away.
const REVOKE_TIMEOUT: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OAuthEndpoints {
    pub auth_url: Url,
    pub token_url: Url,
    pub revoke_url: Url,
}

impl OAuthEndpoints {
    pub fn google() -> Self {
        // Both strings are constant, valid URLs.
        Self {
            auth_url: Url::parse("https://accounts.google.com/o/oauth2/v2/auth")
                .expect("constant URL"),
            token_url: Url::parse("https://oauth2.googleapis.com/token").expect("constant URL"),
            revoke_url: Url::parse("https://oauth2.googleapis.com/revoke").expect("constant URL"),
        }
    }
}

#[derive(Clone)]
pub struct OAuthClient {
    credentials: OAuthCredentials,
    endpoints: OAuthEndpoints,
    http: reqwest::Client,
    retry: RetryPolicy,
}

impl std::fmt::Debug for OAuthClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OAuthClient")
            .field("credentials", &self.credentials)
            .field("endpoints", &self.endpoints)
            .finish_non_exhaustive()
    }
}

impl OAuthClient {
    pub fn new(
        credentials: OAuthCredentials,
        endpoints: OAuthEndpoints,
    ) -> Result<Self, AuthError> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("zync/", env!("CARGO_PKG_VERSION")))
            .timeout(HTTP_TIMEOUT)
            // The token endpoint must never redirect (oauth2 recommendation against SSRF).
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|err| AuthError::Http(err.to_string()))?;
        Ok(Self {
            credentials,
            endpoints,
            http,
            retry: RetryPolicy::default(),
        })
    }

    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// Binds the loopback listener and builds the authorization URL. The caller opens the
    /// URL in the browser and then awaits [`PendingAuth::complete`].
    pub async fn start(&self, lang: Lang) -> Result<PendingAuth, AuthError> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .map_err(AuthError::Listener)?;
        let port = listener.local_addr().map_err(AuthError::Listener)?.port();
        let redirect = RedirectUrl::new(format!("http://127.0.0.1:{port}/callback"))
            .map_err(|err| AuthError::Url(err.to_string()))?;
        let (challenge, verifier) = PkceCodeChallenge::new_random_sha256();
        let (url, csrf) = self
            .client()
            .set_redirect_uri(redirect.clone())
            .authorize_url(CsrfToken::new_random)
            .add_scopes(SCOPES.iter().map(|scope| Scope::new((*scope).to_owned())))
            .set_pkce_challenge(challenge)
            .add_extra_param("access_type", "offline")
            .add_extra_param("prompt", "consent")
            .url();
        let (tx, rx) = oneshot::channel();
        let task = tokio::spawn(callback::serve(listener, csrf.secret().clone(), lang, tx));
        tracing::debug!(port, "sign-in listener ready");
        Ok(PendingAuth {
            url,
            redirect,
            verifier,
            rx,
            oauth: self.clone(),
            _listener: AbortOnDrop(task),
        })
    }

    /// Exchanges a refresh token for a new access token. Google usually returns no new
    /// refresh token; the current one is kept.
    pub async fn refresh(&self, refresh_token: &Secret) -> Result<Tokens, AuthError> {
        let token = RefreshToken::new(refresh_token.expose().to_owned());
        let response = self
            .client()
            .exchange_refresh_token(&token)
            .request_async(&Transport(self))
            .await
            .map_err(|err| map_token_error(err, true))?;
        let refresh = response
            .refresh_token()
            .map_or_else(|| refresh_token.expose().to_owned(), |t| t.secret().clone());
        Ok(tokens_from(&response, refresh))
    }

    /// Withdraws the access the user gave: Google drops every token of this OAuth client for
    /// the account. One short attempt. A token Google no longer knows counts as revoked.
    pub async fn revoke(&self, refresh_token: &Secret) -> Result<(), AuthError> {
        let response = self
            .http
            .post(self.endpoints.revoke_url.clone())
            .timeout(REVOKE_TIMEOUT)
            .form(&[("token", refresh_token.expose())])
            .send()
            .await
            .map_err(|err| AuthError::Http(err.without_url().to_string()))?;
        let status = response.status();
        if status.is_success() {
            return Ok(());
        }
        let body = response.text().await.unwrap_or_default();
        if status == reqwest::StatusCode::BAD_REQUEST && body.contains("invalid_token") {
            return Ok(());
        }
        Err(AuthError::Http(format!("HTTP {}", status.as_u16())))
    }

    async fn exchange_code(
        &self,
        code: String,
        verifier: PkceCodeVerifier,
        redirect: RedirectUrl,
    ) -> Result<Tokens, AuthError> {
        let response = self
            .client()
            .set_redirect_uri(redirect)
            .exchange_code(AuthorizationCode::new(code))
            .set_pkce_verifier(verifier)
            .request_async(&Transport(self))
            .await
            .map_err(|err| map_token_error(err, false))?;
        // Google answers with the scopes actually granted; without Drive the account is useless.
        if let Some(granted) = response.scopes() {
            let granted: Vec<&str> = granted.iter().map(|scope| scope.as_str()).collect();
            tracing::debug!(?granted, "granted scopes");
            if !granted.contains(&DRIVE_SCOPE) {
                return Err(AuthError::ScopeNotGranted);
            }
        }
        let refresh = response
            .refresh_token()
            .ok_or(AuthError::MissingRefreshToken)?;
        Ok(tokens_from(&response, refresh.secret().clone()))
    }

    fn client(&self) -> GoogleClient {
        BasicClient::new(ClientId::new(self.credentials.client_id.clone()))
            .set_client_secret(ClientSecret::new(self.credentials.client_secret.clone()))
            .set_auth_uri(AuthUrl::from_url(self.endpoints.auth_url.clone()))
            .set_token_uri(TokenUrl::from_url(self.endpoints.token_url.clone()))
            // Google documents client_id/client_secret in the form body for installed apps.
            .set_auth_type(AuthType::RequestBody)
    }

    /// HTTP transport for `oauth2`, retrying 5xx responses and network errors.
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, TransportError> {
        let (parts, body) = request.into_parts();
        let url = parts.uri.to_string();
        let mut attempt = 1;
        loop {
            let sent = self
                .http
                .request(parts.method.clone(), &url)
                .headers(parts.headers.clone())
                .body(body.clone())
                .send()
                .await;
            let failure = match sent {
                Ok(response) if response.status().is_server_error() => {
                    TransportError::Status(response.status().as_u16())
                }
                Ok(response) => return to_http_response(response).await,
                Err(err) => TransportError::Network(err),
            };
            if attempt >= self.retry.max_attempts {
                return Err(failure);
            }
            let delay = self.retry.delay(attempt);
            tracing::warn!(attempt, delay_ms = delay.as_millis(), error = %failure, "token endpoint request failed; retrying");
            tokio::time::sleep(delay).await;
            attempt += 1;
        }
    }
}

/// HTTP client handed to `oauth2`. A named type instead of a closure keeps the futures
/// `Send` (closures returning borrowed futures trip over higher-ranked lifetimes).
struct Transport<'a>(&'a OAuthClient);

type TransportFuture<'c> =
    Pin<Box<dyn Future<Output = Result<HttpResponse, TransportError>> + Send + 'c>>;

impl<'c> AsyncHttpClient<'c> for Transport<'_> {
    type Error = TransportError;
    type Future = TransportFuture<'c>;

    fn call(&'c self, request: HttpRequest) -> Self::Future {
        Box::pin(self.0.send(request))
    }
}

/// A sign-in waiting for the browser. Dropping it stops the loopback listener.
pub struct PendingAuth {
    url: Url,
    redirect: RedirectUrl,
    verifier: PkceCodeVerifier,
    rx: oneshot::Receiver<Result<String, AuthError>>,
    oauth: OAuthClient,
    _listener: AbortOnDrop,
}

impl PendingAuth {
    /// Authorization URL to open in the browser (also what "Copiar link" copies).
    pub fn url(&self) -> &Url {
        &self.url
    }

    /// Waits for the browser to come back (up to `timeout`) and exchanges the code.
    pub async fn complete(self, timeout: Duration) -> Result<Tokens, AuthError> {
        let Self {
            rx,
            verifier,
            redirect,
            oauth,
            _listener,
            ..
        } = self;
        let code = match tokio::time::timeout(timeout, rx).await {
            Err(_) => return Err(AuthError::Timeout),
            Ok(Err(_)) => return Err(AuthError::Aborted),
            Ok(Ok(result)) => result?,
        };
        drop(_listener);
        oauth.exchange_code(code, verifier, redirect).await
    }
}

struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug, thiserror::Error)]
enum TransportError {
    #[error("network error: {0}")]
    Network(#[from] reqwest::Error),
    #[error("HTTP {0}")]
    Status(u16),
}

async fn to_http_response(response: reqwest::Response) -> Result<HttpResponse, TransportError> {
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.bytes().await?.to_vec();
    let mut out = HttpResponse::new(body);
    *out.status_mut() = status;
    *out.headers_mut() = headers;
    Ok(out)
}

fn map_token_error(
    err: RequestTokenError<TransportError, BasicErrorResponse>,
    refreshing: bool,
) -> AuthError {
    match err {
        RequestTokenError::ServerResponse(response) => {
            if refreshing && *response.error() == BasicErrorResponseType::InvalidGrant {
                AuthError::NeedsReauth
            } else {
                AuthError::Rejected {
                    code: response.error().to_string(),
                    description: response.error_description().cloned(),
                }
            }
        }
        RequestTokenError::Request(err) => AuthError::Http(err.to_string()),
        RequestTokenError::Parse(err, _) => AuthError::InvalidResponse(err.to_string()),
        RequestTokenError::Other(message) => AuthError::InvalidResponse(message),
    }
}

fn tokens_from(response: &BasicTokenResponse, refresh_token: String) -> Tokens {
    let ttl = response
        .expires_in()
        .and_then(|ttl| i64::try_from(ttl.as_secs()).ok())
        .unwrap_or(DEFAULT_TOKEN_TTL_SECS);
    Tokens {
        refresh_token: Secret::new(refresh_token),
        access_token: Secret::new(response.access_token().secret().clone()),
        expires_at: now_unix().saturating_add(ttl),
    }
}
