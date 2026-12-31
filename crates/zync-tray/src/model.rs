//! What the window shows, independent of where it came from (the daemon, or the demo data
//! of the prototype), and how it becomes Slint models in the chosen language.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::{DateTime, Local, NaiveDate};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use zync_core::catalog::{format, tr, tr_plural};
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
    /// Bytes in Drive itself, without Gmail and Photos (0: not known).
    pub in_drive: u64,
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

/// What the hero of Início says, worst news first: `down` (no daemon), `none` (no account),
/// `reauth`, `error`, `paused`, `offline`, `sync` or `ok`.
pub fn hero_state(data: &Data) -> &'static str {
    let any = |state: &str| data.accounts.iter().any(|a| a.state == state);
    if !data.daemon_running {
        "down"
    } else if data.accounts.is_empty() {
        "none"
    } else if any("needs_reauth") {
        "reauth"
    } else if any("error") {
        "error"
    } else if data.global_state() == "paused" {
        "paused"
    } else if any("offline") {
        "offline"
    } else if data.global_state() == "syncing" {
        "sync"
    } else {
        "ok"
    }
}

/// How the Drive splits between this computer and the cloud, and the cells that show it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Split {
    pub offline: u64,
    pub recent: u64,
    pub cloud: u64,
    pub offline_cells: usize,
    pub recent_cells: usize,
}

/// Cells of the grid in Início (32 × 5).
pub const CELLS: usize = 160;

impl Split {
    pub fn of(data: &Data) -> Self {
        let in_drive: u64 = data
            .accounts
            .iter()
            .map(|a| {
                if a.in_drive > 0 {
                    a.in_drive
                } else {
                    a.quota_used
                }
            })
            .sum();
        let (offline, recent) = (data.pinned_total, data.cache_used);
        // Shared items take disk but not the account's quota: the whole is never less than
        // what is here.
        let here = offline.saturating_add(recent);
        let whole = in_drive.max(here);
        // Something on the disk always lights at least one cell.
        let cells = |part: u64| {
            if part == 0 {
                return 0;
            }
            let share = u128::from(part) * CELLS as u128 * 2 / u128::from(whole);
            usize::try_from(share.div_ceil(2))
                .unwrap_or(CELLS)
                .clamp(1, CELLS)
        };
        let offline_cells = cells(offline);
        Self {
            offline,
            recent,
            cloud: whole - here,
            offline_cells,
            recent_cells: cells(recent).min(CELLS - offline_cells),
        }
    }
}

/// The kind (its color in the window) and the short tag of a file, from its extension.
pub fn file_kind(name: &str) -> (&'static str, String) {
    let Some((stem, ext)) = name.rsplit_once('.') else {
        return ("other", String::new());
    };
    if stem.is_empty() || ext.is_empty() || ext.chars().count() > 5 {
        return ("other", String::new());
    }
    let ext = ext.to_lowercase();
    let (kind, tag) = match ext.as_str() {
        "pdf" => ("pdf", "PDF"),
        "doc" | "docx" | "odt" | "rtf" | "gdoc" => ("doc", "DOC"),
        "xls" | "xlsx" | "ods" | "csv" | "gsheet" => ("sheet", "XLS"),
        "ppt" | "pptx" | "odp" => ("image", "PPT"),
        "jpg" | "jpeg" | "png" | "gif" | "webp" | "heic" | "svg" => ("image", "IMG"),
        "mp4" | "mkv" | "mov" | "webm" => ("image", "VID"),
        _ if ext.chars().count() <= 4 => return ("other", ext.to_uppercase()),
        _ => ("other", ""),
    };
    (kind, tag.to_owned())
}

/// `My Drive/Sincro8/Comercial` as people read it: `Meu Drive › Sincro8 › Comercial`.
pub fn place(path: &str, lang: Lang) -> String {
    let mut parts = path.split('/').filter(|part| !part.is_empty());
    let Some(top) = parts.next() else {
        return String::new();
    };
    let top = match top {
        "My Drive" => tr(lang, "Meu Drive"),
        "Shared drives" => tr(lang, "Drives compartilhados"),
        "Shared with me" => tr(lang, "Compartilhados comigo"),
        other => other,
    };
    std::iter::once(top)
        .chain(parts)
        .collect::<Vec<_>>()
        .join(" › ")
}

/// Time left of a transfer: `5 s`, `3 min`, `2 h`. Empty while the speed is not known.
pub fn time_left(done: u64, total: u64, speed: u64) -> String {
    if speed == 0 {
        return String::new();
    }
    let secs = total.saturating_sub(done).div_ceil(speed).max(1);
    match secs {
        0..60 => format!("{secs} s"),
        60..3600 => format!("{} min", secs.div_ceil(60)),
        _ => format!("{} h", secs.div_ceil(3600)),
    }
}

/// The heading of a day in Atividade.
pub fn day_label(day: NaiveDate, today: NaiveDate, lang: Lang) -> String {
    if day == today {
        return tr(lang, "Hoje").to_owned();
    }
    if Some(day) == today.pred_opt() {
        return tr(lang, "Ontem").to_owned();
    }
    let format = if lang == Lang::En { "%m/%d" } else { "%d/%m" };
    day.format(format).to_string()
}

/// The folder that holds the folder of every account; with only one account, its own.
pub fn common_folder(accounts: &[AccountData]) -> Option<String> {
    let [first, others @ ..] = accounts else {
        return None;
    };
    let parent = Path::new(&first.mount).parent().map(PathBuf::from);
    let together = !others.is_empty()
        && others
            .iter()
            .all(|a| Path::new(&a.mount).parent().map(PathBuf::from) == parent);
    match parent {
        Some(parent) if together => Some(parent.display().to_string()),
        _ => Some(first.mount.clone()),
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
        quota_free: shared(fmt::bytes(
            account.quota_limit.saturating_sub(account.quota_used),
            lang,
        )),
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

    let transfer_item = |t: &TransferData| {
        let (kind, tag) = file_kind(file_name(&t.path));
        TransferItem {
            email: shared(&t.email),
            name: shared(file_name(&t.path)),
            kind: shared(kind),
            tag: shared(tag),
            place: shared(place(parent_path(&t.path), lang)),
            up: t.up,
            ratio: ratio(t.done, t.total),
            percent: shared(percent(f64::from(ratio(t.done, t.total)), lang)),
            left: shared(time_left(t.done, t.total, t.speed)),
            progress: shared(format(
                tr(lang, "{0} de {1}"),
                &[&fmt::bytes(t.done, lang), &fmt::bytes(t.total, lang)],
            )),
            paused: t.paused,
        }
    };
    let transfers: Vec<TransferItem> = data
        .transfers
        .iter()
        .filter(|t| shown(&t.email))
        .map(transfer_item)
        .collect();
    app.set_transfers(model(transfers));
    let now: Vec<TransferItem> = data.transfers.iter().take(3).map(transfer_item).collect();
    app.set_now(model(now));
    app.set_now_total(i32::try_from(data.transfers.len()).unwrap_or(i32::MAX));
    app.set_queue_length(i32::try_from(data.queue_length).unwrap_or(i32::MAX));

    let today = Local::now().date_naive();
    let activity_item = |a: &ActivityData| {
        let (kind, tag) = file_kind(file_name(&a.path));
        ActivityItem {
            day: SharedString::default(),
            time: shared(time(a.time, lang)),
            name: shared(file_name(&a.path)),
            kind: shared(if a.action == "folder_created" {
                "folder"
            } else {
                kind
            }),
            tag: shared(tag),
            parent: shared(parent_path(&a.path)),
            place: shared(place(parent_path(&a.path), lang)),
            action: shared(&a.action),
            state: shared(&a.state),
            email: shared(&a.email),
        }
    };
    let mut last_day = None;
    let recent: Vec<ActivityItem> = data
        .activity
        .iter()
        .filter(|a| shown(&a.email))
        .map(|a| {
            let day = a.time.date_naive();
            let mut item = activity_item(a);
            // Only the first item of a day carries its heading.
            if last_day.replace(day) != Some(day) {
                item.day = shared(day_label(day, today, lang));
            }
            item
        })
        .collect();
    app.set_recent(model(recent));
    let latest: Vec<ActivityItem> = data.activity.iter().take(3).map(activity_item).collect();
    app.set_latest(model(latest));

    let pins: Vec<PinItem> = data
        .pins
        .iter()
        .map(|p| PinItem {
            email: shared(&p.email),
            path: shared(&p.path),
            name: shared(file_name(&p.path)),
            place: shared(place(parent_path(&p.path), lang)),
            size: shared(fmt::bytes(p.size, lang)),
            ready: p.ready,
            ratio: ratio(p.downloaded, p.size),
            percent: shared(percent(f64::from(ratio(p.downloaded, p.size)), lang)),
        })
        .collect();
    app.set_pins(model(pins));

    let split = Split::of(data);
    let count = |n: usize| i32::try_from(n).unwrap_or(i32::MAX);
    app.set_offline_total(shared(fmt::bytes(split.offline, lang)));
    app.set_cache_used(shared(fmt::bytes(split.recent, lang)));
    app.set_disk_total(shared(fmt::bytes(
        split.offline.saturating_add(split.recent),
        lang,
    )));
    app.set_cloud_only(shared(fmt::bytes(split.cloud, lang)));
    app.set_offline_cells(count(split.offline_cells));
    app.set_recent_cells(count(split.recent_cells));
    app.set_cache_limit(shared(fmt::bytes(data.cache_limit, lang)));
    // The offline folders do not count against the limit: the bar adds them to it.
    let bar = split
        .offline
        .saturating_add(split.recent.max(data.cache_limit));
    app.set_offline_ratio(ratio(split.offline, bar));
    app.set_recent_ratio(ratio(split.recent, bar));

    app.set_hero_state(shared(hero_state(data)));
    let subject = data
        .accounts
        .iter()
        .find(|a| a.state == "needs_reauth")
        .or_else(|| data.accounts.iter().find(|a| a.state == "error"));
    app.set_hero_email(shared(subject.map_or("", |a| &a.email)));
    app.set_hero_code(shared(subject.map_or("", |a| &a.error_code)));
    let last_sync = data.accounts.iter().map(|a| a.last_sync).max().unwrap_or(0);
    app.set_last_check(shared(if last_sync > 0 {
        since_label(lang, last_sync)
    } else {
        String::new()
    }));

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
    fn account(state: &str) -> AccountData {
        AccountData {
            state: state.into(),
            ..AccountData::default()
        }
    }

    #[test]
    fn the_hero_tells_the_worst_news_first() {
        let mut data = Data::default();
        assert_eq!(hero_state(&data), "down");
        data.daemon_running = true;
        assert_eq!(hero_state(&data), "none");
        for (states, hero) in [
            (["idle", "idle"], "ok"),
            (["idle", "syncing"], "sync"),
            (["syncing", "offline"], "offline"),
            (["paused", "paused"], "paused"),
            (["paused", "idle"], "ok"),
            (["offline", "error"], "error"),
            (["error", "needs_reauth"], "reauth"),
        ] {
            data.accounts = states.map(account).to_vec();
            assert_eq!(hero_state(&data), hero, "{states:?}");
        }
    }

    #[test]
    fn the_grid_splits_the_drive() {
        let mut data = Data {
            pinned_total: 4_100_000_000,
            cache_used: 2_700_000_000,
            ..Data::default()
        };
        data.accounts.push(AccountData {
            quota_used: 60_000_000_000,
            in_drive: 52_100_000_000,
            ..AccountData::default()
        });
        let split = Split::of(&data);
        assert_eq!(split.cloud, 45_300_000_000);
        assert_eq!((split.offline_cells, split.recent_cells), (13, 8));

        // Shared items can take more disk than the account has in Drive.
        data.accounts[0].in_drive = 1;
        let split = Split::of(&data);
        assert_eq!(split.cloud, 0);
        assert_eq!(split.offline_cells + split.recent_cells, CELLS);

        // A little is still visible, and nothing is nothing.
        data.accounts[0].in_drive = 1_000_000_000_000_000;
        assert_eq!(Split::of(&data).recent_cells, 1);
        assert_eq!(Split::of(&Data::default()), Split::default());
    }

    #[test]
    fn files_places_and_times_read_naturally() {
        assert_eq!(file_kind("a.docx"), ("doc", "DOC".into()));
        assert_eq!(file_kind("notas.md"), ("other", "MD".into()));
        assert_eq!(file_kind("a.html"), ("other", "HTML".into()));
        assert_eq!(file_kind("LEIAME"), ("other", String::new()));
        assert_eq!(file_kind(".bashrc"), ("other", String::new()));
        assert_eq!(
            place("My Drive/Sincro8/Comercial", Lang::PtBr),
            "Meu Drive › Sincro8 › Comercial"
        );
        assert_eq!(place("", Lang::PtBr), "");
        assert_eq!(time_left(30, 48, 4), "5 s");
        assert_eq!(time_left(0, 600, 2), "5 min");
        assert_eq!(time_left(0, 10, 0), "");
        let today = NaiveDate::from_ymd_opt(2026, 12, 31).unwrap();
        let day = |d| NaiveDate::from_ymd_opt(2026, 12, d).unwrap();
        assert_eq!(day_label(day(31), today, Lang::PtBr), "Hoje");
        assert_eq!(day_label(day(30), today, Lang::PtBr), "Ontem");
        assert_eq!(day_label(day(8), today, Lang::PtBr), "08/12");
        assert_eq!(day_label(day(8), today, Lang::En), "12/08");
    }

    #[test]
    fn the_folder_button_opens_what_the_accounts_share() {
        let at = |mount: &str| AccountData {
            mount: mount.into(),
            ..AccountData::default()
        };
        assert_eq!(common_folder(&[]), None);
        assert_eq!(common_folder(&[at("/h/G/a")]).unwrap(), "/h/G/a");
        assert_eq!(
            common_folder(&[at("/h/G/a"), at("/h/G/b")]).unwrap(),
            "/h/G"
        );
        assert_eq!(
            common_folder(&[at("/h/G/a"), at("/x/b")]).unwrap(),
            "/h/G/a"
        );
    }
}
