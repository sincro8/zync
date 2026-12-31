//! `zync open <path>`: a `.gdoc`/`.gsheet`/… opens the document from its JSON (no daemon
//! needed; the `.desktop` handler of M6 calls this); anything else in a mount opens its page
//! on Drive through the daemon.

use std::path::{Path, PathBuf};

use crate::Context;
use crate::daemon;
use crate::failure::Failure;
use crate::messages::fill;

const SHORTCUT_EXTENSIONS: [&str; 5] = ["gdoc", "gsheet", "gslides", "gdraw", "gform"];

fn is_shortcut(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| SHORTCUT_EXTENSIONS.contains(&extension))
}

/// The `url` of a `.gdoc`-style JSON file; only web pages are opened.
fn shortcut_url(text: &str) -> Option<String> {
    let json: serde_json::Value = serde_json::from_str(text).ok()?;
    let url = json["url"].as_str()?;
    url.starts_with("https://").then(|| url.to_owned())
}

fn browse(url: &str) -> Result<(), Failure> {
    open::that_detached(url).map_err(|err| Failure::Other(err.into()))
}

pub async fn run(ctx: &Context, raw: &str) -> Result<(), Failure> {
    let msg = ctx.msg;
    let path: PathBuf = std::path::absolute(raw)?;
    let shown = path.display().to_string();
    if is_shortcut(&path) {
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return Err(Failure::User(fill(
                    msg.err_path_not_found,
                    &[("path", &shown)],
                )));
            }
            Err(err) => return Err(err.into()),
        };
        let url = shortcut_url(&text)
            .ok_or_else(|| Failure::User(fill(msg.err_bad_shortcut, &[("path", &shown)])))?;
        return browse(&url);
    }
    let (email, relative) = ctx
        .config
        .accounts
        .iter()
        .find_map(|account| {
            let relative = path.strip_prefix(&account.mount_point).ok()?;
            Some((account.email.clone(), relative.display().to_string()))
        })
        .ok_or_else(|| Failure::User(fill(msg.err_open_outside, &[("path", &shown)])))?;
    let proxy = daemon::require(ctx).await?;
    proxy
        .open_in_browser(email.as_str(), &relative)
        .await
        .map_err(|err| Failure::daemon(ctx, err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_open_their_web_page_only() {
        let doc = r#"{"url": "https://docs.google.com/document/d/x/edit", "doc_id": "x"}"#;
        assert_eq!(
            shortcut_url(doc).as_deref(),
            Some("https://docs.google.com/document/d/x/edit")
        );
        assert_eq!(shortcut_url(r#"{"url": "file:///etc/passwd"}"#), None);
        assert_eq!(shortcut_url("not json"), None);
        assert!(is_shortcut(Path::new("/x/Plano.gsheet")));
        assert!(!is_shortcut(Path::new("/x/Plano.pdf")));
    }
}
