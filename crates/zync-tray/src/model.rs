//! What the window shows, independent of where it came from (the daemon, or the demo data
//! of the prototype), and how it becomes Slint models in the chosen language.

use std::path::Path;
use std::rc::Rc;

use chrono::{DateTime, Local};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use zync_core::catalog::{tr, tr_plural};
use zync_core::config::{Defaults, DocsMode, Theme as ThemePref};
use zync_core::fmt;
use zync_core::i18n::{Lang, LanguagePref};

use crate::ui::{AccountItem, ActivityItem, App, AppWindow, PinItem, TransferItem};

/// The choices of the settings selectors, in the order of their options in the window.
pub const POLL_CHOICES: [u64; 4] = [15, 30, 60, 300];
pub const THEMES: [ThemePref; 3] = [ThemePref::System, ThemePref::Dark, ThemePref::Light];
pub const LANGS: [LanguagePref; 4] = [
    LanguagePref::System,
    LanguagePref::PtBr,
    LanguagePref::En,
    LanguagePref::Es,
];
pub const DOCS: [DocsMode; 2] = [DocsMode::Shortcut, DocsMode::Export];

/// The option of a selector that shows `value`.
pub fn index_of<T: PartialEq>(choices: &[T], value: &T) -> i32 {
    let index = choices
        .iter()
        .position(|choice| choice == value)
        .unwrap_or(0);
    i32::try_from(index).unwrap_or(0)
}

/// The choice behind option `index` of a selector, if there is one.
pub fn choice<T: Copy>(choices: &[T], index: i32) -> Option<T> {
    let index = usize::try_from(index).ok()?;
    choices.get(index).copied()
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct AccountData {
    pub email: String,
    pub name: String,
    /// A state code of `zync_core::dbus::AccountState`.
    pub state: String,
    pub error_code: String,
    pub quota_used: u64,
    /// 0: unknown or unlimited.
    pub quota_limit: u64,
    pub mount: String,
    pub docs_mode: String,
    pub cache_bytes: u64,
    pub paused: bool,
    /// Unix seconds (0: never).
    pub last_sync: i64,
}

impl AccountData {
    /// Failing, or waiting for the user to sign in again.
    pub fn has_error(&self) -> bool {
        self.state == "error" || self.state == "needs_reauth"
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct TransferData {
    pub email: String,
    /// From the account folder: `My Drive/Projetos/a.pdf`.
    pub path: String,
    pub up: bool,
    pub done: u64,
    pub total: u64,
    pub speed: u64,
    pub paused: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ActivityData {
    pub time: DateTime<Local>,
    pub email: String,
    pub path: String,
    pub action: String,
    pub state: String,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PinData {
    pub email: String,
    pub path: String,
    pub size: u64,
    pub downloaded: u64,
    pub ready: bool,
}

/// Everything the window and the tray show.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Data {
    pub daemon_running: bool,
    pub accounts: Vec<AccountData>,
    pub transfers: Vec<TransferData>,
    pub queue_length: u32,
    pub activity: Vec<ActivityData>,
    pub pins: Vec<PinData>,
    pub cache_used: u64,
    pub cache_limit: u64,
    pub pinned_total: u64,
    pub settings: Defaults,
}

impl Data {
    /// `idle`, `syncing`, `paused` or `error`, for the rail badge and the tray icon.
    pub fn global_state(&self) -> &'static str {
        if !self.accounts.is_empty() && self.accounts.iter().all(|a| a.state == "paused") {
            return "paused";
        }
        if self.accounts.iter().any(AccountData::has_error) {
            return "error";
        }
        if !self.transfers.is_empty() || self.accounts.iter().any(|a| a.state == "syncing") {
            return "syncing";
        }
        "idle"
    }
}

/// Initials for the avatar: first letters of the first and last names, else of the e-mail.
pub fn initials(name: &str, email: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().collect();
    let letters: String = match words.as_slice() {
        [] => email.chars().take(1).collect(),
        [one] => one.chars().take(1).collect(),
        [first, .., last] => first.chars().take(1).chain(last.chars().take(1)).collect(),
    };
    letters.to_uppercase()
}

pub fn percent(ratio: f64, lang: Lang) -> String {
    let value = (ratio.clamp(0.0, 1.0) * 100.0).round();
    match lang {
        Lang::Es => format!("{value:.0} %"),
        _ => format!("{value:.0}%"),
    }
}

pub fn time(at: DateTime<Local>, lang: Lang) -> String {
    match lang {
        Lang::En => at.format("%-I:%M %p").to_string(),
        _ => at.format("%H:%M").to_string(),
    }
}

fn shared(text: impl AsRef<str>) -> SharedString {
    SharedString::from(text.as_ref())
}

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::from(Rc::new(VecModel::from(items)))
}

fn ratio(part: u64, whole: u64) -> f32 {
    if whole == 0 {
        0.0
    } else {
        (part as f64 / whole as f64).clamp(0.0, 1.0) as f32
    }
}

/// `maria@…` for `maria@exemplo.com`.
pub fn short_email(email: &str) -> String {
    let user = email.split('@').next().unwrap_or(email);
    format!("{user}@…")
}

pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn parent_path(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

pub fn account_item(account: &AccountData, lang: Lang, home: &Path) -> AccountItem {
    let known = account.quota_limit > 0;
    let quota_ratio = ratio(account.quota_used, account.quota_limit);
    AccountItem {
        email: shared(&account.email),
        name: shared(&account.name),
        initials: shared(initials(&account.name, &account.email)),
        state: shared(&account.state),
        error_code: shared(&account.error_code),
        quota_used: shared(fmt::bytes(account.quota_used, lang)),
        quota_total: shared(if known {
            fmt::bytes(account.quota_limit, lang)
        } else {
            "—".to_owned()
        }),
        quota_ratio,
        quota_known: known,
        near_full: known && quota_ratio >= 0.9,
        mount: shared(crate::desktop::tilde(&account.mount, home)),
        docs_mode: shared(&account.docs_mode),
        cache: shared(fmt::bytes(account.cache_bytes, lang)),
    }
}

/// Puts `data` into the window, formatted for `lang`.
pub fn apply(window: &AppWindow, data: &Data, lang: Lang, home: &Path) {
    let app = window.global::<App>();
    app.set_daemon_running(data.daemon_running);
    app.set_global_state(shared(data.global_state()));

    let accounts: Vec<AccountItem> = data
        .accounts
        .iter()
        .map(|account| account_item(account, lang, home))
        .collect();
    app.set_accounts(model(accounts));
    let emails: Vec<SharedString> = data.accounts.iter().map(|a| shared(&a.email)).collect();
    let mut filters = vec![shared(tr(lang, "Todas"))];
    filters.extend(data.accounts.iter().map(|a| shared(short_email(&a.email))));
    app.set_activity_filter_labels(model(filters));
    let full: Vec<SharedString> = data
        .accounts
        .iter()
        .filter(|a| a.error_code == "quota_exceeded")
        .map(|a| shared(&a.email))
        .collect();
    app.set_quota_full(model(full));
    app.set_account_labels(model(emails));

    let filter = usize::try_from(app.get_activity_filter()).unwrap_or(0);
    let only = filter
        .checked_sub(1)
        .and_then(|index| data.accounts.get(index))
        .map(|account| account.email.as_str());
    let shown = |email: &str| only.is_none_or(|only| only == email);

    let transfers: Vec<TransferItem> = data
        .transfers
        .iter()
        .filter(|t| shown(&t.email))
        .map(|t| TransferItem {
            email: shared(&t.email),
            name: shared(file_name(&t.path)),
            path: shared(parent_path(&t.path)),
            up: t.up,
            ratio: ratio(t.done, t.total),
            percent: shared(percent(f64::from(ratio(t.done, t.total)), lang)),
            size: shared(fmt::bytes(t.total, lang)),
            speed: shared(format!("{}/s", fmt::bytes(t.speed, lang))),
            paused: t.paused,
        })
        .collect();
    app.set_transfers(model(transfers));
    app.set_queue_length(i32::try_from(data.queue_length).unwrap_or(i32::MAX));

    let recent: Vec<ActivityItem> = data
        .activity
        .iter()
        .filter(|a| shown(&a.email))
        .map(|a| ActivityItem {
            time: shared(time(a.time, lang)),
            name: shared(file_name(&a.path)),
            path: shared(parent_path(&a.path)),
            action: shared(&a.action),
            state: shared(&a.state),
            email: shared(&a.email),
        })
        .collect();
    app.set_recent(model(recent));

    let pins: Vec<PinItem> = data
        .pins
        .iter()
        .map(|p| PinItem {
            email: shared(&p.email),
            path: shared(&p.path),
            size: shared(fmt::bytes(p.size, lang)),
            ready: p.ready,
            ratio: ratio(p.downloaded, p.size),
            percent: shared(percent(f64::from(ratio(p.downloaded, p.size)), lang)),
        })
        .collect();
    app.set_pins(model(pins));

    let limit = data.cache_limit.max(1);
    app.set_offline_total(shared(fmt::bytes(data.pinned_total, lang)));
    app.set_offline_ratio(ratio(data.pinned_total, limit));
    app.set_cache_used(shared(fmt::bytes(data.cache_used, lang)));
    app.set_cache_limit(shared(fmt::bytes(data.cache_limit, lang)));
    app.set_cache_ratio(ratio(data.cache_used, limit));
    app.set_cache_over(data.cache_used > data.cache_limit);

    // The cache limit field is set by the window controller (it must not undo typing).
    let settings = &data.settings;
    // The first choice at least as long as the setting; the last one above them all.
    let poll = POLL_CHOICES
        .iter()
        .position(|&choice| settings.poll_interval_secs <= choice);
    app.set_poll_index(i32::try_from(poll.unwrap_or(3)).unwrap_or(3));
    app.set_docs_index(index_of(&DOCS, &settings.docs_mode));
    app.set_delete_permanent(settings.delete_mode == zync_core::config::DeleteMode::Permanent);
    app.set_autostart(settings.autostart);
    app.set_notifications(settings.notifications);
}

/// "{n} transferências" and the like for the tray, in `lang`.
pub fn transfers_label(lang: Lang, n: usize) -> String {
    let template = tr_plural(lang, "{n} transferência", "{n} transferências", n as u64);
    template.replace("{n}", &n.to_string())
}

/// "há 2 min" for the tray tooltip.
pub fn since_label(lang: Lang, last_sync: i64) -> String {
    let minutes = (chrono::Utc::now().timestamp() - last_sync).max(0) / 60;
    if minutes < 1 {
        return tr(lang, "agora").to_owned();
    }
    let template = tr_plural(lang, "há {n} min", "há {n} min", minutes as u64);
    template.replace("{n}", &minutes.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_from_names_or_email() {
        assert_eq!(initials("Ana Maria Costa Souza", "x@y.z"), "AS");
        assert_eq!(initials("Ana", "x@y.z"), "A");
        assert_eq!(initials("", "maria@y.z"), "M");
    }

    #[test]
    fn percent_and_time_per_language() {
        assert_eq!(percent(0.62, Lang::PtBr), "62%");
        assert_eq!(percent(0.62, Lang::Es), "62 %");
        let at = chrono::TimeZone::with_ymd_and_hms(&Local, 2026, 11, 8, 14, 31, 0).unwrap();
        assert_eq!(time(at, Lang::PtBr), "14:31");
        assert_eq!(time(at, Lang::En), "2:31 PM");
    }

    #[test]
    fn global_state_reads_the_accounts() {
        let mut data = Data::default();
        data.accounts.push(AccountData {
            state: "idle".into(),
            ..AccountData::default()
        });
        assert_eq!(data.global_state(), "idle");
        data.accounts[0].state = "paused".into();
        assert_eq!(data.global_state(), "paused");
        data.accounts[0].state = "needs_reauth".into();
        assert_eq!(data.global_state(), "error");
    }
}
