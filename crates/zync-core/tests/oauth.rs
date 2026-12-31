//! Sign-in flow and token refresh against a mock token endpoint (`docs/06-google-oauth.md`).

// Test-only crate: helpers outside #[test] functions may unwrap too.
#![allow(clippy::unwrap_used)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;
use url::Url;
use wiremock::matchers::{body_string_contains, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};
use zync_core::Email;
use zync_core::auth::{
    AuthError, AuthProvider, OAuthClient, OAuthEndpoints, OAuthProvider, PendingAuth, Secret,
    TokenLocation, TokenStore, TokenStoreError, Tokens,
};
use zync_core::config::OAuthCredentials;
use zync_core::i18n::Lang;
use zync_core::retry::RetryPolicy;

fn oauth(server: &MockServer) -> OAuthClient {
    let credentials = OAuthCredentials {
        client_id: "client-123.apps.googleusercontent.com".into(),
        client_secret: "client-secret".into(),
    };
    let endpoints = OAuthEndpoints {
        auth_url: Url::parse("https://accounts.example.test/o/oauth2/v2/auth").unwrap(),
        token_url: Url::parse(&format!("{}/token", server.uri())).unwrap(),
        revoke_url: Url::parse(&format!("{}/revoke", server.uri())).unwrap(),
    };
    OAuthClient::new(credentials, endpoints)
        .unwrap()
        .with_retry(RetryPolicy {
            max_attempts: 3,
            base_delay: Duration::from_millis(5),
            max_delay: Duration::from_millis(20),
        })
}

fn query(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

/// What the browser does after the user authorizes: GET the redirect URI.
async fn browser_returns(pending: &PendingAuth, extra: &str) -> String {
    let params = query(pending.url());
    let target = format!(
        "{}?{extra}&state={}",
        params["redirect_uri"], params["state"]
    );
    reqwest::get(target).await.unwrap().text().await.unwrap()
}

#[derive(Default)]
struct MemoryStore(Mutex<HashMap<Email, Tokens>>);

impl TokenStore for MemoryStore {
    fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError> {
        Ok(self.0.lock().unwrap().get(email).cloned())
    }
    fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError> {
        self.0.lock().unwrap().insert(email.clone(), tokens.clone());
        Ok(TokenLocation::SecretService)
    }
    fn delete(&self, email: &Email) -> Result<(), TokenStoreError> {
        self.0.lock().unwrap().remove(email);
        Ok(())
    }
}

fn email() -> Email {
    Email::parse("thiago@example.com").unwrap()
}

fn expired() -> Tokens {
    Tokens {
        refresh_token: Secret::new("refresh-1"),
        access_token: Secret::new("access-old"),
        expires_at: 0,
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[tokio::test]
async fn sign_in_flow_exchanges_the_code_with_pkce() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("grant_type=authorization_code"))
        .and(body_string_contains("code=code-from-google"))
        .and(body_string_contains("code_verifier="))
        .and(body_string_contains("client_secret=client-secret"))
        .and(body_string_contains(
            "redirect_uri=http%3A%2F%2F127.0.0.1%3A",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "access-1", "expires_in": 3599, "refresh_token": "refresh-1",
            "scope": "https://www.googleapis.com/auth/drive openid email",
            "token_type": "Bearer", "id_token": "header.payload.signature"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let oauth = oauth(&server);
    let pending = oauth.start(Lang::PtBr).await.unwrap();
    let params = query(pending.url());
    assert_eq!(params["client_id"], "client-123.apps.googleusercontent.com");
    assert_eq!(params["response_type"], "code");
    assert_eq!(params["code_challenge_method"], "S256");
    assert_eq!(params["access_type"], "offline");
    assert_eq!(params["prompt"], "consent");
    assert_eq!(
        params["scope"],
        "https://www.googleapis.com/auth/drive openid email"
    );
    assert!(params["code_challenge"].len() >= 43);
    assert!(params["state"].len() >= 16);
    let redirect = Url::parse(&params["redirect_uri"]).unwrap();
    assert_eq!(redirect.host_str(), Some("127.0.0.1"));
    assert_eq!(redirect.path(), "/callback");

    let page = browser_returns(&pending, "code=code-from-google").await;
    assert!(page.contains("Pronto, pode fechar esta aba."), "{page}");

    let tokens = pending.complete(Duration::from_secs(5)).await.unwrap();
    assert_eq!(tokens.access_token.expose(), "access-1");
    assert_eq!(tokens.refresh_token.expose(), "refresh-1");
    assert!((tokens.expires_at - (now() + 3599)).abs() <= 5);
}

#[tokio::test]
async fn refusal_in_the_browser_is_reported() {
    let server = MockServer::start().await;
    let pending = oauth(&server).start(Lang::Es).await.unwrap();
    let page = browser_returns(&pending, "error=access_denied").await;
    assert!(page.contains("Inicio de sesión cancelado."), "{page}");
    let err = pending.complete(Duration::from_secs(5)).await.unwrap_err();
    assert!(
        matches!(err, AuthError::Denied(ref reason) if reason == "access_denied"),
        "{err:?}"
    );
}

#[tokio::test]
async fn waiting_for_the_browser_times_out() {
    let server = MockServer::start().await;
    let pending = oauth(&server).start(Lang::En).await.unwrap();
    let err = pending
        .complete(Duration::from_millis(50))
        .await
        .unwrap_err();
    assert!(matches!(err, AuthError::Timeout));
}

#[tokio::test]
async fn a_code_response_without_refresh_token_is_rejected() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"access_token": "a", "expires_in": 3600, "token_type": "Bearer"}),
        ))
        .mount(&server)
        .await;
    let pending = oauth(&server).start(Lang::En).await.unwrap();
    browser_returns(&pending, "code=c").await;
    let err = pending.complete(Duration::from_secs(5)).await.unwrap_err();
    assert!(matches!(err, AuthError::MissingRefreshToken), "{err:?}");
}

/// Granular consent: the user unticked the Drive box and only `openid email` came back.
#[tokio::test]
async fn sign_in_without_the_drive_permission_is_refused() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "access_token": "a", "expires_in": 3599, "refresh_token": "r", "token_type": "Bearer",
            "scope": "openid https://www.googleapis.com/auth/userinfo.email"
        })))
        .mount(&server)
        .await;
    let pending = oauth(&server).start(Lang::En).await.unwrap();
    browser_returns(&pending, "code=c").await;
    let err = pending.complete(Duration::from_secs(5)).await.unwrap_err();
    assert!(matches!(err, AuthError::ScopeNotGranted), "{err:?}");
}

#[tokio::test]
async fn fresh_token_is_used_without_refreshing() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(500))
        .expect(0)
        .mount(&server)
        .await;

    let tokens = Tokens {
        expires_at: now() + 3600,
        ..expired()
    };
    let provider = OAuthProvider::new(
        email(),
        tokens,
        oauth(&server),
        Arc::new(MemoryStore::default()),
    );
    assert_eq!(
        provider.access_token().await.unwrap().expose(),
        "access-old"
    );
}

#[tokio::test]
async fn expired_token_is_refreshed_once_for_concurrent_callers_and_saved() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/token"))
        .and(body_string_contains("grant_type=refresh_token"))
        .and(body_string_contains("refresh_token=refresh-1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"access_token": "access-new", "expires_in": 3600, "token_type": "Bearer"}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let store = Arc::new(MemoryStore::default());
    let provider = Arc::new(OAuthProvider::new(
        email(),
        expired(),
        oauth(&server),
        store.clone(),
    ));
    let calls: Vec<_> = (0..8)
        .map(|_| {
            let provider = Arc::clone(&provider);
            tokio::spawn(async move { provider.access_token().await })
        })
        .collect();
    for call in calls {
        assert_eq!(call.await.unwrap().unwrap().expose(), "access-new");
    }

    let saved = store.load(&email()).unwrap().unwrap();
    assert_eq!(saved.access_token.expose(), "access-new");
    // Google returned no refresh token: the old one is kept.
    assert_eq!(saved.refresh_token.expose(), "refresh-1");
    assert!(saved.expires_at > now() + 3000);
}

#[tokio::test]
async fn invalid_grant_marks_the_account_for_reauth() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(400).set_body_json(
            json!({"error": "invalid_grant", "error_description": "Token has been expired or revoked."}),
        ))
        .expect(1)
        .mount(&server)
        .await;

    let provider = OAuthProvider::new(
        email(),
        expired(),
        oauth(&server),
        Arc::new(MemoryStore::default()),
    );
    assert!(matches!(
        provider.access_token().await,
        Err(AuthError::NeedsReauth)
    ));
    assert!(provider.needs_reauth());
    // No new request once the account is marked.
    assert!(matches!(
        provider.access_token().await,
        Err(AuthError::NeedsReauth)
    ));
}

#[tokio::test]
async fn token_endpoint_5xx_is_retried() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(500).set_body_string("backend error"))
        .up_to_n_times(1)
        .with_priority(1)
        .mount(&server)
        .await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({"access_token": "access-new", "expires_in": 3600, "token_type": "Bearer"}),
        ))
        .mount(&server)
        .await;

    let provider = OAuthProvider::new(
        email(),
        expired(),
        oauth(&server),
        Arc::new(MemoryStore::default()),
    );
    assert_eq!(
        provider.access_token().await.unwrap().expose(),
        "access-new"
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 2);
}

#[tokio::test]
async fn token_endpoint_down_reports_http_error() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let provider = OAuthProvider::new(
        email(),
        expired(),
        oauth(&server),
        Arc::new(MemoryStore::default()),
    );
    let err = provider.access_token().await.unwrap_err();
    assert!(
        matches!(err, AuthError::Http(ref msg) if msg.contains("503")),
        "{err:?}"
    );
    assert!(!provider.needs_reauth());
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
    // Right after, callers get the error at once: no queue of new attempts while offline.
    let start = std::time::Instant::now();
    let again = provider.access_token().await.unwrap_err();
    assert!(matches!(again, AuthError::Http(_)), "{again:?}");
    assert!(start.elapsed() < std::time::Duration::from_millis(100));
    assert_eq!(server.received_requests().await.unwrap().len(), 3);
}

#[tokio::test]
async fn other_token_errors_are_rejections() {
    let server = MockServer::start().await;
    Mock::given(path("/token"))
        .respond_with(ResponseTemplate::new(401).set_body_json(
            json!({"error": "invalid_client", "error_description": "The OAuth client was not found."}),
        ))
        .mount(&server)
        .await;

    let provider = OAuthProvider::new(
        email(),
        expired(),
        oauth(&server),
        Arc::new(MemoryStore::default()),
    );
    let err = provider.access_token().await.unwrap_err();
    assert!(
        matches!(err, AuthError::Rejected { ref code, .. } if code == "invalid_client"),
        "{err:?}"
    );
    assert!(!provider.needs_reauth());
}

#[tokio::test]
async fn revoking_sends_the_token_and_accepts_one_google_no_longer_knows() {
    for (status, body, revoked) in [
        (200, json!({}), true),
        (400, json!({"error": "invalid_token"}), true),
        (400, json!({"error": "invalid_request"}), false),
        (503, json!({}), false),
    ] {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/revoke"))
            .and(body_string_contains("token=refresh-1"))
            .respond_with(ResponseTemplate::new(status).set_body_json(body))
            .expect(1)
            .mount(&server)
            .await;
        let result = oauth(&server).revoke(&Secret::new("refresh-1")).await;
        assert_eq!(result.is_ok(), revoked, "{status}: {result:?}");
    }
}
