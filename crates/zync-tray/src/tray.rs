//! The tray icon (StatusNotifierItem through `ksni`): one icon per overall state, a tooltip
//! with the summary and the menu of the prototype (`#tray`). It runs on the tokio runtime;
//! its actions go to the window's event loop.

use std::path::{Path, PathBuf};

use ksni::menu::{StandardItem, SubMenu};
use ksni::{MenuItem, ToolTip, TrayMethods};
use zync_core::catalog::{tr, tr_plural};
use zync_core::i18n::Lang;
use zync_core::paths::Paths;

use crate::model::{self, Data};
use crate::window::post;

/// What the tray shows, already in the user's language.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct TrayState {
    /// `idle`, `syncing`, `error` or `paused`.
    pub state: &'static str,
    /// "Sincronizado · há 2 min" and the like.
    pub head: String,
    /// (e-mail, mount point).
    pub accounts: Vec<(String, String)>,
    pub all_paused: bool,
    pub daemon_running: bool,
    pub labels: Labels,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labels {
    pub open_folder: String,
    pub pause: String,
    pub resume: String,
    pub activity: String,
    pub settings: String,
    pub open_window: String,
    pub quit: String,
}

pub fn state(data: &Data, lang: Lang) -> TrayState {
    let state = if data.daemon_running {
        data.global_state()
    } else {
        "error"
    };
    let errors: Vec<&str> = data
        .accounts
        .iter()
        .filter(|a| a.has_error())
        .map(|a| a.email.as_str())
        .collect();
    let head = if !data.daemon_running {
        tr(lang, "zyncd parado").to_owned()
    } else if data.accounts.is_empty() {
        tr(lang, "Nenhuma conta conectada").to_owned()
    } else {
        match state {
            "paused" => tr(lang, "Pausado").to_owned(),
            "error" => {
                let count = tr_plural(lang, "{n} erro", "{n} erros", errors.len() as u64)
                    .replace("{n}", &errors.len().to_string());
                let first = errors.first().copied().unwrap_or_default();
                format!("{count} · {}", model::short_email(first))
            }
            "syncing" if !data.transfers.is_empty() => format!(
                "{} · {}",
                tr(lang, "Sincronizando"),
                model::transfers_label(lang, data.transfers.len())
            ),
            "syncing" => tr(lang, "Sincronizando").to_owned(),
            _ => {
                let last = data.accounts.iter().map(|a| a.last_sync).max().unwrap_or(0);
                if last > 0 {
                    format!(
                        "{} · {}",
                        tr(lang, "Sincronizado"),
                        model::since_label(lang, last)
                    )
                } else {
                    tr(lang, "Sincronizado").to_owned()
                }
            }
        }
    };
    TrayState {
        state,
        head,
        accounts: data
            .accounts
            .iter()
            .map(|a| (a.email.clone(), a.mount.clone()))
            .collect(),
        all_paused: !data.accounts.is_empty() && data.accounts.iter().all(|a| a.paused),
        daemon_running: data.daemon_running,
        labels: Labels {
            open_folder: tr(lang, "Abrir pasta").to_owned(),
            pause: tr(lang, "Pausar sincronização").to_owned(),
            resume: tr(lang, "Retomar").to_owned(),
            activity: tr(lang, "Atividade").to_owned(),
            settings: tr(lang, "Preferências").to_owned(),
            open_window: tr(lang, "Abrir o Zync").to_owned(),
            quit: tr(lang, "Sair do Zync").to_owned(),
        },
    }
}

/// The icon directory to hand to the panel: the first `icons` folder that holds the tray
/// icons (`$XDG_DATA_HOME/icons`, then each of `$XDG_DATA_DIRS`, then `packaging/icons` when
/// running from the source tree).
///
/// Always a path, never the bare theme lookup: given a path, Plasma builds an icon loader
/// for it on the spot. Its global loader may have looked the name up before the icons were
/// installed and keeps answering "not found" (an empty slot in the tray) until something
/// signals an icon theme change.
pub fn icon_theme_path(paths: &Paths) -> String {
    let data_home = paths.data_dir().parent().map(Path::to_path_buf);
    let data_dirs = std::env::var("XDG_DATA_DIRS")
        .ok()
        .filter(|dirs| !dirs.is_empty())
        .unwrap_or_else(|| "/usr/local/share:/usr/share".to_owned());
    let dev = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/icons");
    data_home
        .into_iter()
        .chain(data_dirs.split(':').map(PathBuf::from))
        .map(|dir| dir.join("icons"))
        .chain(std::iter::once(dev))
        .find(|dir| dir.join(ICON_PROBE).exists())
        .and_then(|dir| dir.canonicalize().ok())
        .map(|dir| dir.display().to_string())
        .unwrap_or_default()
}

/// One of the tray icons, relative to an `icons` folder.
const ICON_PROBE: &str = "hicolor/scalable/status/zync-idle-symbolic.svg";

pub struct ZyncTray {
    state: TrayState,
    theme_path: String,
}

impl ksni::Tray for ZyncTray {
    fn id(&self) -> String {
        "zync".into()
    }

    fn title(&self) -> String {
        "Zync".into()
    }

    fn icon_theme_path(&self) -> String {
        self.theme_path.clone()
    }

    fn icon_name(&self) -> String {
        let state = if self.state.state.is_empty() {
            "idle"
        } else {
            self.state.state
        };
        format!("zync-{state}-symbolic")
    }

    fn status(&self) -> ksni::Status {
        if self.state.state == "error" {
            ksni::Status::NeedsAttention
        } else {
            ksni::Status::Active
        }
    }

    fn attention_icon_name(&self) -> String {
        "zync-error-symbolic".into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            icon_name: self.icon_name(),
            title: "Zync".into(),
            description: self.state.head.clone(),
            ..ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        post(|c| {
            if c.is_visible() {
                c.hide();
            } else {
                c.show("");
            }
        });
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let labels = &self.state.labels;
        let mut items: Vec<MenuItem<Self>> = vec![
            StandardItem {
                label: self.state.head.replace('_', "__"),
                enabled: false,
                ..StandardItem::default()
            }
            .into(),
            MenuItem::Separator,
        ];
        if !self.state.accounts.is_empty() {
            let submenu: Vec<MenuItem<Self>> = self
                .state
                .accounts
                .iter()
                .map(|(email, mount)| {
                    let mount = mount.clone();
                    StandardItem {
                        label: email.replace('_', "__"),
                        icon_name: "folder".into(),
                        activate: Box::new(move |_: &mut Self| crate::desktop::open(&mount)),
                        ..StandardItem::default()
                    }
                    .into()
                })
                .collect();
            items.push(
                SubMenu {
                    label: labels.open_folder.clone(),
                    icon_name: "folder-open".into(),
                    submenu,
                    ..SubMenu::default()
                }
                .into(),
            );
            let paused = self.state.all_paused;
            items.push(
                StandardItem {
                    label: if paused {
                        labels.resume.clone()
                    } else {
                        labels.pause.clone()
                    },
                    icon_name: if paused {
                        "media-playback-start"
                    } else {
                        "media-playback-pause"
                    }
                    .into(),
                    enabled: self.state.daemon_running,
                    activate: Box::new(move |_: &mut Self| {
                        post(move |c| c.pause_all_from_tray(!paused));
                    }),
                    ..StandardItem::default()
                }
                .into(),
            );
            items.push(MenuItem::Separator);
        }
        items.push(
            StandardItem {
                label: labels.open_window.clone(),
                activate: Box::new(|_: &mut Self| post(|c| c.show(""))),
                ..StandardItem::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: labels.activity.clone(),
                activate: Box::new(|_: &mut Self| post(|c| c.show("activity"))),
                ..StandardItem::default()
            }
            .into(),
        );
        items.push(
            StandardItem {
                label: labels.settings.clone(),
                icon_name: "configure".into(),
                activate: Box::new(|_: &mut Self| post(|c| c.show("settings"))),
                ..StandardItem::default()
            }
            .into(),
        );
        items.push(MenuItem::Separator);
        items.push(
            StandardItem {
                label: labels.quit.clone(),
                icon_name: "application-exit".into(),
                activate: Box::new(|_: &mut Self| post(|c| c.quit_all())),
                ..StandardItem::default()
            }
            .into(),
        );
        items
    }
}

/// The running tray, from the event loop's side.
pub struct TrayLink {
    handle: ksni::Handle<ZyncTray>,
}

impl TrayLink {
    pub fn update(&self, runtime: &tokio::runtime::Handle, state: TrayState) {
        let handle = self.handle.clone();
        runtime.spawn(async move {
            handle
                .update(move |tray| {
                    if tray.state != state {
                        tray.state = state;
                    }
                })
                .await;
        });
    }

    pub fn shutdown(&self, runtime: &tokio::runtime::Handle) {
        let handle = self.handle.clone();
        runtime.spawn(async move {
            handle.shutdown().await;
        });
    }
}

/// Puts the icon in the tray (`theme_path` from [`icon_theme_path`]); the link reaches the
/// window when it is up.
pub fn spawn(runtime: &tokio::runtime::Handle, theme_path: String) {
    runtime.spawn(async move {
        let tray = ZyncTray {
            state: TrayState::default(),
            theme_path,
        };
        match tray.spawn().await {
            Ok(handle) => post(move |c| c.set_tray(TrayLink { handle })),
            Err(err) => tracing::warn!(%err, "no system tray"),
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{AccountData, TransferData};

    #[test]
    fn heads_per_state() {
        let mut data = Data {
            daemon_running: true,
            accounts: vec![AccountData {
                email: "maria@exemplo.com".into(),
                state: "syncing".into(),
                ..AccountData::default()
            }],
            transfers: vec![TransferData::default(); 3],
            ..Data::default()
        };
        assert_eq!(
            state(&data, Lang::PtBr).head,
            "Sincronizando · 3 transferências"
        );
        data.accounts[0].state = "error".into();
        let tray = state(&data, Lang::PtBr);
        assert_eq!(tray.state, "error");
        assert_eq!(tray.head, "1 erro · maria@…");
        data.accounts[0].state = "paused".into();
        data.accounts[0].paused = true;
        let tray = state(&data, Lang::PtBr);
        assert_eq!((tray.state, tray.head.as_str()), ("paused", "Pausado"));
        assert!(tray.all_paused);
        data.daemon_running = false;
        assert_eq!(state(&data, Lang::PtBr).state, "error");
    }
}
