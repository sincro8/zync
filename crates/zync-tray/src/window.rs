//! The controller of the window: puts the state into the Slint models in the chosen
//! language, answers the callbacks (through the daemon client, or the demo data), shows
//! toasts and notifications, and keeps the tray icon in step.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use serde_json::json;
use slint::{ComponentHandle, ModelRc, SharedString, Timer, TimerMode, VecModel};
use tokio::sync::mpsc::UnboundedSender;
use zync_core::auth::LOGIN_TIMEOUT;
use zync_core::catalog::{format, tr, tr_plural};
use zync_core::config::{DeleteMode, DocsMode, Theme as ThemePref};
use zync_core::dbus::codes;
use zync_core::fmt;
use zync_core::i18n::{Lang, LanguagePref};
use zync_core::paths::Paths;

use crate::client::Command;
use crate::desktop;
use crate::folders::{Folder, Toggle, Tree};
use crate::model::{self, DOCS, Data, LANGS, POLL_CHOICES, THEMES, file_name};
use crate::tray::{self, TrayLink};
use crate::ui::{App, AppWindow, Theme, ToastItem};

thread_local! {
    static CONTROLLER: RefCell<Option<Rc<Controller>>> = const { RefCell::new(None) };
}

/// Runs `f` on the event loop with the controller (from any thread).
pub fn post(f: impl FnOnce(&Rc<Controller>) + Send + 'static) {
    let posted = slint::invoke_from_event_loop(move || {
        let controller = CONTROLLER.with(|c| c.borrow().clone());
        if let Some(controller) = controller {
            f(&controller);
        }
    });
    if let Err(err) = posted {
        tracing::debug!(%err, "the event loop is gone");
    }
}

/// How a request to the daemon ended (the window words it).
#[derive(Debug)]
pub enum Outcome {
    Paused {
        email: String,
        paused: bool,
    },
    AllPaused(bool),
    CacheCleared(u64),
    Removed(String),
    RemoveRefused(String),
    DocsChanged {
        email: String,
        mode: String,
    },
    Mounted(String),
    PinsAdded(u32),
    PinRemoved(String),
    Retried(u32),
    /// A code: `daemon_down`, or the name of a D-Bus error.
    Failed(String),
}

pub enum Backend {
    /// The prototype's fictitious data (`--demo`).
    Demo,
    Daemon(UnboundedSender<Command>),
}

const TOAST_TIME: Duration = Duration::from_secs(6);
const CACHE_LIMIT_RANGE: std::ops::RangeInclusive<u64> = 1..=2000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ToastAction {
    None,
    Activity,
}

struct Toast {
    item: ToastItem,
    action: ToastAction,
    _timer: Timer,
}

pub struct Controller {
    pub window: AppWindow,
    backend: Backend,
    runtime: tokio::runtime::Handle,
    paths: Paths,
    data: RefCell<Data>,
    lang: Cell<Lang>,
    system_dark: Cell<bool>,
    tree: RefCell<Option<Tree>>,
    toasts: RefCell<Vec<Toast>>,
    next_toast: Cell<i32>,
    login_url: RefCell<Option<String>>,
    login_deadline: Cell<Option<Instant>>,
    login_timer: Timer,
    /// The account being signed in again from its card (no onboarding after).
    reauth: RefCell<Option<String>>,
    /// The account of the onboarding screen.
    onboarding: RefCell<Option<String>>,
    /// The first data decides between the accounts and the login screen.
    first_data: Cell<bool>,
    applied_cache_limit: Cell<u64>,
    cache_limit_save: Timer,
    tray: RefCell<Option<TrayLink>>,
    visible: Cell<bool>,
}

/// The README section on publishing the Google app, the cure for weekly sign-ins.
const fn expiry_help(lang: Lang) -> &'static str {
    match lang {
        Lang::PtBr => {
            "https://github.com/sincro8/zync/blob/main/README.pt-BR.md#evitar-o-login-toda-semana"
        }
        Lang::En | Lang::Es => {
            "https://github.com/sincro8/zync/blob/main/README.md#avoid-signing-in-every-week"
        }
    }
}

impl Controller {
    pub fn install(
        window: AppWindow,
        backend: Backend,
        runtime: tokio::runtime::Handle,
        paths: Paths,
        data: Data,
    ) -> Rc<Self> {
        let controller = Rc::new(Self {
            window,
            backend,
            runtime,
            paths,
            data: RefCell::new(data),
            lang: Cell::new(Lang::from_env()),
            system_dark: Cell::new(true),
            tree: RefCell::new(None),
            toasts: RefCell::new(Vec::new()),
            next_toast: Cell::new(1),
            login_url: RefCell::new(None),
            login_deadline: Cell::new(None),
            login_timer: Timer::default(),
            reauth: RefCell::new(None),
            onboarding: RefCell::new(None),
            first_data: Cell::new(true),
            applied_cache_limit: Cell::new(0),
            cache_limit_save: Timer::default(),
            tray: RefCell::new(None),
            visible: Cell::new(false),
        });
        CONTROLLER.with(|c| *c.borrow_mut() = Some(controller.clone()));
        let app = controller.window.global::<App>();
        app.set_version(concat!("v", env!("CARGO_PKG_VERSION")).into());
        controller.wire();
        controller.apply_prefs(true);
        controller.render();
        controller
    }

    fn app(&self) -> App<'_> {
        self.window.global::<App>()
    }

    pub fn lang(&self) -> Lang {
        self.lang.get()
    }

    pub fn is_demo(&self) -> bool {
        matches!(self.backend, Backend::Demo)
    }

    fn send(&self, command: Command) {
        if let Backend::Daemon(tx) = &self.backend
            && tx.send(command).is_err()
        {
            tracing::warn!("the daemon client stopped");
        }
    }

    fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.runtime.spawn(future);
    }

    /// Runs `task` in the background; a failure is only logged, as `what` went wrong.
    fn spawn_logged<T>(
        &self,
        what: &'static str,
        task: impl Future<Output = anyhow::Result<T>> + Send + 'static,
    ) {
        self.spawn(async move {
            if let Err(err) = task.await {
                tracing::warn!(%err, "{what}");
            }
        });
    }

    /// A desktop notification, if the user wants them.
    fn notify_desktop(&self, summary: String, body: String, urgent: bool) {
        if !self.data.borrow().settings.notifications {
            return;
        }
        self.spawn(async move {
            if let Err(err) = desktop::notify(&summary, &body, urgent).await {
                tracing::debug!(%err, "no notification");
            }
        });
    }

    // ------------------------------------------------------------------ state

    /// New state from the daemon.
    pub fn update(&self, data: Data) {
        if *self.data.borrow() == data && !self.first_data.get() {
            return;
        }
        *self.data.borrow_mut() = data;
        if self.first_data.replace(false) {
            let none = self.data.borrow().accounts.is_empty();
            if none && self.app().get_route() == "home" {
                self.app().set_route("login".into());
            }
        }
        self.apply_prefs(false);
        self.render();
    }

    /// Theme and language from the settings (and the system for `system`).
    fn apply_prefs(&self, force: bool) {
        let settings = self.data.borrow().settings.clone();
        let app = self.app();
        let dark = match settings.theme {
            ThemePref::System => self.system_dark.get(),
            ThemePref::Dark => true,
            ThemePref::Light => false,
        };
        self.window.global::<Theme>().set_dark(dark);
        app.set_theme_index(model::index_of(&THEMES, &settings.theme));
        app.set_lang_index(model::index_of(&LANGS, &settings.language));
        let lang = Lang::resolve(settings.language);
        if force || lang != self.lang.get() {
            self.lang.set(lang);
            let code = match lang {
                Lang::PtBr => "",
                Lang::En => "en",
                Lang::Es => "es",
            };
            if let Err(err) = slint::select_bundled_translation(code) {
                tracing::warn!(%err, "could not switch the window language");
            }
            app.set_resolved_lang(match lang {
                Lang::PtBr => 1,
                Lang::En => 2,
                Lang::Es => 3,
            });
            if !force {
                self.render();
            }
        }
    }

    /// The system color scheme changed (xdg-desktop-portal).
    pub fn set_system_dark(&self, dark: bool) {
        self.system_dark.set(dark);
        self.apply_prefs(false);
    }

    fn render(&self) {
        let lang = self.lang.get();
        let data = self.data.borrow();
        let app = self.app();
        model::apply(&self.window, &data, lang, self.paths.home());
        let gib = data.settings.cache_limit_gib;
        if self.applied_cache_limit.replace(gib) != gib && !app.get_cache_limit_invalid() {
            let gib = i32::try_from(gib).unwrap_or(i32::MAX);
            app.set_cache_limit_gib(gib);
            app.set_cache_limit_text(gib.to_string().into());
        }
        let onboarding = self.onboarding.borrow().clone();
        if let Some(email) = onboarding
            && let Some(account) = data.accounts.iter().find(|a| a.email == email)
        {
            let first = app.get_onboarding_account().email != email.as_str();
            app.set_onboarding_account(model::account_item(account, lang, self.paths.home()));
            if first {
                app.set_onboarding_mount(desktop::tilde(&account.mount, self.paths.home()).into());
            }
        }
        self.render_tree();
        self.render_toasts();
        drop(data);
        self.update_tray();
    }

    fn update_tray(&self) {
        let state = tray::state(&self.data.borrow(), self.lang.get());
        if let Some(link) = self.tray.borrow().as_ref() {
            link.update(&self.runtime, state);
        }
    }

    pub fn set_tray(&self, link: TrayLink) {
        *self.tray.borrow_mut() = Some(link);
        self.update_tray();
    }

    // ------------------------------------------------------------- the window

    pub fn show(&self, route: &str) {
        tracing::info!(route, "showing the window");
        if !route.is_empty() {
            self.navigate(route);
        }
        if let Err(err) = self.window.show() {
            tracing::warn!(%err, "could not show the window");
        }
        self.visible.set(true);
        self.send(Command::SetVisible(true));
    }

    pub fn hide(&self) {
        if let Err(err) = self.window.hide() {
            tracing::debug!(%err, "could not hide the window");
        }
        self.hidden();
    }

    /// The window was closed: the tray stays.
    pub fn hidden(&self) {
        self.visible.set(false);
        self.app().set_dialog("".into());
        self.send(Command::SetVisible(false));
    }

    pub fn is_visible(&self) -> bool {
        self.visible.get()
    }

    /// Drops the native window the Slint winit backend makes by itself at startup.
    ///
    /// The backend gives every component a native window as soon as the event loop runs,
    /// shown or not. On X11 it stays unmapped and costs nothing. On Wayland a window is
    /// never hidden, only destroyed, so the empty `xdg_toplevel` (app_id `zync-tray`,
    /// never given a buffer) lingers and Plasma lists it in the task bar. A tray started
    /// with `--hidden` must be the icon alone, so the window is shown and hidden at once:
    /// Slint's hide destroys the native window on Wayland, and no frame is drawn in
    /// between. The next `show` makes it again, as after the close button.
    pub fn discard_hidden_native_window(self: &Rc<Self>) {
        use slint::winit_030::WinitWindowAccessor as _;
        use slint::winit_030::winit::raw_window_handle::{HasWindowHandle as _, RawWindowHandle};

        let controller = self.clone();
        let spawned = slint::spawn_local(async move {
            let native = match controller.window.window().winit_window().await {
                Ok(native) => native,
                Err(err) => {
                    tracing::warn!(%err, "no native window to discard");
                    return;
                }
            };
            let on_wayland = native
                .window_handle()
                .is_ok_and(|handle| matches!(handle.as_raw(), RawWindowHandle::Wayland(_)));
            // Slint only destroys a hidden window that nobody else holds on to.
            drop(native);
            if !on_wayland || controller.is_visible() {
                return;
            }
            // Not `Controller::show`/`hide`: the window was never really shown, so the
            // state and the daemon client must not hear about it.
            if let Err(err) = controller.window.show() {
                tracing::warn!(%err, "could not show the window to discard it");
                return;
            }
            if let Err(err) = controller.window.hide() {
                tracing::warn!(%err, "could not discard the native window");
                return;
            }
            tracing::info!("discarded the native window made while hidden");
        });
        if let Err(err) = spawned {
            tracing::warn!(%err, "could not schedule the discard of the native window");
        }
    }

    pub fn quit(&self) {
        if let Some(link) = self.tray.borrow_mut().take() {
            link.shutdown(&self.runtime);
        }
        if let Err(err) = slint::quit_event_loop() {
            tracing::debug!(%err, "the event loop already ended");
        }
    }

    /// "Pausar sincronização" / "Retomar" of the tray menu.
    pub fn pause_all_from_tray(&self, paused: bool) {
        self.request(Command::PauseAll(paused));
    }

    /// "Sair do Zync": stops `zyncd` (which unmounts the folders), then the tray.
    pub fn quit_all(&self) {
        if self.is_demo() {
            self.quit();
        } else {
            self.send(Command::Quit);
        }
    }

    pub fn navigate(&self, route: &str) {
        let app = self.app();
        if route == "login" && app.get_login_state() != "waiting" {
            app.set_login_state("idle".into());
            app.set_login_error("".into());
        }
        app.set_dialog("".into());
        app.set_route(route.into());
    }

    // ------------------------------------------------------------------ toasts

    fn toast(&self, tone: &'static str, text: String) {
        self.toast_with(tone, text, ToastAction::None);
    }

    fn toast_with(&self, tone: &'static str, text: String, action: ToastAction) {
        let id = self.next_toast.get();
        self.next_toast.set(id + 1);
        let label = match action {
            ToastAction::None => "",
            ToastAction::Activity => tr(self.lang.get(), "Ver"),
        };
        let timer = Timer::default();
        timer.start(TimerMode::SingleShot, TOAST_TIME, move || {
            post(move |c| c.dismiss_toast(id));
        });
        let mut toasts = self.toasts.borrow_mut();
        toasts.push(Toast {
            item: ToastItem {
                id,
                tone: tone.into(),
                text: text.into(),
                action: label.into(),
            },
            action,
            _timer: timer,
        });
        // At most three at once, newest last.
        while toasts.len() > 3 {
            toasts.remove(0);
        }
        drop(toasts);
        self.render_toasts();
    }

    fn dismiss_toast(&self, id: i32) {
        self.toasts.borrow_mut().retain(|toast| toast.item.id != id);
        self.render_toasts();
    }

    fn render_toasts(&self) {
        let items: Vec<ToastItem> = self
            .toasts
            .borrow()
            .iter()
            .map(|toast| toast.item.clone())
            .collect();
        self.app()
            .set_toasts(ModelRc::from(Rc::new(VecModel::from(items))));
    }

    // ------------------------------------------------------------------- login

    fn sign_in(&self) {
        let app = self.app();
        app.set_login_error("".into());
        if self.is_demo() {
            self.login_started("https://accounts.google.com/o/oauth2/v2/auth?demo");
            return;
        }
        app.set_login_state("waiting".into());
        self.send(Command::SignIn);
    }

    pub fn login_started(&self, url: &str) {
        *self.login_url.borrow_mut() = Some(url.to_owned());
        if !self.is_demo() {
            desktop::open(url);
        }
        let reauth = self.reauth.borrow().clone();
        if let Some(email) = reauth {
            let text = format(
                tr(
                    self.lang.get(),
                    "Conclua o login no navegador para reautenticar {0}",
                ),
                &[&email],
            );
            self.toast("info", text);
            return;
        }
        let app = self.app();
        app.set_login_state("waiting".into());
        self.login_deadline
            .set(Some(Instant::now() + LOGIN_TIMEOUT));
        self.tick_login();
        self.login_timer
            .start(TimerMode::Repeated, Duration::from_secs(1), || {
                post(|c| c.tick_login());
            });
    }

    fn tick_login(&self) {
        let Some(deadline) = self.login_deadline.get() else {
            self.login_timer.stop();
            return;
        };
        let left = deadline.saturating_duration_since(Instant::now()).as_secs();
        self.app()
            .set_login_countdown(format!("{}:{:02}", left / 60, left % 60).into());
    }

    fn end_login(&self) {
        self.login_deadline.set(None);
        self.login_timer.stop();
        *self.login_url.borrow_mut() = None;
    }

    pub fn login_failed(&self, code: &str) {
        self.end_login();
        if let Some(email) = self.reauth.borrow_mut().take() {
            let text = format(
                tr(self.lang.get(), "Não foi possível reautenticar {0}"),
                &[&email],
            );
            self.toast("danger", text);
            return;
        }
        let app = self.app();
        app.set_login_state("error".into());
        app.set_login_error(code.into());
        if app.get_route() != "login" {
            app.set_route("login".into());
        }
    }

    pub fn account_added(&self, email: &str) {
        self.end_login();
        let lang = self.lang.get();
        let app = self.app();
        app.set_login_state("idle".into());
        if self.reauth.borrow_mut().take().is_some() {
            self.toast("success", tr(lang, "Conta conectada").to_owned());
            return;
        }
        // Only a sign-in started here goes on to the onboarding.
        if app.get_route() != "login" {
            return;
        }
        self.start_onboarding(email);
        self.toast("success", tr(lang, "Conta conectada").to_owned());
        self.send(Command::Refresh);
    }

    /// The first setup of a new account: mount point, Docs mode, autostart.
    pub fn start_onboarding(&self, email: &str) {
        let app = self.app();
        *self.onboarding.borrow_mut() = Some(email.to_owned());
        let settings = self.data.borrow().settings.clone();
        app.set_onboarding_docs(model::index_of(&DOCS, &settings.docs_mode));
        app.set_onboarding_autostart(settings.autostart);
        // The mount point comes with the account's data (`render`).
        app.set_onboarding_account(Default::default());
        self.navigate("onboarding");
        self.render();
    }

    fn finish_onboarding(&self) {
        let app = self.app();
        let Some(email) = self.onboarding.borrow_mut().take() else {
            self.navigate("home");
            return;
        };
        let mount = desktop::expand(app.get_onboarding_mount().as_str(), self.paths.home());
        let docs = model::choice(&DOCS, app.get_onboarding_docs())
            .unwrap_or(DocsMode::Shortcut)
            .as_str();
        let autostart = app.get_onboarding_autostart();
        self.save_autostart(autostart);
        let current = self
            .data
            .borrow()
            .accounts
            .iter()
            .find(|a| a.email == email)
            .map(|a| (a.mount.clone(), a.docs_mode.clone()));
        let mount_text = mount.display().to_string();
        let changed = current.is_none_or(|(m, d)| m != mount_text || d != docs);
        if changed && !self.is_demo() {
            self.send(Command::SetAccountOptions {
                email,
                mount: mount_text,
                docs: docs.to_owned(),
                mounted: true,
            });
        } else {
            self.outcome(Outcome::Mounted(mount_text));
        }
        app.set_onboarding_account(Default::default());
        self.navigate("home");
    }

    fn choose_mount(&self) {
        let title = tr(self.lang.get(), "Pasta de montagem").to_owned();
        let start = desktop::expand(
            self.app().get_onboarding_mount().as_str(),
            self.paths.home(),
        );
        let start = start.ancestors().find(|dir| dir.is_dir()).map_or_else(
            || self.paths.home().to_path_buf(),
            std::path::Path::to_path_buf,
        );
        let home = self.paths.home().to_path_buf();
        self.spawn(async move {
            match desktop::choose_folder(&title, &start).await {
                Ok(Some(path)) => {
                    let shown = desktop::tilde(&path.display().to_string(), &home);
                    post(move |c| c.app().set_onboarding_mount(shown.into()));
                }
                Ok(None) => {}
                Err(err) => tracing::warn!(%err, "no folder picker"),
            }
        });
    }

    // ------------------------------------------------------------- daemon news

    pub fn conflict(&self, email: &str, path: &str, copy: &str) {
        let lang = self.lang.get();
        let text = format(
            tr(lang, "Conflito em {0} — salvamos uma cópia ao lado."),
            &[file_name(path)],
        );
        self.toast_with("warning", text.clone(), ToastAction::Activity);
        let body = format(tr(lang, "A sua versão está em {0}."), &[file_name(copy)]);
        self.notify_desktop(format!("{text} ({email})"), body, false);
    }

    pub fn daemon_error(&self, email: &str, code: &str, path: &str) {
        let lang = self.lang.get();
        let text = match code {
            codes::QUOTA_EXCEEDED => tr(
                lang,
                "O armazenamento do Google Drive está cheio: as alterações esperam na fila.",
            ),
            codes::AUTH_EXPIRED => tr(
                lang,
                "O acesso expirou. Entre de novo para retomar a sincronização.",
            ),
            codes::PERMISSION_DENIED => tr(
                lang,
                "O Drive recusou uma alteração por falta de permissão.",
            ),
            codes::MOUNT_FAILED => tr(lang, "Não foi possível montar a pasta da conta."),
            _ => tr(
                lang,
                "Falha ao falar com o Google Drive. Nova tentativa em breve.",
            ),
        };
        let name = file_name(path);
        let body = if name.is_empty() {
            text.to_owned()
        } else {
            format!("{text} ({name})")
        };
        self.toast("danger", format!("{email}: {body}"));
        self.notify_desktop(email.to_owned(), body, true);
    }

    pub fn outcome(&self, outcome: Outcome) {
        let lang = self.lang.get();
        let (tone, text) = match outcome {
            Outcome::Paused { email, paused } => (
                "info",
                format(
                    if paused {
                        tr(lang, "{0} pausada")
                    } else {
                        tr(lang, "{0} retomada")
                    },
                    &[&email],
                ),
            ),
            Outcome::AllPaused(paused) => (
                "info",
                if paused {
                    tr(lang, "Sincronização pausada")
                } else {
                    tr(lang, "Sincronização retomada")
                }
                .to_owned(),
            ),
            Outcome::CacheCleared(0) => (
                "info",
                tr(lang, "Nada para limpar: o cache só tem pastas offline").to_owned(),
            ),
            Outcome::CacheCleared(freed) => (
                "success",
                format(
                    tr(lang, "Cache limpo: {0} liberados"),
                    &[&fmt::bytes(freed, lang)],
                ),
            ),
            Outcome::Removed(email) => ("success", format(tr(lang, "{0} removida"), &[&email])),
            Outcome::RemoveRefused(email) => (
                "warning",
                format(
                    tr(
                        lang,
                        "{0} tem alterações que ainda não chegaram ao Drive. Espere a fila esvaziar e tente de novo.",
                    ),
                    &[&email],
                ),
            ),
            Outcome::DocsChanged { email, mode } => {
                let label = if mode == "export" {
                    tr(lang, "Exportar Office")
                } else {
                    tr(lang, "Atalhos")
                };
                (
                    "success",
                    format(tr(lang, "Google Docs em {0}: {1}"), &[&email, label]),
                )
            }
            Outcome::Mounted(path) => (
                "success",
                format(
                    tr(lang, "Drive montado em {0}"),
                    &[&desktop::tilde(&path, self.paths.home())],
                ),
            ),
            Outcome::PinsAdded(n) => (
                "success",
                tr_plural(
                    lang,
                    "{n} pasta adicionada ao offline",
                    "{n} pastas adicionadas ao offline",
                    u64::from(n),
                )
                .replace("{n}", &n.to_string()),
            ),
            Outcome::PinRemoved(path) => {
                ("info", format(tr(lang, "{0} saiu do offline"), &[&path]))
            }
            Outcome::Retried(0) => (
                "info",
                tr(lang, "Nenhuma alteração esperando nova tentativa").to_owned(),
            ),
            Outcome::Retried(_) => ("info", tr(lang, "Tentando enviar de novo").to_owned()),
            Outcome::Failed(code) => (
                "danger",
                if code == "daemon_down" {
                    tr(
                        lang,
                        "O zyncd não está rodando. Inicie com systemctl --user start zync.",
                    )
                } else {
                    tr(
                        lang,
                        "Não foi possível concluir. Veja os logs em Preferências › Sobre.",
                    )
                }
                .to_owned(),
            ),
        };
        self.toast(tone, text);
        self.send(Command::Refresh);
    }

    // ------------------------------------------------------------- settings

    /// Saves keys of `[defaults]`: through the daemon, and in the window right away.
    fn save_settings(&self, patch: serde_json::Value) {
        {
            let mut data = self.data.borrow_mut();
            match data.settings.merged(&patch.to_string()) {
                Ok(settings) => data.settings = settings,
                Err(err) => {
                    tracing::warn!(%err, "invalid settings from the window");
                    return;
                }
            }
        }
        self.send(Command::SetConfig(patch));
        self.apply_prefs(false);
        self.render();
    }

    /// Settings changed from outside the window's controls (`--snapshot`).
    pub fn apply_settings(&self, patch: serde_json::Value) {
        self.save_settings(patch);
    }

    /// Back to the prototype's data, with nothing open (`--snapshot`).
    /// Captures: the first account in `state` (all of them, but for `needs_reauth`) and
    /// nothing moving.
    pub fn demo_state(&self, state: &str) {
        {
            let mut data = self.data.borrow_mut();
            data.transfers.clear();
            if state == "idle" {
                data.queue_length = 0;
            }
            for (index, account) in data.accounts.iter_mut().enumerate() {
                let hit = index == 0 || state != "needs_reauth";
                account.state = if hit { state } else { "idle" }.to_owned();
                account.last_sync = chrono::Utc::now().timestamp() - 130;
            }
        }
        self.render();
    }

    pub fn reset_demo(&self) {
        *self.data.borrow_mut() = crate::demo::data();
        self.toasts.borrow_mut().clear();
        *self.tree.borrow_mut() = None;
        *self.onboarding.borrow_mut() = None;
        self.end_login();
        let app = self.app();
        app.set_dialog("".into());
        app.set_login_state("idle".into());
        app.set_login_error("".into());
        app.set_activity_filter(0);
        app.set_cache_limit_invalid(false);
        self.render();
    }

    fn save_autostart(&self, enabled: bool) {
        if !self.is_demo()
            && let Err(err) = desktop::set_autostart(&self.paths, enabled)
        {
            tracing::warn!(%err, "could not change the autostart entry");
        }
        self.save_settings(json!({ "autostart": enabled }));
    }

    fn cache_limit_edited(&self, text: &str) {
        let app = self.app();
        let value = text
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|n| CACHE_LIMIT_RANGE.contains(n));
        app.set_cache_limit_invalid(value.is_none());
        let Some(gib) = value else {
            self.cache_limit_save.stop();
            return;
        };
        // Saved after a pause in typing: "20" must not pass through a 2 GB limit.
        self.cache_limit_save.start(
            TimerMode::SingleShot,
            Duration::from_millis(900),
            move || {
                post(move |c| {
                    c.applied_cache_limit.set(gib);
                    c.save_settings(json!({ "cache_limit_gib": gib }));
                });
            },
        );
    }

    // ---------------------------------------------------------- offline dialog

    fn open_pins_dialog(&self) {
        if self.data.borrow().accounts.is_empty() {
            let text = tr(self.lang.get(), "Conecte uma conta antes de marcar pastas").to_owned();
            self.toast("info", text);
            return;
        }
        let app = self.app();
        app.set_dialog_account(0);
        self.load_tree(0);
        app.set_dialog("pins".into());
    }

    fn load_tree(&self, index: usize) {
        let Some(email) = self
            .data
            .borrow()
            .accounts
            .get(index)
            .map(|a| a.email.clone())
        else {
            return;
        };
        *self.tree.borrow_mut() = Some(Tree::new(&email));
        self.list_folders(&email, "");
        self.render_tree();
    }

    fn list_folders(&self, email: &str, path: &str) {
        if self.is_demo() {
            let folders = crate::demo::folders(email, path);
            self.folders_listed(email, path, folders);
        } else {
            self.send(Command::ListFolders {
                email: email.to_owned(),
                path: path.to_owned(),
            });
        }
    }

    pub fn folders_listed(&self, email: &str, path: &str, folders: Vec<Folder>) {
        let expand = {
            let mut tree = self.tree.borrow_mut();
            let Some(tree) = tree.as_mut().filter(|tree| tree.email == email) else {
                return;
            };
            tree.listed(path, folders);
            // The dialog opens on My Drive, expanded like in the prototype.
            if path.is_empty() {
                let tops: Vec<String> = tree.roots.iter().map(|f| f.path.clone()).collect();
                tops.into_iter()
                    .filter(|top| top != "Shared with me")
                    .filter_map(|top| match tree.expand(&top) {
                        Toggle::List(path) => Some(path),
                        Toggle::Done => None,
                    })
                    .collect()
            } else {
                Vec::new()
            }
        };
        for path in expand {
            self.list_folders(email, &path);
        }
        self.render_tree();
    }

    fn render_tree(&self) {
        let lang = self.lang.get();
        let tree = self.tree.borrow();
        let Some(tree) = tree.as_ref() else {
            return;
        };
        let app = self.app();
        app.set_folders(ModelRc::from(Rc::new(VecModel::from(tree.rows(lang)))));
        let selected = tree.selected();
        let bytes: u64 = selected.iter().map(|(_, size)| size).sum();
        app.set_pins_selected(i32::try_from(selected.len()).unwrap_or(i32::MAX));
        app.set_pins_estimate(fmt::bytes(bytes, lang).into());
    }

    fn toggle_folder(&self, index: usize) {
        let request = {
            let mut tree = self.tree.borrow_mut();
            tree.as_mut()
                .map(|tree| (tree.email.clone(), tree.toggle(index)))
        };
        if let Some((email, Toggle::List(path))) = request {
            self.list_folders(&email, &path);
        }
        self.render_tree();
    }

    fn add_pins(&self) {
        let Some((email, selected)) = self
            .tree
            .borrow()
            .as_ref()
            .map(|tree| (tree.email.clone(), tree.selected()))
        else {
            return;
        };
        self.app().set_dialog("".into());
        *self.tree.borrow_mut() = None;
        let paths: Vec<String> = selected.into_iter().map(|(path, _)| path).collect();
        if self.is_demo() {
            let n = u32::try_from(paths.len()).unwrap_or(u32::MAX);
            let mut data = self.data.borrow_mut();
            for path in paths {
                data.pins.push(model::PinData {
                    email: email.clone(),
                    path,
                    ..Default::default()
                });
            }
            drop(data);
            self.outcome(Outcome::PinsAdded(n));
            self.render();
        } else {
            self.send(Command::Pin { email, paths });
        }
    }

    // ------------------------------------------------------------- callbacks

    fn account_mount(&self, email: &str) -> Option<String> {
        self.data
            .borrow()
            .accounts
            .iter()
            .find(|a| a.email == email)
            .map(|a| a.mount.clone())
    }

    /// Demo: the prototype's answer, without a daemon.
    fn demo(&self, command: Command) {
        let outcome = match command {
            Command::SetPaused { email, paused } => {
                let mut data = self.data.borrow_mut();
                if let Some(a) = data.accounts.iter_mut().find(|a| a.email == email) {
                    a.paused = paused;
                    a.state = if paused { "paused" } else { "idle" }.to_owned();
                }
                Outcome::Paused { email, paused }
            }
            Command::PauseAll(paused) => {
                let mut data = self.data.borrow_mut();
                for a in &mut data.accounts {
                    a.paused = paused;
                    a.state = if paused { "paused" } else { "idle" }.to_owned();
                }
                Outcome::AllPaused(paused)
            }
            Command::ClearCache(_) => Outcome::CacheCleared(1_200_000_000),
            Command::RemoveAccount(email) => {
                self.data.borrow_mut().accounts.retain(|a| a.email != email);
                Outcome::Removed(email)
            }
            Command::SetAccountOptions { email, docs, .. } => {
                let mut data = self.data.borrow_mut();
                if let Some(a) = data.accounts.iter_mut().find(|a| a.email == email) {
                    a.docs_mode.clone_from(&docs);
                }
                Outcome::DocsChanged { email, mode: docs }
            }
            Command::Unpin { email, path } => {
                self.data
                    .borrow_mut()
                    .pins
                    .retain(|p| !(p.email == email && p.path == path));
                Outcome::PinRemoved(path)
            }
            Command::RetryQueue(_) => Outcome::Retried(1),
            _ => return,
        };
        self.outcome(outcome);
        self.render();
    }

    fn request(&self, command: Command) {
        if self.is_demo() {
            self.demo(command);
        } else {
            self.send(command);
        }
    }

    fn wire(self: &Rc<Self>) {
        let app = self.app();
        let weak = Rc::downgrade(self);
        let with = move |f: &dyn Fn(&Rc<Controller>)| {
            if let Some(c) = weak.upgrade() {
                f(&c);
            }
        };
        macro_rules! on {
            ($setter:ident, |$c:ident $(, $arg:ident : $ty:ty)*| $body:expr) => {{
                let with = with.clone();
                app.$setter(move |$($arg: $ty),*| with(&|$c: &Rc<Controller>| { $(let $arg = $arg.clone();)* $body; }));
            }};
        }

        on!(on_navigate, |c, route: SharedString| c
            .navigate(route.as_str()));
        on!(on_sign_in, |c| c.sign_in());
        on!(on_cancel_sign_in, |c| {
            c.end_login();
            c.app().set_login_state("idle".into());
            c.send(Command::CancelSignIn);
        });
        on!(on_reopen_browser, |c| {
            if let Some(url) = c.login_url.borrow().clone() {
                if !c.is_demo() {
                    desktop::open(&url);
                }
                let text =
                    tr(c.lang(), "Abrimos a página de login no navegador de novo").to_owned();
                c.toast("info", text);
            }
        });
        on!(on_copy_link, |c| {
            if let Some(url) = c.login_url.borrow().clone() {
                let text = tr(c.lang(), "Link de login copiado").to_owned();
                if !c.is_demo() {
                    c.spawn_logged("could not copy the link", async move {
                        desktop::copy(&url).await
                    });
                }
                c.toast("success", text);
            }
        });
        on!(on_choose_mount, |c| c.choose_mount());
        on!(on_finish_onboarding, |c| c.finish_onboarding());
        on!(on_open_folder, |c, email: SharedString| {
            // Empty: the folder that holds every account.
            let folder = if email.is_empty() {
                model::common_folder(&c.data.borrow().accounts)
            } else {
                c.account_mount(email.as_str())
            };
            if let Some(folder) = folder
                && !c.is_demo()
            {
                desktop::open(folder);
            }
        });
        on!(
            on_open_parent,
            |c, email: SharedString, parent: SharedString| {
                if let Some(mount) = c.account_mount(email.as_str())
                    && !c.is_demo()
                {
                    desktop::open(std::path::Path::new(&mount).join(parent.as_str()));
                }
            }
        );
        on!(on_set_paused, |c, email: SharedString, paused: bool| {
            c.request(Command::SetPaused {
                email: email.to_string(),
                paused,
            });
        });
        on!(on_reauth, |c, email: SharedString| {
            *c.reauth.borrow_mut() = Some(email.to_string());
            if c.is_demo() {
                c.login_started("");
            } else {
                c.send(Command::SignIn);
            }
        });
        on!(on_clear_account_cache, |c, email: SharedString| {
            c.request(Command::ClearCache(Some(email.to_string())));
        });
        on!(on_switch_docs, |c, email: SharedString| {
            let account = c
                .data
                .borrow()
                .accounts
                .iter()
                .find(|a| a.email == email.as_str())
                .map(|a| (a.mount.clone(), a.docs_mode.clone()));
            if let Some((mount, docs)) = account {
                let docs = if docs == "export" {
                    "shortcut"
                } else {
                    "export"
                };
                c.request(Command::SetAccountOptions {
                    email: email.to_string(),
                    mount,
                    docs: docs.to_owned(),
                    mounted: false,
                });
            }
        });
        on!(on_remove_account, |c, email: SharedString| {
            c.request(Command::RemoveAccount(email.to_string()));
        });
        on!(on_pause_all, |c, paused: bool| c
            .request(Command::PauseAll(paused)));
        on!(on_open_pins_dialog, |c| c.open_pins_dialog());
        on!(on_pins_account_changed, |c, index: i32| {
            c.load_tree(usize::try_from(index).unwrap_or(0));
        });
        on!(on_toggle_folder, |c, index: i32| {
            c.toggle_folder(usize::try_from(index).unwrap_or(usize::MAX));
        });
        on!(on_check_folder, |c, index: i32, checked: bool| {
            if let Some(tree) = c.tree.borrow_mut().as_mut() {
                tree.check(usize::try_from(index).unwrap_or(usize::MAX), checked);
            }
            c.render_tree();
        });
        on!(on_add_pins, |c| c.add_pins());
        on!(
            on_remove_pin,
            |c, email: SharedString, path: SharedString| {
                c.request(Command::Unpin {
                    email: email.to_string(),
                    path: path.to_string(),
                });
            }
        );
        on!(on_cache_limit_edited, |c, text: SharedString| c
            .cache_limit_edited(text.as_str()));
        on!(on_clear_all_cache, |c| c.request(Command::ClearCache(None)));
        on!(on_set_poll, |c, index: i32| {
            let secs = model::choice(&POLL_CHOICES, index).unwrap_or(30);
            c.save_settings(json!({ "poll_interval_secs": secs }));
        });
        on!(on_set_docs, |c, index: i32| {
            let mode = model::choice(&DOCS, index).unwrap_or(DocsMode::Shortcut);
            c.save_settings(json!({ "docs_mode": mode }));
        });
        on!(on_set_delete, |c, permanent: bool| {
            let mode = if permanent {
                DeleteMode::Permanent
            } else {
                DeleteMode::Trash
            };
            c.save_settings(json!({ "delete_mode": mode }));
        });
        on!(on_set_autostart, |c, enabled: bool| c
            .save_autostart(enabled));
        on!(on_set_notifications, |c, enabled: bool| {
            c.save_settings(json!({ "notifications": enabled }));
        });
        on!(on_set_theme, |c, index: i32| {
            let theme = model::choice(&THEMES, index).unwrap_or(ThemePref::System);
            c.save_settings(json!({ "theme": theme }));
        });
        on!(on_set_lang, |c, index: i32| {
            let language = model::choice(&LANGS, index).unwrap_or(LanguagePref::System);
            c.save_settings(json!({ "language": language }));
        });
        on!(on_open_logs, |c| {
            let paths = c.paths.clone();
            c.spawn_logged("could not save the logs", async move {
                desktop::open_logs(&paths).await
            });
        });
        on!(on_open_licenses, |c| {
            let paths = c.paths.clone();
            c.spawn_logged("could not save the licenses", async move {
                desktop::open_licenses(&paths).await
            });
        });
        on!(on_report_problem, |c| {
            let paths = c.paths.clone();
            let states: Vec<String> = c
                .data
                .borrow()
                .accounts
                .iter()
                .map(|a| {
                    if a.error_code.is_empty() {
                        a.state.clone()
                    } else {
                        format!("{} ({})", a.state, a.error_code)
                    }
                })
                .collect();
            let text = tr(
                c.lang(),
                "Relatório salvo com versões e logs, sem e-mails. Anexe ao reportar o problema.",
            )
            .to_owned();
            c.toast("info", text);
            c.spawn_logged("could not write the report", async move {
                desktop::write_report(&paths, &states).await
            });
        });
        on!(on_explain_expiry, |c| {
            desktop::open(expiry_help(c.lang.get()));
        });
        on!(on_manage_storage, |c, email: SharedString| {
            if !c.is_demo() {
                desktop::open(format!(
                    "https://drive.google.com/settings/storage?authuser={email}"
                ));
            }
        });
        on!(on_retry_uploads, |c, email: SharedString| {
            c.request(Command::RetryQueue(email.to_string()));
        });
        on!(on_dismiss_toast, |c, id: i32| c.dismiss_toast(id));
        on!(on_toast_action, |c, id: i32| {
            let action = c
                .toasts
                .borrow()
                .iter()
                .find(|t| t.item.id == id)
                .map(|t| t.action);
            if action == Some(ToastAction::Activity) {
                c.navigate("activity");
            }
            c.dismiss_toast(id);
        });

        let weak = Rc::downgrade(self);
        self.window.window().on_close_requested(move || {
            if let Some(c) = weak.upgrade() {
                c.hidden();
            }
            slint::CloseRequestResponse::HideWindow
        });
    }
}
