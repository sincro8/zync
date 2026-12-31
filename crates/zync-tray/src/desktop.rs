//! The desktop around the window: opening folders and pages, the autostart entry,
//! notifications, the clipboard, the folder picker (xdg-desktop-portal, `kdialog` as a
//! fallback) and the reports of "Sobre".

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context as _, anyhow};
use futures_util::StreamExt;
use tokio::io::AsyncWriteExt;
use zbus::zvariant::{OwnedValue, Value};
use zync_core::paths::Paths;

/// Opens a folder, file or URL with the user's default application.
pub fn open(target: impl AsRef<std::ffi::OsStr>) {
    if let Err(err) = open::that_detached(target.as_ref()) {
        tracing::warn!(%err, "could not open {:?}", target.as_ref());
    }
}

/// `~/…` for paths under the home folder (what the window shows).
pub fn tilde(path: &str, home: &Path) -> String {
    let home = home.to_string_lossy();
    match path.strip_prefix(home.as_ref()) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_owned(),
    }
}

/// The opposite of [`tilde`], for what the user typed.
pub fn expand(path: &str, home: &Path) -> PathBuf {
    match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            home.join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(path),
    }
}

// ---------------------------------------------------------------- autostart

fn autostart_file(paths: &Paths) -> PathBuf {
    let config_home = paths
        .config_dir()
        .parent()
        .map_or_else(|| paths.home().join(".config"), Path::to_path_buf);
    config_home.join("autostart").join("zync-tray.desktop")
}

/// Creates or removes `~/.config/autostart/zync-tray.desktop` (the daemon starts with
/// systemd; this starts the tray icon).
pub fn set_autostart(paths: &Paths, enabled: bool) -> anyhow::Result<()> {
    let file = autostart_file(paths);
    if !enabled {
        return match std::fs::remove_file(&file) {
            Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err.into()),
            _ => Ok(()),
        };
    }
    let exe = std::env::current_exe().context("the path of zync-tray")?;
    let entry = format!(
        "[Desktop Entry]\nType=Application\nName=Zync\nExec=\"{}\" --hidden\nIcon=zync\n\
         X-KDE-autostart-phase=2\nX-GNOME-Autostart-enabled=true\nNoDisplay=true\n",
        exe.display()
    );
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(&file, entry)?;
    Ok(())
}

// ------------------------------------------------------------ notifications

/// A desktop notification (`org.freedesktop.Notifications`).
pub async fn notify(summary: &str, body: &str, urgent: bool) -> anyhow::Result<()> {
    let conn = zbus::Connection::session().await?;
    let mut hints: HashMap<&str, Value<'_>> = HashMap::new();
    hints.insert("urgency", Value::U8(if urgent { 2 } else { 1 }));
    hints.insert("desktop-entry", Value::from(crate::DESKTOP_ID));
    let actions: Vec<&str> = Vec::new();
    conn.call_method(
        Some("org.freedesktop.Notifications"),
        "/org/freedesktop/Notifications",
        Some("org.freedesktop.Notifications"),
        "Notify",
        &("Zync", 0u32, "zync", summary, body, actions, hints, -1i32),
    )
    .await?;
    Ok(())
}

// ------------------------------------------------------------- color scheme

fn scheme_value(value: &Value<'_>) -> Option<u32> {
    match value {
        Value::U32(n) => Some(*n),
        Value::Value(inner) => scheme_value(inner),
        _ => None,
    }
}

/// The system's light or dark preference (xdg-desktop-portal `color-scheme`: 1 is dark,
/// 2 light, 0 no preference, taken as light).
pub async fn prefers_dark() -> Option<bool> {
    let conn = zbus::Connection::session().await.ok()?;
    let reply = conn
        .call_method(
            Some("org.freedesktop.portal.Desktop"),
            "/org/freedesktop/portal/desktop",
            Some("org.freedesktop.portal.Settings"),
            "ReadOne",
            &("org.freedesktop.appearance", "color-scheme"),
        )
        .await
        .ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    scheme_value(&value).map(|n| n == 1)
}

/// Calls `changed` whenever the system switches between light and dark.
pub async fn follow_color_scheme(changed: impl Fn(bool) + Send + 'static) -> anyhow::Result<()> {
    let conn = zbus::Connection::session().await?;
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Settings")?
        .member("SettingChanged")?
        .path("/org/freedesktop/portal/desktop")?
        .build();
    let mut stream = zbus::MessageStream::for_match_rule(rule, &conn, None).await?;
    while let Some(message) = stream.next().await {
        let Ok(message) = message else { continue };
        let Ok((namespace, key, value)) =
            message.body().deserialize::<(String, String, OwnedValue)>()
        else {
            continue;
        };
        if namespace == "org.freedesktop.appearance"
            && key == "color-scheme"
            && let Some(n) = scheme_value(&value)
        {
            changed(n == 1);
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- clipboard

/// Klipper on Plasma, else `wl-copy`.
pub async fn copy(text: &str) -> anyhow::Result<()> {
    if let Ok(conn) = zbus::Connection::session().await
        && conn
            .call_method(
                Some("org.kde.klipper"),
                "/klipper",
                Some("org.kde.klipper.klipper"),
                "setClipboardContents",
                &(text,),
            )
            .await
            .is_ok()
    {
        return Ok(());
    }
    let mut child = tokio::process::Command::new("wl-copy")
        .stdin(std::process::Stdio::piped())
        .spawn()
        .context("wl-copy")?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(text.as_bytes()).await?;
    }
    let status = child.wait().await?;
    if status.success() {
        Ok(())
    } else {
        Err(anyhow!("wl-copy exited with {status}"))
    }
}

// ------------------------------------------------------------ folder picker

/// The system folder picker. `None` when the user cancels.
pub async fn choose_folder(title: &str, start: &Path) -> anyhow::Result<Option<PathBuf>> {
    match portal_folder(title, start).await {
        Ok(choice) => Ok(choice),
        Err(err) => {
            tracing::debug!(%err, "no folder picker portal, trying kdialog");
            let output = tokio::process::Command::new("kdialog")
                .arg("--title")
                .arg(title)
                .arg("--getexistingdirectory")
                .arg(start)
                .output()
                .await
                .context("kdialog")?;
            if !output.status.success() {
                return Ok(None);
            }
            let chosen = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            Ok((!chosen.is_empty()).then(|| PathBuf::from(chosen)))
        }
    }
}

async fn portal_folder(title: &str, start: &Path) -> anyhow::Result<Option<PathBuf>> {
    let conn = zbus::Connection::session().await?;
    let sender = conn
        .unique_name()
        .ok_or_else(|| anyhow!("no unique name on the bus"))?
        .trim_start_matches(':')
        .replace('.', "_");
    let token = format!("zync{}", std::process::id());
    let request = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")?
        .member("Response")?
        .path(request.as_str())?
        .build();
    // Listening before the call: the answer may come before the call returns.
    let mut responses = zbus::MessageStream::for_match_rule(rule, &conn, Some(1)).await?;
    let mut folder = start.as_os_str().as_encoded_bytes().to_vec();
    folder.push(0);
    let mut options: HashMap<&str, Value<'_>> = HashMap::new();
    options.insert("handle_token", Value::from(token.as_str()));
    options.insert("directory", Value::from(true));
    options.insert("modal", Value::from(true));
    options.insert("current_folder", Value::from(folder));
    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.FileChooser"),
        "OpenFile",
        &("", title, options),
    )
    .await?;
    let Some(message) = responses.next().await else {
        return Ok(None);
    };
    let (response, results): (u32, HashMap<String, OwnedValue>) = message?.body().deserialize()?;
    if response != 0 {
        return Ok(None);
    }
    let uris: Vec<String> = results
        .get("uris")
        .and_then(|uris| Vec::<String>::try_from(uris.clone()).ok())
        .unwrap_or_default();
    Ok(uris.first().and_then(|uri| file_uri_path(uri)))
}

/// `file:///home/a/Google%20Drive` → `/home/a/Google Drive`.
fn file_uri_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let bytes = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(hex) = rest.get(i + 1..i + 3)
            && let Ok(value) = u8::from_str_radix(hex, 16)
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    Some(PathBuf::from(std::ffi::OsString::from(
        String::from_utf8_lossy(&out).into_owned(),
    )))
}

// ------------------------------------------------------------------ reports

fn reports_dir(paths: &Paths) -> anyhow::Result<PathBuf> {
    let dir = paths.cache_dir().join("reports");
    zync_core::config::create_private_dir(&dir)?;
    Ok(dir)
}

/// The daemon's journal (`journalctl --user -u zync`), saved to a file and opened.
pub async fn open_logs(paths: &Paths) -> anyhow::Result<PathBuf> {
    let output = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::process::Command::new("journalctl")
            .args([
                "--user",
                "-u",
                "zync",
                "-n",
                "2000",
                "--no-pager",
                "-o",
                "short-iso",
            ])
            .output(),
    )
    .await
    .context("journalctl took too long")?
    .context("journalctl")?;
    let file = reports_dir(paths)?.join("zync.log");
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if text.trim().is_empty() {
        text = String::from_utf8_lossy(&output.stderr).into_owned();
    }
    tokio::fs::write(&file, text).await?;
    open(&file);
    Ok(file)
}

/// What goes with a bug report: versions and the states of the accounts (no e-mails),
/// then the journal.
pub async fn write_report(paths: &Paths, states: &[String]) -> anyhow::Result<PathBuf> {
    let os = tokio::fs::read_to_string("/etc/os-release")
        .await
        .ok()
        .and_then(|text| {
            text.lines()
                .find_map(|line| line.strip_prefix("PRETTY_NAME="))
                .map(|name| name.trim_matches('"').to_owned())
        })
        .unwrap_or_default();
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default();
    let mut report = format!(
        "Zync {}\nOS: {os}\nDesktop: {desktop} ({session})\nAccounts: {}\n\n",
        env!("CARGO_PKG_VERSION"),
        if states.is_empty() {
            "-".to_owned()
        } else {
            states.join(", ")
        },
    );
    let log = open_logs_text().await;
    report.push_str(&log);
    let file = reports_dir(paths)?.join("report.txt");
    tokio::fs::write(&file, report).await?;
    open(&file);
    Ok(file)
}

async fn open_logs_text() -> String {
    let output = tokio::process::Command::new("journalctl")
        .args([
            "--user",
            "-u",
            "zync",
            "-n",
            "300",
            "--no-pager",
            "-o",
            "short-iso",
        ])
        .output()
        .await;
    output
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default()
}

const INTER_LICENSE: &str = include_str!("../ui/fonts/Inter-LICENSE.txt");
const MONO_LICENSE: &str = include_str!("../ui/fonts/JetBrainsMono-LICENSE.txt");

/// Where the installers put the full list (`scripts/licenses.py`): the RPM in
/// `/usr/share/licenses/zync`, `scripts/install.sh` in `~/.local/share/zync`.
pub const LICENSES_FILE: &str = "THIRD-PARTY-LICENSES.txt";

/// Opens the third-party licenses: the installed list, or (running from the source tree)
/// the licenses of the fonts and icons built into the window.
pub async fn open_licenses(paths: &Paths) -> anyhow::Result<PathBuf> {
    let installed = [
        Path::new("/usr/share/licenses/zync").join(LICENSES_FILE),
        paths.data_dir().join(LICENSES_FILE),
    ];
    if let Some(file) = installed.into_iter().find(|file| file.exists()) {
        open(&file);
        return Ok(file);
    }
    let text = format!(
        "Zync {}\n\n\
         The full list of third-party licenses is installed with Zync \
         (scripts/licenses.py). Built into the window:\n\n\
         Slint (https://slint.dev), under GPL-3.0.\n\
         Icons: Lucide (https://lucide.dev), ISC.\n\n\
         ==== Inter ====\n\n{INTER_LICENSE}\n\n==== JetBrains Mono ====\n\n{MONO_LICENSE}\n",
        env!("CARGO_PKG_VERSION")
    );
    let file = reports_dir(paths)?.join("licenses.txt");
    tokio::fs::write(&file, text).await?;
    open(&file);
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tilde_and_expand_round_trip() {
        let home = Path::new("/home/a");
        assert_eq!(
            tilde("/home/a/Google Drive/x@y.z", home),
            "~/Google Drive/x@y.z"
        );
        assert_eq!(tilde("/home/ab/x", home), "/home/ab/x");
        assert_eq!(tilde("/home/a", home), "~");
        assert_eq!(expand("~/Drive", home), Path::new("/home/a/Drive"));
        assert_eq!(expand("~", home), Path::new("/home/a"));
        assert_eq!(expand("/mnt/x", home), Path::new("/mnt/x"));
    }

    #[test]
    fn file_uris_decode() {
        assert_eq!(
            file_uri_path("file:///home/a/Google%20Drive/%C3%A1"),
            Some(PathBuf::from("/home/a/Google Drive/á"))
        );
        assert_eq!(file_uri_path("https://x"), None);
    }

    #[tokio::test]
    #[ignore = "shows a notification in the session"]
    async fn notification_reaches_the_session() {
        notify("Zync", "Teste das notificações", false)
            .await
            .unwrap();
    }

    #[test]
    fn autostart_entry_is_written_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        set_autostart(&paths, true).unwrap();
        let file = dir.path().join(".config/autostart/zync-tray.desktop");
        let entry = std::fs::read_to_string(&file).unwrap();
        assert!(entry.contains("--hidden"));
        set_autostart(&paths, false).unwrap();
        assert!(!file.exists());
        set_autostart(&paths, false).unwrap();
    }
}
