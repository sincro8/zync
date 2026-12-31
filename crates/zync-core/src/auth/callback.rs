//! Loopback listener for the OAuth redirect (`http://127.0.0.1:<port>/callback`).
//!
//! Accepts connections until one carries the expected `state`; a wrong `state` gets 400
//! and the wait goes on. The browser tab shows a short page in the interface language.

use std::collections::HashMap;
use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use url::Url;

use super::AuthError;
use crate::i18n::Lang;

const MAX_HEAD: usize = 8 * 1024;
const READ_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, PartialEq, Eq)]
enum Outcome {
    Code(String),
    Denied(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Success,
    Denied,
    Invalid,
}

pub(super) async fn serve(
    listener: TcpListener,
    state: String,
    lang: Lang,
    tx: oneshot::Sender<Result<String, AuthError>>,
) {
    let (done_tx, mut done_rx) = mpsc::channel::<Outcome>(4);
    loop {
        tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _)) => {
                    let state = state.clone();
                    let done_tx = done_tx.clone();
                    tokio::spawn(async move {
                        if let Some(outcome) = handle(stream, &state, lang).await {
                            let _ = done_tx.send(outcome).await;
                        }
                    });
                }
                Err(err) => {
                    tracing::warn!(%err, "sign-in listener could not accept a connection");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            Some(outcome) = done_rx.recv() => {
                let result = match outcome {
                    Outcome::Code(code) => Ok(code),
                    Outcome::Denied(reason) => Err(AuthError::Denied(reason)),
                };
                let _ = tx.send(result);
                return;
            }
        }
    }
}

async fn handle(mut stream: TcpStream, state: &str, lang: Lang) -> Option<Outcome> {
    let head = match tokio::time::timeout(READ_TIMEOUT, read_head(&mut stream)).await {
        Ok(Ok(head)) => head,
        _ => return None,
    };
    let (status, page, outcome) = route(&head, state);
    if let Err(err) = write_response(&mut stream, status, &page_html(lang, page)).await {
        tracing::debug!(%err, "could not answer the browser");
    }
    outcome
}

async fn read_head(stream: &mut TcpStream) -> io::Result<String> {
    let mut head = Vec::with_capacity(1024);
    let mut chunk = [0_u8; 1024];
    loop {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..read]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") || head.len() >= MAX_HEAD {
            break;
        }
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

fn route(head: &str, state: &str) -> (u16, Page, Option<Outcome>) {
    let line = head.lines().next().unwrap_or_default();
    let mut parts = line.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return (400, Page::Invalid, None);
    };
    if method != "GET" {
        return (405, Page::Invalid, None);
    }
    let Ok(url) = Url::parse("http://127.0.0.1/").and_then(|base| base.join(target)) else {
        return (400, Page::Invalid, None);
    };
    if url.path() != "/callback" {
        return (404, Page::Invalid, None);
    }
    let params: HashMap<String, String> = url.query_pairs().into_owned().collect();
    if params.get("state").map(String::as_str) != Some(state) {
        tracing::warn!("sign-in callback with a wrong state was rejected");
        return (400, Page::Invalid, None);
    }
    if let Some(error) = params.get("error") {
        return (200, Page::Denied, Some(Outcome::Denied(error.clone())));
    }
    match params.get("code").filter(|code| !code.is_empty()) {
        Some(code) => (200, Page::Success, Some(Outcome::Code(code.clone()))),
        None => (400, Page::Invalid, None),
    }
}

async fn write_response(stream: &mut TcpStream, status: u16, body: &str) -> io::Result<()> {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        _ => "Method Not Allowed",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
         Content-Type: text/html; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Referrer-Policy: no-referrer\r\n\
         X-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await
}

fn page_text(lang: Lang, page: Page) -> (&'static str, &'static str) {
    match (lang, page) {
        (Lang::PtBr, Page::Success) => (
            "Pronto, pode fechar esta aba.",
            "Volte para o Zync para continuar.",
        ),
        (Lang::En, Page::Success) => (
            "All set. You can close this tab.",
            "Go back to Zync to continue.",
        ),
        (Lang::Es, Page::Success) => (
            "Listo, puedes cerrar esta pestaña.",
            "Vuelve a Zync para continuar.",
        ),
        (Lang::PtBr, Page::Denied) => (
            "Login cancelado.",
            "Nenhuma conta foi conectada. Volte para o Zync para tentar de novo.",
        ),
        (Lang::En, Page::Denied) => (
            "Sign-in canceled.",
            "No account was connected. Go back to Zync to try again.",
        ),
        (Lang::Es, Page::Denied) => (
            "Inicio de sesión cancelado.",
            "No se conectó ninguna cuenta. Vuelve a Zync para intentarlo de nuevo.",
        ),
        (Lang::PtBr, Page::Invalid) => (
            "Este link de login não é válido.",
            "Volte para o Zync e comece o login de novo.",
        ),
        (Lang::En, Page::Invalid) => (
            "This sign-in link isn't valid.",
            "Go back to Zync and start signing in again.",
        ),
        (Lang::Es, Page::Invalid) => (
            "Este enlace de acceso no es válido.",
            "Vuelve a Zync y empieza a acceder de nuevo.",
        ),
    }
}

/// Zync mark (placeholder from `docs/design/v1/assets/brand/zync-mark.svg`).
const MARK: &str = r##"<svg width="32" height="32" viewBox="0 0 32 32" aria-hidden="true"><rect width="32" height="32" rx="8" fill="#0B1A2E"/><path d="M8.5 8.5h15v3L13 20.5h10.5v3h-15v-3L19 11.5H8.5z" fill="#14A8A2"/><path d="M24.6 8.6 7.4 23.4" stroke="#0B1A2E" stroke-width="3.2" stroke-linecap="round"/><path d="M24.6 8.6 7.4 23.4" stroke="#F4F1E8" stroke-width="1.4" stroke-linecap="round"/></svg>"##;

/// Colors are the semantic roles of `tokens.css` (bg-canvas, surface-default, text-primary,
/// text-secondary, border-subtle) resolved for each theme.
const STYLE: &str = ":root{color-scheme:light dark;--bg:#F4F1E8;--surface:#FFFFFF;--text:#0B1A2E;--muted:#424F62;--border:#D9D3C7}\
@media (prefers-color-scheme:dark){:root{--bg:#071221;--surface:#0B1A2E;--text:#F4F1E8;--muted:#B6BEC9;--border:#202F42}}\
*{box-sizing:border-box}\
body{margin:0;min-height:100vh;display:grid;place-items:center;padding:16px;background:var(--bg);color:var(--text);font:15px/1.5 Inter,system-ui,sans-serif}\
main{width:100%;max-width:420px;padding:32px;background:var(--surface);border:1px solid var(--border);border-radius:12px}\
.brand{display:flex;align-items:center;gap:10px;margin-bottom:24px;font-weight:600;font-size:17px}\
h1{margin:0 0 8px;font-size:20px;line-height:1.3;font-weight:600}\
p{margin:0;color:var(--muted)}";

fn page_html(lang: Lang, page: Page) -> String {
    let (title, text) = page_text(lang, page);
    format!(
        "<!doctype html><html lang=\"{code}\"><head><meta charset=\"utf-8\">\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
         <title>Zync</title><style>{STYLE}</style></head>\
         <body><main><div class=\"brand\">{MARK}<span>Zync</span></div>\
         <h1>{title}</h1><p>{text}</p></main></body></html>",
        code = lang.code()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(target: &str) -> String {
        format!("GET {target} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
    }

    #[test]
    fn routes() {
        let state = "s3cr3t";
        assert_eq!(
            route(&get("/callback?code=abc&state=s3cr3t"), state),
            (200, Page::Success, Some(Outcome::Code("abc".into())))
        );
        assert_eq!(
            route(&get("/callback?error=access_denied&state=s3cr3t"), state),
            (
                200,
                Page::Denied,
                Some(Outcome::Denied("access_denied".into()))
            )
        );
        assert_eq!(route(&get("/callback?code=abc&state=other"), state).0, 400);
        assert_eq!(route(&get("/callback?code=abc"), state).0, 400);
        // A wrong state cannot cancel the sign-in either.
        assert_eq!(
            route(&get("/callback?error=access_denied&state=x"), state).2,
            None
        );
        assert_eq!(route(&get("/callback?state=s3cr3t"), state).0, 400);
        assert_eq!(route(&get("/favicon.ico"), state).0, 404);
        assert_eq!(route("POST /callback HTTP/1.1\r\n\r\n", state).0, 405);
        assert_eq!(route("garbage", state).0, 400);
    }

    #[test]
    fn pages_in_three_languages() {
        for lang in Lang::ALL {
            let html = page_html(lang, Page::Success);
            assert!(html.contains(&format!("lang=\"{}\"", lang.code())));
        }
        assert!(page_html(Lang::PtBr, Page::Success).contains("pode fechar esta aba"));
        assert!(page_html(Lang::En, Page::Denied).contains("Sign-in canceled"));
        assert!(page_html(Lang::Es, Page::Invalid).contains("no es válido"));
    }

    async fn raw_request(port: u16, request: &str) -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn wrong_state_gets_400_and_the_wait_goes_on() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = oneshot::channel();
        tokio::spawn(serve(listener, "expected".into(), Lang::En, tx));

        // An idle connection (browser preconnect) must not block the others.
        let _idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();

        let rejected = raw_request(port, &get("/callback?code=evil&state=wrong")).await;
        assert!(rejected.starts_with("HTTP/1.1 400"), "{rejected}");
        assert!(rejected.contains("Referrer-Policy: no-referrer"));

        let accepted = raw_request(port, &get("/callback?code=good&state=expected")).await;
        assert!(accepted.starts_with("HTTP/1.1 200"), "{accepted}");
        assert!(accepted.contains("All set"));

        assert_eq!(rx.await.unwrap().unwrap(), "good");
    }
}
