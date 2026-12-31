//! The daemon: the accounts it runs (mount, changes poller, offline folders, upload queue),
//! what each is doing, and the recent activity. The D-Bus interface (`service`) is a thin
//! layer over this (ADR 0011).
//!
//! Accounts are referred to by an index in logs at `info` and above; e-mails only go out
//! over D-Bus, to the user's own session.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::{Notify, watch};
use tokio::task::{JoinHandle, JoinSet};
use zync_core::Email;
use zync_core::account::{Account, AccountOptions, PathError, SyncEvent};
use zync_core::auth::{
    AuthError, AuthProvider, OAuthClient, OAuthEndpoints, OAuthProvider, Secret, SignedOutProvider,
    TokenStore,
};
use zync_core::cache::CacheBudget;
use zync_core::config::{AccountConfig, Config, ConfigError, DocsMode};
use zync_core::dbus::{
    AccountDetailsRow, AccountRow, AccountState, ActivityRow, DaemonError, FolderRow, OBJECT_PATH,
    PinRow, TransferRow, actions, codes, states,
};
use zync_core::docs::web_url;
use zync_core::drive::{DriveClient, DriveError, DriveOptions};
use zync_core::paths::Paths;
use zync_core::store::LocalState;
use zync_core::sync::{
    KernelCache, NoKernelCache, SyncError, poll_changes, reconcile_pins, run_uploads,
};
use zync_fuse::Mounted;

/// Longest wait between polls while Drive is unreachable.
const MAX_BACKOFF: Duration = Duration::from_secs(5 * 60);
/// How often the cache is brought back under its limit, besides before each download.
const EVICTION_INTERVAL: Duration = Duration::from_secs(5 * 60);
/// How long stopping waits for the operation the upload queue is running (below the D-Bus
/// call timeout of 25 s); an upload cut off resumes on the next start.
const UPLOAD_GRACE: Duration = Duration::from_secs(20);
const ACTIVITY_LIMIT: usize = 500;
/// How often states and transfers are looked at for signals.
const MONITOR_TICK: Duration = Duration::from_secs(1);
/// How often the account name and quota are fetched again.
const ABOUT_MAX_AGE: Duration = Duration::from_secs(5 * 60);
pub(crate) const INTERFACE: &str = "org.zync.Daemon1";

pub struct DaemonOptions {
    /// Where tokens are kept: the keyring (a file store in tests).
    pub tokens: Arc<dyn TokenStore>,
    pub drive: DriveOptions,
    /// Google's sign-in endpoints (a mock server in tests).
    pub oauth: OAuthEndpoints,
    pub upload_delay: Duration,
}

/// What the background work of an account last saw.
#[derive(Default)]
struct Health {
    offline: AtomicBool,
    needs_reauth: AtomicBool,
    /// A code of [`codes`] until something succeeds again.
    error: Mutex<Option<&'static str>>,
    /// Unix seconds of the last successful changes poll (0: never).
    last_sync: AtomicI64,
    /// Display name, quota used and limit (0: unlimited), from `about`.
    about: Mutex<Option<(String, u64, u64)>>,
    /// Bytes of the account in Drive itself, without Gmail and Photos (0: not known yet).
    in_drive: AtomicU64,
}

impl Health {
    fn error(&self) -> Option<&'static str> {
        *lock(&self.error)
    }

    fn set_error(&self, code: Option<&'static str>) {
        *lock(&self.error) = code;
    }
}

struct SyncTasks {
    poller: JoinHandle<()>,
    uploads: JoinHandle<()>,
    stop: watch::Sender<bool>,
}

struct Runtime {
    index: usize,
    account: Arc<Account>,
    mounted: Option<Mounted>,
    kernel: Arc<dyn KernelCache>,
    health: Arc<Health>,
    /// Asks the poller for a pass now (after a pin).
    wake: Arc<Notify>,
    /// `None` while paused.
    sync: Option<SyncTasks>,
    /// The sync tasks of a pause, still finishing.
    stopping: Option<JoinHandle<()>>,
    events: JoinHandle<()>,
    last_state: Option<AccountState>,
}

pub struct Daemon {
    pub(crate) paths: Paths,
    pub(crate) options: DaemonOptions,
    config: Mutex<Config>,
    budget: Arc<CacheBudget>,
    poll_secs: Arc<AtomicU64>,
    accounts: tokio::sync::Mutex<BTreeMap<Email, Runtime>>,
    /// Accounts that could not start (shown with `mount_failed`).
    failed: Mutex<BTreeSet<Email>>,
    next_index: AtomicUsize,
    pub(crate) login: Mutex<Option<JoinHandle<()>>>,
    activity: Mutex<VecDeque<ActivityRow>>,
    bus: OnceLock<zbus::Connection>,
    quit: Notify,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub(crate) fn failed(err: impl std::fmt::Display) -> DaemonError {
    DaemonError::Failed(err.to_string())
}

/// What is wrong with a configuration, without the generic prefix (clients add their own).
fn invalid_config(err: ConfigError) -> DaemonError {
    DaemonError::InvalidConfig(match err {
        ConfigError::Invalid(detail) => detail,
        other => other.to_string(),
    })
}

fn parse_email(raw: &str) -> Result<Email, DaemonError> {
    Email::parse(raw).map_err(|_| DaemonError::NoSuchAccount(raw.to_owned()))
}

fn no_such_account(email: &Email) -> DaemonError {
    DaemonError::NoSuchAccount(email.to_string())
}

fn path_error(err: PathError) -> DaemonError {
    match err {
        PathError::NotFound(path) | PathError::NotADirectory(path) => DaemonError::NotFound(path),
        PathError::Sync(err) => failed(err),
    }
}

fn needs_reauth(err: &SyncError) -> bool {
    matches!(
        err,
        SyncError::Drive(DriveError::Auth(AuthError::NeedsReauth) | DriveError::Unauthorized)
    )
}

impl Daemon {
    pub fn new(paths: Paths, config: Config, options: DaemonOptions) -> Arc<Self> {
        let budget = CacheBudget::new(config.defaults.cache_limit_bytes());
        let poll_secs = Arc::new(AtomicU64::new(config.defaults.poll_interval_secs));
        Arc::new(Self {
            paths,
            options,
            config: Mutex::new(config),
            budget,
            poll_secs,
            accounts: tokio::sync::Mutex::new(BTreeMap::new()),
            failed: Mutex::new(BTreeSet::new()),
            next_index: AtomicUsize::new(0),
            login: Mutex::new(None),
            activity: Mutex::new(VecDeque::new()),
            bus: OnceLock::new(),
            quit: Notify::new(),
        })
    }

    /// Signals go out on this connection from now on.
    pub fn attach_bus(&self, connection: zbus::Connection) {
        let _ = self.bus.set(connection);
    }

    pub(crate) fn config(&self) -> MutexGuard<'_, Config> {
        lock(&self.config)
    }

    /// Applies `edit` to a copy of the configuration, validates and saves it, and only then
    /// makes it the live one: a failed save leaves memory and `config.toml` the same.
    fn commit_config<T>(
        &self,
        edit: impl FnOnce(&mut Config) -> Result<T, DaemonError>,
    ) -> Result<T, DaemonError> {
        let mut config = self.config();
        let mut next = config.clone();
        let output = edit(&mut next)?;
        next.validate().map_err(invalid_config)?;
        next.save(&self.paths.config_file()).map_err(failed)?;
        *config = next;
        Ok(output)
    }

    pub(crate) async fn signal<B>(&self, name: &str, body: &B)
    where
        B: serde::Serialize + zbus::zvariant::DynamicType,
    {
        let Some(connection) = self.bus.get() else {
            return;
        };
        let sent = connection
            .emit_signal(
                None::<zbus::names::BusName<'_>>,
                OBJECT_PATH,
                INTERFACE,
                name,
                body,
            )
            .await;
        if let Err(err) = sent {
            tracing::debug!(%err, signal = name, "could not emit a signal");
        }
    }

    pub(crate) async fn error_raised(&self, email: &str, code: &str, args: &[(&str, &str)]) {
        let args: HashMap<String, String> = args
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect();
        self.signal("ErrorRaised", &(email, code, args)).await;
    }

    /// Starts every account of the configuration.
    pub async fn start_all(self: &Arc<Self>) {
        let accounts = self.config().accounts.clone();
        for account in &accounts {
            self.start_account(account).await;
        }
    }

    /// Opens, mounts and (unless paused) starts syncing an account.
    pub(crate) async fn start_account(self: &Arc<Self>, config: &AccountConfig) {
        let index = self.next_index.fetch_add(1, Ordering::Relaxed);
        lock(&self.failed).remove(&config.email);
        match self.open_runtime(index, config).await {
            Ok(runtime) => {
                self.accounts
                    .lock()
                    .await
                    .insert(config.email.clone(), runtime);
            }
            Err(err) => {
                tracing::error!(account = index, "could not start the account: {err:#}");
                lock(&self.failed).insert(config.email.clone());
                self.error_raised(config.email.as_str(), codes::MOUNT_FAILED, &[])
                    .await;
            }
        }
    }

    async fn open_runtime(
        self: &Arc<Self>,
        index: usize,
        config: &AccountConfig,
    ) -> anyhow::Result<Runtime> {
        let email = config.email.clone();
        let saved = {
            let (tokens, email) = (Arc::clone(&self.options.tokens), email.clone());
            tokio::task::spawn_blocking(move || tokens.load(&email)).await??
        };
        let health = Arc::new(Health::default());
        let provider: Arc<dyn AuthProvider> = match saved {
            Some(tokens) => {
                let credentials = self.config().oauth_credentials()?;
                let oauth = OAuthClient::new(credentials, self.options.oauth.clone())?;
                Arc::new(OAuthProvider::new(
                    email.clone(),
                    tokens,
                    oauth,
                    Arc::clone(&self.options.tokens),
                ))
            }
            None => {
                tracing::warn!(account = index, "no saved credentials; sign in again");
                health.needs_reauth.store(true, Ordering::Relaxed);
                Arc::new(SignedOutProvider)
            }
        };
        let drive = DriveClient::with_options(provider, self.options.drive.clone())?;
        let options = {
            let defaults = &self.config().defaults;
            AccountOptions {
                docs_mode: config.docs_mode.unwrap_or(defaults.docs_mode),
                delete_mode: defaults.delete_mode,
                upload_delay: self.options.upload_delay,
            }
        };
        // Mounted at once, even offline: the My Drive id is kept in the database, and the
        // changes poller looks it up when it is still missing.
        let account = Arc::new(Account::open(
            &self.paths,
            email.clone(),
            drive,
            options,
            Arc::clone(&self.budget),
        )?);
        let swept = account.sweep_staging()?;
        if swept > 0 {
            tracing::debug!(account = index, swept, "removed leftover staging files");
        }
        let queued = account.store.queued_ops()?.len();
        if queued > 0 {
            tracing::info!(account = index, queued, "resuming queued changes");
        }
        let (mounted, kernel): (Option<Mounted>, Arc<dyn KernelCache>) =
            match zync_fuse::mount(Arc::clone(&account), &config.mount_point, Handle::current()) {
                Ok(mounted) => {
                    let kernel = mounted.kernel_cache();
                    tracing::info!(account = index, "account mounted");
                    (Some(mounted), kernel)
                }
                Err(err) => {
                    tracing::error!(account = index, %err, "could not mount the account");
                    health.set_error(Some(codes::MOUNT_FAILED));
                    self.error_raised(email.as_str(), codes::MOUNT_FAILED, &[])
                        .await;
                    (None, Arc::new(NoKernelCache))
                }
            };
        tokio::spawn(fetch_about(Arc::clone(&account), Arc::clone(&health)));
        let events = tokio::spawn(report_events(
            Arc::clone(self),
            email.clone(),
            Arc::clone(&account),
            Arc::clone(&health),
        ));
        let mut runtime = Runtime {
            index,
            account,
            mounted,
            kernel,
            health,
            wake: Arc::new(Notify::new()),
            sync: None,
            stopping: None,
            events,
            last_state: None,
        };
        if config.paused {
            tracing::info!(account = index, "account paused");
        } else {
            runtime.sync = Some(self.spawn_sync(&runtime));
        }
        Ok(runtime)
    }

    fn spawn_sync(&self, runtime: &Runtime) -> SyncTasks {
        let (stop, stop_rx) = watch::channel(false);
        let uploads = tokio::spawn(run_uploads(
            Arc::clone(&runtime.account),
            Arc::clone(&runtime.kernel),
            stop_rx,
        ));
        let poller = tokio::spawn(sync_loop(
            runtime.index,
            Arc::clone(&runtime.account),
            Arc::clone(&runtime.kernel),
            Arc::clone(&runtime.health),
            Arc::clone(&self.poll_secs),
            Arc::clone(&runtime.wake),
        ));
        SyncTasks {
            poller,
            uploads,
            stop,
        }
    }

    /// Runs until stopped: brings states and transfers to D-Bus, keeps the cache under its
    /// limit.
    pub async fn monitor(self: Arc<Self>) {
        let mut tick = tokio::time::interval(MONITOR_TICK);
        let mut last_eviction = tokio::time::Instant::now();
        loop {
            tick.tick().await;
            let mut changed = Vec::new();
            let mut transfers = Vec::new();
            {
                let mut accounts = self.accounts.lock().await;
                for (email, runtime) in accounts.iter_mut() {
                    let (state, _) = state_of(runtime);
                    if runtime.last_state != Some(state) {
                        runtime.last_state = Some(state);
                        tracing::info!(account = runtime.index, state = state.as_str(), "state");
                        changed.push((email.to_string(), state));
                    }
                    for transfer in runtime.account.transfers.snapshot() {
                        transfers.push((email.to_string(), transfer));
                    }
                }
            }
            for (email, state) in changed {
                self.signal("StatusChanged", &(email.as_str(), state.as_str()))
                    .await;
            }
            for (email, transfer) in transfers {
                let body = (
                    email.as_str(),
                    transfer.path.as_str(),
                    transfer.direction.as_str(),
                    transfer.done,
                    transfer.total,
                );
                self.signal("TransferProgress", &body).await;
            }
            if last_eviction.elapsed() >= EVICTION_INTERVAL {
                last_eviction = tokio::time::Instant::now();
                if let Err(err) = self.budget.make_room(0) {
                    tracing::warn!(%err, "cache eviction failed");
                }
            }
        }
    }

    pub(crate) fn record(&self, email: &Email, path: &str, action: &str, state: &str) {
        let time = chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false);
        let mut activity = lock(&self.activity);
        activity.push_front((
            time,
            email.to_string(),
            path.to_owned(),
            action.to_owned(),
            state.to_owned(),
        ));
        activity.truncate(ACTIVITY_LIMIT);
    }

    // --- what the D-Bus methods do ---

    pub async fn list_accounts(&self) -> Vec<AccountRow> {
        let config = self.config().clone();
        let failed = lock(&self.failed).clone();
        let accounts = self.accounts.lock().await;
        config
            .accounts
            .iter()
            .map(|account| {
                let (state, code) = match accounts.get(&account.email) {
                    Some(runtime) => state_of(runtime),
                    None if failed.contains(&account.email) => {
                        (AccountState::Error, codes::MOUNT_FAILED)
                    }
                    // Still starting.
                    None => (AccountState::Syncing, ""),
                };
                (
                    account.email.to_string(),
                    account.mount_point.display().to_string(),
                    state.as_str().to_owned(),
                    account.paused,
                    code.to_owned(),
                )
            })
            .collect()
    }

    pub async fn set_paused(&self, email: &str, paused: bool) -> Result<(), DaemonError> {
        let email = parse_email(email)?;
        self.commit_config(|config| {
            let entry = config
                .account_mut(&email)
                .ok_or_else(|| no_such_account(&email))?;
            entry.paused = paused;
            Ok(())
        })?;
        let mut accounts = self.accounts.lock().await;
        let runtime = accounts
            .get_mut(&email)
            .ok_or_else(|| no_such_account(&email))?;
        if paused {
            if let Some(tasks) = runtime.sync.take() {
                runtime.stopping = Some(tokio::spawn(stop_sync(tasks)));
                tracing::info!(account = runtime.index, "sync paused");
            }
        } else if runtime.sync.is_none() {
            if let Some(stopping) = runtime.stopping.take() {
                let _ = stopping.await;
            }
            runtime.sync = Some(self.spawn_sync(runtime));
            tracing::info!(account = runtime.index, "sync resumed");
        }
        Ok(())
    }

    /// The account and its poller wake-up, without holding the lock.
    async fn running(&self, email: &str) -> Result<(Arc<Account>, Arc<Notify>), DaemonError> {
        let email = parse_email(email)?;
        let accounts = self.accounts.lock().await;
        let runtime = accounts
            .get(&email)
            .ok_or_else(|| no_such_account(&email))?;
        Ok((Arc::clone(&runtime.account), Arc::clone(&runtime.wake)))
    }

    pub async fn pin(&self, email: &str, path: &str) -> Result<bool, DaemonError> {
        let (account, wake) = self.running(email).await?;
        let node = account.resolve_path(path).await.map_err(path_error)?;
        let added = account.store.add_pin(node.inode).map_err(failed)?;
        wake.notify_one();
        Ok(added)
    }

    pub async fn unpin(&self, email: &str, path: &str) -> Result<(), DaemonError> {
        let (account, wake) = self.running(email).await?;
        let node = account.resolve_path(path).await.map_err(path_error)?;
        if !account.store.remove_pin(node.inode).map_err(failed)? {
            return Err(DaemonError::NotPinned(path.to_owned()));
        }
        wake.notify_one();
        Ok(())
    }

    pub async fn list_pins(&self, email: &str) -> Result<Vec<PinRow>, DaemonError> {
        let (account, _) = self.running(email).await?;
        let store = &account.store;
        let mut pins = Vec::new();
        for inode in store.pins().map_err(failed)? {
            let path = store.path_of(inode).map_err(failed)?.unwrap_or_default();
            let (size, cached) = store.subtree_usage(inode).map_err(failed)?;
            let state = if cached >= size {
                states::READY
            } else {
                states::DOWNLOADING
            };
            pins.push((path, state.to_owned(), size, cached));
        }
        Ok(pins)
    }

    /// Display name, quota used and limit (0: unlimited), Docs mode, bytes in the cache and
    /// Unix seconds of the last sync (0: never).
    pub async fn account_details(&self, email: &str) -> Result<AccountDetailsRow, DaemonError> {
        let email = parse_email(email)?;
        let docs_mode = {
            let config = self.config();
            let account = config
                .account(&email)
                .ok_or_else(|| no_such_account(&email))?;
            account.docs_mode.unwrap_or(config.defaults.docs_mode)
        };
        let accounts = self.accounts.lock().await;
        let runtime = accounts
            .get(&email)
            .ok_or_else(|| no_such_account(&email))?;
        let (name, used, limit) = lock(&runtime.health.about).clone().unwrap_or_default();
        let store = &runtime.account.store;
        let cached = store
            .unpinned_cache_bytes()
            .map_err(failed)?
            .saturating_add(store.pinned_cache_bytes().map_err(failed)?);
        Ok((
            name,
            used,
            limit,
            docs_mode.as_str().to_owned(),
            cached,
            runtime.health.last_sync.load(Ordering::Relaxed),
        ))
    }

    /// Bytes the account keeps in Drive itself, without Gmail and Photos (0: not known yet).
    pub async fn drive_usage(&self, email: &str) -> Result<u64, DaemonError> {
        let email = parse_email(email)?;
        let accounts = self.accounts.lock().await;
        let runtime = accounts
            .get(&email)
            .ok_or_else(|| no_such_account(&email))?;
        Ok(runtime.health.in_drive.load(Ordering::Relaxed))
    }

    /// Bytes counted against the limit, the limit, and bytes kept offline (all accounts).
    pub async fn cache_usage(&self) -> Result<(u64, u64, u64), DaemonError> {
        let used = self.budget.used().map_err(failed)?;
        let mut pinned = 0_u64;
        for runtime in self.accounts.lock().await.values() {
            pinned =
                pinned.saturating_add(runtime.account.store.pinned_cache_bytes().map_err(failed)?);
        }
        Ok((used, self.budget.limit(), pinned))
    }

    pub async fn queue_length(&self, email: &str) -> Result<u32, DaemonError> {
        let (account, _) = self.running(email).await?;
        let queued = account.store.queued_ops().map_err(failed)?.len();
        Ok(u32::try_from(queued).unwrap_or(u32::MAX))
    }

    /// Sends the failed changes of the account again now; returns how many.
    pub async fn retry_queue(&self, email: &str) -> Result<u32, DaemonError> {
        let (account, _) = self.running(email).await?;
        let retried = account.retry_uploads().map_err(failed)?;
        Ok(u32::try_from(retried).unwrap_or(u32::MAX))
    }

    /// Folders inside `path` (relative to the account folder; empty: its top), listed from
    /// Drive when needed: `(name, pinned, size of the files known under it)`.
    pub async fn list_folders(
        &self,
        email: &str,
        path: &str,
    ) -> Result<Vec<FolderRow>, DaemonError> {
        let (account, _) = self.running(email).await?;
        let node = account.resolve_path(path).await.map_err(path_error)?;
        if !node.kind.is_dir() {
            return Err(DaemonError::NotFound(path.to_owned()));
        }
        account
            .lister
            .ensure_listed(node.inode)
            .await
            .map_err(failed)?;
        let store = &account.store;
        let pins = store.pins().map_err(failed)?;
        let mut folders = Vec::new();
        for child in store.children(node.inode).map_err(failed)? {
            if !child.kind.is_dir() || child.state == LocalState::Local {
                continue;
            }
            let (size, _) = store.subtree_usage(child.inode).map_err(failed)?;
            folders.push((child.name, pins.contains(&child.inode), size));
        }
        Ok(folders)
    }

    /// Mount point and Docs mode of one account (onboarding, Accounts › ⋯). The account is
    /// mounted again with them; an empty `docs_mode` follows the global setting.
    pub async fn set_account_options(
        self: &Arc<Self>,
        email: &str,
        mount_point: &str,
        docs_mode: &str,
    ) -> Result<(), DaemonError> {
        let email = parse_email(email)?;
        let docs_mode = match docs_mode {
            "" => None,
            other => Some(DocsMode::parse(other).ok_or_else(|| {
                DaemonError::InvalidConfig(format!("unknown Docs mode {other:?}"))
            })?),
        };
        let mount = std::path::PathBuf::from(mount_point);
        let old_mount = self.commit_config(|config| {
            let entry = config
                .account_mut(&email)
                .ok_or_else(|| no_such_account(&email))?;
            let unchanged = entry.mount_point == mount && entry.docs_mode == docs_mode;
            entry.docs_mode = docs_mode;
            Ok((!unchanged).then(|| std::mem::replace(&mut entry.mount_point, mount)))
        })?;
        let Some(old_mount) = old_mount else {
            return Ok(());
        };
        self.restart_account(&email).await;
        if self.config().account(&email).map(|a| &a.mount_point) != Some(&old_mount) {
            // The empty folder the old mount used.
            let _ = std::fs::remove_dir(old_mount);
        }
        Ok(())
    }

    pub async fn transfers(&self) -> Vec<TransferRow> {
        let accounts = self.accounts.lock().await;
        let mut rows = Vec::new();
        for (email, runtime) in accounts.iter() {
            for transfer in runtime.account.transfers.snapshot() {
                rows.push((
                    email.to_string(),
                    transfer.path.clone(),
                    transfer.direction.as_str().to_owned(),
                    transfer.done,
                    transfer.total,
                    i32::try_from(transfer.speed()).unwrap_or(i32::MAX),
                ));
            }
        }
        rows
    }

    pub fn recent_activity(&self, limit: i32) -> Vec<ActivityRow> {
        let limit = usize::try_from(limit).unwrap_or(0);
        lock(&self.activity).iter().take(limit).cloned().collect()
    }

    pub fn get_config(&self) -> Result<String, DaemonError> {
        serde_json::to_string(&self.config().defaults).map_err(failed)
    }

    /// Validates, saves and applies what can change while running: cache limit, poll
    /// interval and delete mode. The rest (Docs mode, language…) is read when used or at the
    /// next start.
    pub async fn set_config(&self, json: &str) -> Result<(), DaemonError> {
        let defaults = self.commit_config(|config| {
            config.defaults = config.defaults.merged(json).map_err(invalid_config)?;
            Ok(config.defaults.clone())
        })?;
        self.budget.set_limit(defaults.cache_limit_bytes());
        self.poll_secs
            .store(defaults.poll_interval_secs, Ordering::Relaxed);
        for runtime in self.accounts.lock().await.values() {
            runtime.account.set_delete_mode(defaults.delete_mode);
        }
        Ok(())
    }

    pub async fn clear_cache(&self, email: &str) -> Result<(u64, u64), DaemonError> {
        let (account, _) = self.running(email).await?;
        let report = account.content.clear().map_err(failed)?;
        Ok((report.freed, report.pinned))
    }

    pub async fn open_in_browser(&self, email: &str, path: &str) -> Result<(), DaemonError> {
        let (account, _) = self.running(email).await?;
        let node = account.resolve_path(path).await.map_err(path_error)?;
        let url = web_url(&node).ok_or_else(|| DaemonError::NoLink(path.to_owned()))?;
        open::that_detached(&url).map_err(failed)
    }

    /// Unmounts and forgets an account: its database, cache, staging, tokens and entry in
    /// `config.toml`. Refused while it has changes Drive does not have yet.
    /// Best effort: without a network the account is removed all the same, and the user can
    /// withdraw the access in the Google account.
    async fn revoke(&self, refresh_token: &Secret) {
        let Ok(credentials) = self.config().oauth_credentials() else {
            return;
        };
        let result = match OAuthClient::new(credentials, self.options.oauth.clone()) {
            Ok(oauth) => oauth.revoke(refresh_token).await,
            Err(err) => Err(err),
        };
        match result {
            Ok(()) => tracing::info!("access revoked at Google"),
            Err(err) => tracing::warn!(%err, "could not revoke the access at Google"),
        }
    }

    pub async fn remove_account(&self, email: &str) -> Result<(), DaemonError> {
        let email = parse_email(email)?;
        let mut accounts = self.accounts.lock().await;
        if let Some(runtime) = accounts.get(&email)
            && !runtime
                .account
                .store
                .queued_ops()
                .map_err(failed)?
                .is_empty()
        {
            return Err(DaemonError::UnsyncedChanges(email.to_string()));
        }
        let mount_point = self
            .config()
            .account(&email)
            .map(|account| account.mount_point.clone());
        let runtime = accounts.remove(&email);
        drop(accounts);
        if runtime.is_none() && mount_point.is_none() {
            return Err(no_such_account(&email));
        }
        if let Some(runtime) = runtime {
            let index = runtime.index;
            stop_runtime(runtime).await;
            tracing::info!(account = index, "account removed");
        }
        for dir in [
            self.paths.account_data_dir(&email),
            self.paths.account_cache_dir(&email),
        ] {
            remove_tree(&dir).map_err(failed)?;
        }
        {
            let (tokens, email) = (Arc::clone(&self.options.tokens), email.clone());
            let signed_in = tokio::task::spawn_blocking(move || {
                // Unreadable tokens cannot be revoked, but must still go away.
                let signed_in = tokens.load(&email).ok().flatten();
                tokens.delete(&email).map(|()| signed_in)
            })
            .await
            .map_err(failed)?
            .map_err(failed)?;
            if let Some(signed_in) = signed_in {
                self.revoke(&signed_in.refresh_token).await;
            }
        }
        self.commit_config(|config| {
            config.accounts.retain(|account| account.email != email);
            Ok(())
        })?;
        // The empty folder the mount used.
        if let Some(mount_point) = mount_point {
            let _ = std::fs::remove_dir(mount_point);
        }
        Ok(())
    }

    /// Stops and starts an account again (new credentials after a sign-in).
    pub(crate) async fn restart_account(self: &Arc<Self>, email: &Email) {
        let runtime = self.accounts.lock().await.remove(email);
        if let Some(runtime) = runtime {
            stop_runtime(runtime).await;
        }
        let config = self.config().account(email).cloned();
        if let Some(config) = config {
            self.start_account(&config).await;
        }
    }

    pub(crate) async fn is_running(&self, email: &Email) -> bool {
        self.accounts.lock().await.contains_key(email)
    }

    /// The account runs but its credentials are gone or rejected.
    pub(crate) async fn needs_reauth(&self, email: &Email) -> bool {
        self.accounts
            .lock()
            .await
            .get(email)
            .is_some_and(|runtime| runtime.health.needs_reauth.load(Ordering::Relaxed))
    }

    pub fn request_quit(&self) {
        self.quit.notify_one();
    }

    /// Resolves when a client called `Quit`.
    pub async fn quit_requested(&self) {
        self.quit.notified().await;
    }

    /// Stops every account: sync first (waiting a while for running uploads), then the mounts.
    pub async fn shutdown(&self) {
        if let Some(login) = lock(&self.login).take() {
            login.abort();
        }
        let runtimes = std::mem::take(&mut *self.accounts.lock().await);
        let mut stopping = JoinSet::new();
        for (_, runtime) in runtimes {
            stopping.spawn(stop_runtime(runtime));
        }
        while stopping.join_next().await.is_some() {}
    }
}

/// State and error code of a running account.
fn state_of(runtime: &Runtime) -> (AccountState, &'static str) {
    let health = &runtime.health;
    if runtime.sync.is_none() {
        return (AccountState::Paused, "");
    }
    if health.needs_reauth.load(Ordering::Relaxed) {
        return (AccountState::NeedsReauth, codes::AUTH_EXPIRED);
    }
    if let Some(code) = health.error() {
        return (AccountState::Error, code);
    }
    let account = &runtime.account;
    if health.offline.load(Ordering::Relaxed) || account.drive.is_offline() {
        return (AccountState::Offline, "");
    }
    let queued = account
        .store
        .queued_ops()
        .map(|ops| !ops.is_empty())
        .unwrap_or(false);
    if queued || !account.transfers.is_empty() {
        (AccountState::Syncing, "")
    } else {
        (AccountState::Idle, "")
    }
}

async fn stop_sync(tasks: SyncTasks) {
    tasks.poller.abort();
    let _ = tasks.stop.send(true);
    let mut uploads = tasks.uploads;
    if tokio::time::timeout(UPLOAD_GRACE, &mut uploads)
        .await
        .is_err()
    {
        tracing::warn!("an upload was still running; it resumes on the next start");
        uploads.abort();
    }
}

async fn stop_runtime(runtime: Runtime) {
    if let Some(tasks) = runtime.sync {
        stop_sync(tasks).await;
    }
    if let Some(stopping) = runtime.stopping {
        let _ = stopping.await;
    }
    runtime.events.abort();
    if let Some(mounted) = runtime.mounted {
        match tokio::task::spawn_blocking(move || mounted.unmount()).await {
            Ok(Ok(())) => {}
            Ok(Err(err)) => tracing::warn!(account = runtime.index, %err, "unmount failed"),
            Err(err) => tracing::warn!(account = runtime.index, %err, "unmount task failed"),
        }
    }
}

fn remove_tree(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Applies remote changes and keeps pinned folders whole, every poll interval (longer while
/// Drive is unreachable, sooner when woken).
async fn sync_loop(
    index: usize,
    account: Arc<Account>,
    kernel: Arc<dyn KernelCache>,
    health: Arc<Health>,
    poll_secs: Arc<AtomicU64>,
    wake: Arc<Notify>,
) {
    let mut backoff: Option<Duration> = None;
    let mut about_at = tokio::time::Instant::now();
    loop {
        if about_at.elapsed() >= ABOUT_MAX_AGE {
            about_at = tokio::time::Instant::now();
            fetch_about(Arc::clone(&account), Arc::clone(&health)).await;
        }
        let interval = Duration::from_secs(poll_secs.load(Ordering::Relaxed));
        match poll_changes(&account, kernel.as_ref()).await {
            Ok(applied) => {
                if applied > 0 {
                    tracing::debug!(account = index, applied, "remote changes applied");
                }
                health.offline.store(false, Ordering::Relaxed);
                health.needs_reauth.store(false, Ordering::Relaxed);
                health
                    .last_sync
                    .store(chrono::Utc::now().timestamp(), Ordering::Relaxed);
                backoff = None;
            }
            Err(err) if err.is_network() => {
                health.offline.store(true, Ordering::Relaxed);
                let next = backoff
                    .map_or(interval * 2, |wait| wait * 2)
                    .min(MAX_BACKOFF);
                backoff = Some(next);
                tracing::warn!(account = index, %err, retry_in = next.as_secs(), "Drive unreachable");
            }
            Err(err) if needs_reauth(&err) => {
                if !health.needs_reauth.swap(true, Ordering::Relaxed) {
                    tracing::warn!(account = index, "the sign-in expired; sign in again");
                }
            }
            Err(err) => tracing::warn!(account = index, %err, "could not apply remote changes"),
        }
        if !health.needs_reauth.load(Ordering::Relaxed) {
            match reconcile_pins(&account).await {
                Ok(report) if report.files > 0 => {
                    tracing::debug!(account = index, ?report, "offline folders");
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!(account = index, %err, "could not update offline folders");
                }
            }
        }
        tokio::select! {
            () = tokio::time::sleep(backoff.unwrap_or(interval)) => {}
            () = wake.notified() => {}
        }
    }
}

/// Name and quota of the account, for `AccountDetails`.
async fn fetch_about(account: Arc<Account>, health: Arc<Health>) {
    match account.drive.about().await {
        Ok(about) => {
            let name = about.user.display_name.unwrap_or_default();
            let quota = about.storage_quota;
            health
                .in_drive
                .store(quota.usage_in_drive.unwrap_or(0), Ordering::Relaxed);
            *lock(&health.about) = Some((name, quota.usage.unwrap_or(0), quota.limit.unwrap_or(0)));
        }
        Err(err) => tracing::debug!(%err, "could not read the account name and quota"),
    }
}

/// Turns what an account reports into the activity list, health and D-Bus signals.
async fn report_events(
    daemon: Arc<Daemon>,
    email: Email,
    account: Arc<Account>,
    health: Arc<Health>,
) {
    let mut events = account.events.subscribe();
    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return,
        };
        match event {
            SyncEvent::Done { action, path } => {
                if health
                    .error()
                    .is_some_and(|code| code != codes::MOUNT_FAILED)
                {
                    health.set_error(None);
                }
                daemon.record(&email, &path, action, states::OK);
            }
            SyncEvent::Conflict { path, copy } => {
                let copy_path = match Path::new(&path).parent() {
                    Some(parent) if !parent.as_os_str().is_empty() => {
                        parent.join(&copy).display().to_string()
                    }
                    _ => copy,
                };
                daemon.record(&email, &path, actions::CONFLICT, states::WARNING);
                daemon
                    .signal(
                        "ConflictDetected",
                        &(email.as_str(), path.as_str(), copy_path.as_str()),
                    )
                    .await;
            }
            SyncEvent::Failed {
                action,
                path,
                code,
                detail,
            } => {
                if code == codes::AUTH_EXPIRED {
                    health.needs_reauth.store(true, Ordering::Relaxed);
                } else {
                    health.set_error(Some(code));
                }
                daemon.record(&email, &path, action, states::ERROR);
                daemon
                    .error_raised(
                        email.as_str(),
                        code,
                        &[("path", path.as_str()), ("detail", detail.as_str())],
                    )
                    .await;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use zync_core::Email;
    use zync_core::auth::FileTokenStore;
    use zync_core::drive::DriveOptions;

    use super::*;

    const EMAIL: &str = "ana@example.com";

    /// A daemon whose `config.toml` cannot be written: a regular file sits where the
    /// configuration directory would go.
    fn daemon_that_cannot_save(base: &std::path::Path) -> Arc<Daemon> {
        let paths = Paths::under(&base.join("home"));
        std::fs::create_dir_all(paths.home()).unwrap();
        std::fs::write(paths.home().join(".config"), b"in the way").unwrap();
        let mut config = Config::default();
        config.accounts.push(AccountConfig {
            email: Email::parse(EMAIL).unwrap(),
            mount_point: base.join("mnt"),
            docs_mode: None,
            paused: false,
        });
        let options = DaemonOptions {
            tokens: Arc::new(FileTokenStore::new(paths.tokens_dir())),
            drive: DriveOptions::default(),
            oauth: OAuthEndpoints::google(),
            upload_delay: Duration::ZERO,
        };
        Daemon::new(paths, config, options)
    }

    fn live_config(daemon: &Daemon) -> Config {
        daemon.config().clone()
    }

    #[tokio::test]
    async fn a_failed_save_leaves_the_live_config_untouched() {
        let base = tempfile::tempdir().unwrap();
        let daemon = daemon_that_cannot_save(base.path());
        let before = live_config(&daemon);

        assert!(daemon.set_paused(EMAIL, true).await.is_err());
        assert_eq!(live_config(&daemon), before, "set_paused");

        assert!(
            daemon
                .set_config(r#"{"cache_limit_gib": 7}"#)
                .await
                .is_err()
        );
        assert_eq!(live_config(&daemon), before, "set_config");

        let other: PathBuf = base.path().join("elsewhere");
        let result = daemon
            .set_account_options(EMAIL, other.to_str().unwrap(), "export")
            .await;
        assert!(result.is_err());
        assert_eq!(live_config(&daemon), before, "set_account_options");

        assert!(daemon.remove_account(EMAIL).await.is_err());
        assert_eq!(live_config(&daemon), before, "remove_account");
    }
}
