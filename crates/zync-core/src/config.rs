//! `~/.config/zync/config.toml` (see `docs/02-arquitetura.md`).

use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::Email;
use crate::i18n::LanguagePref;
use crate::paths::Paths;

pub const ENV_CLIENT_ID: &str = "ZYNC_CLIENT_ID";
pub const ENV_CLIENT_SECRET: &str = "ZYNC_CLIENT_SECRET";

pub const POLL_INTERVAL_RANGE: std::ops::RangeInclusive<u64> = 10..=3600;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("could not read or write {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("invalid TOML in {path}: {source}")]
    Parse {
        path: PathBuf,
        source: Box<toml::de::Error>,
    },
    #[error("could not serialize the configuration: {0}")]
    Serialize(#[from] toml::ser::Error),
    #[error("invalid configuration: {0}")]
    Invalid(String),
    #[error("the OAuth client_id is missing ([oauth] in config.toml or {ENV_CLIENT_ID})")]
    MissingClientId,
    #[error("the OAuth client_secret is missing ([oauth] in config.toml or {ENV_CLIENT_SECRET})")]
    MissingClientSecret,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub oauth: OAuthConfig,
    pub defaults: Defaults,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub accounts: Vec<AccountConfig>,
}

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OAuthConfig {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_secret: Option<String>,
}

impl fmt::Debug for OAuthConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthConfig")
            .field("client_id", &self.client_id)
            .field("client_secret", &self.client_secret.as_ref().map(|_| "***"))
            .finish()
    }
}

/// Desktop OAuth client of the Zync project in Google Cloud (`docs/06-google-oauth.md`).
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthCredentials {
    pub client_id: String,
    pub client_secret: String,
}

impl fmt::Debug for OAuthCredentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthCredentials")
            .field("client_id", &self.client_id)
            .field("client_secret", &"***")
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Defaults {
    pub cache_limit_gib: u64,
    pub poll_interval_secs: u64,
    pub docs_mode: DocsMode,
    pub delete_mode: DeleteMode,
    pub autostart: bool,
    /// Desktop notifications for conflicts and errors (the tray shows them).
    pub notifications: bool,
    pub theme: Theme,
    pub language: LanguagePref,
}

impl Default for Defaults {
    fn default() -> Self {
        Self {
            cache_limit_gib: 10,
            poll_interval_secs: 30,
            docs_mode: DocsMode::Shortcut,
            delete_mode: DeleteMode::Trash,
            autostart: true,
            notifications: true,
            theme: Theme::System,
            language: LanguagePref::System,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DocsMode {
    #[default]
    Shortcut,
    Export,
}

impl DocsMode {
    /// The name in `config.toml`, also used over D-Bus.
    pub fn as_str(self) -> &'static str {
        match self {
            DocsMode::Shortcut => "shortcut",
            DocsMode::Export => "export",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "shortcut" => DocsMode::Shortcut,
            "export" => DocsMode::Export,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DeleteMode {
    #[default]
    Trash,
    Permanent,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    System,
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountConfig {
    pub email: Email,
    pub mount_point: PathBuf,
    /// Overrides `defaults.docs_mode` for this account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub docs_mode: Option<DocsMode>,
    #[serde(default)]
    pub paused: bool,
}

impl Defaults {
    /// `cache_limit_gib` in bytes.
    pub fn cache_limit_bytes(&self) -> u64 {
        self.cache_limit_gib.saturating_mul(1 << 30)
    }

    /// These settings with the fields of the JSON object `patch` changed (`SetConfig`,
    /// `zync config set`). Unknown keys and values of the wrong type are refused.
    pub fn merged(&self, patch: &str) -> Result<Self, ConfigError> {
        let invalid = |msg: String| ConfigError::Invalid(msg);
        let patch: serde_json::Value =
            serde_json::from_str(patch).map_err(|err| invalid(format!("not JSON: {err}")))?;
        let serde_json::Value::Object(patch) = patch else {
            return Err(invalid("expected a JSON object".into()));
        };
        let mut current = serde_json::to_value(self)
            .map_err(|err| invalid(format!("could not encode the settings: {err}")))?;
        let fields = current
            .as_object_mut()
            .ok_or_else(|| invalid("the settings are not an object".into()))?;
        for (key, value) in patch {
            if !fields.contains_key(&key) {
                return Err(invalid(format!("unknown setting {key:?}")));
            }
            fields.insert(key, value);
        }
        serde_json::from_value(current).map_err(|err| invalid(format!("{err}")))
    }
}

impl Config {
    /// Reads the file; a missing file yields the defaults.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        let text = match fs::read_to_string(path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(source) => {
                return Err(ConfigError::Io {
                    path: path.to_owned(),
                    source,
                });
            }
        };
        let config: Self = toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_owned(),
            source: Box::new(source),
        })?;
        config.validate()?;
        Ok(config)
    }

    /// Writes atomically with mode 0600 (the file holds the OAuth client secret).
    pub fn save(&self, path: &Path) -> Result<(), ConfigError> {
        self.validate()?;
        let text = toml::to_string_pretty(self)?;
        write_private(path, text.as_bytes()).map_err(|source| ConfigError::Io {
            path: path.to_owned(),
            source,
        })
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        let invalid = |msg: String| Err(ConfigError::Invalid(msg));
        if self.defaults.cache_limit_gib == 0 {
            return invalid("defaults.cache_limit_gib must be at least 1".into());
        }
        if !POLL_INTERVAL_RANGE.contains(&self.defaults.poll_interval_secs) {
            return invalid(format!(
                "defaults.poll_interval_secs must be between {} and {}",
                POLL_INTERVAL_RANGE.start(),
                POLL_INTERVAL_RANGE.end()
            ));
        }
        let mut emails = HashSet::new();
        let mut mounts = HashSet::new();
        for account in &self.accounts {
            if !emails.insert(&account.email) {
                return invalid(format!("account {} appears more than once", account.email));
            }
            if !account.mount_point.is_absolute() {
                return invalid(format!("mount_point of {} must be absolute", account.email));
            }
            if !mounts.insert(&account.mount_point) {
                return invalid(format!(
                    "mount_point {} is used by more than one account",
                    account.mount_point.display()
                ));
            }
        }
        Ok(())
    }

    /// OAuth client from the environment (`ZYNC_CLIENT_ID`, `ZYNC_CLIENT_SECRET`) or the file.
    pub fn oauth_credentials(&self) -> Result<OAuthCredentials, ConfigError> {
        self.oauth_credentials_with(|key| std::env::var(key).ok())
    }

    pub fn oauth_credentials_with(
        &self,
        env: impl Fn(&str) -> Option<String>,
    ) -> Result<OAuthCredentials, ConfigError> {
        let pick = |key: &str, file: &Option<String>| {
            env(key)
                .or_else(|| file.clone())
                .map(|value| value.trim().to_owned())
                .filter(|value| !value.is_empty())
        };
        let client_id =
            pick(ENV_CLIENT_ID, &self.oauth.client_id).ok_or(ConfigError::MissingClientId)?;
        let client_secret = pick(ENV_CLIENT_SECRET, &self.oauth.client_secret)
            .ok_or(ConfigError::MissingClientSecret)?;
        Ok(OAuthCredentials {
            client_id,
            client_secret,
        })
    }

    pub fn account(&self, email: &Email) -> Option<&AccountConfig> {
        self.accounts.iter().find(|account| &account.email == email)
    }

    pub fn account_mut(&mut self, email: &Email) -> Option<&mut AccountConfig> {
        self.accounts
            .iter_mut()
            .find(|account| &account.email == email)
    }

    /// Adds the account with the default mount point. Returns `false` if it already exists.
    pub fn add_account(&mut self, email: &Email, paths: &Paths) -> bool {
        if self.account(email).is_some() {
            return false;
        }
        self.accounts.push(AccountConfig {
            email: email.clone(),
            mount_point: paths.default_mount_point(email),
            docs_mode: None,
            paused: false,
        });
        true
    }
}

/// Atomic write: temporary file with mode 0600 in the same directory, then rename.
pub(crate) fn write_private(path: &Path, contents: &[u8]) -> io::Result<()> {
    let dir = path.parent().unwrap_or_else(|| Path::new("."));
    create_private_dir(dir)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("file");
    let tmp = dir.join(format!(".{file_name}.tmp"));
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        // `mode` only applies to new files; a leftover temporary file keeps its old mode.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(contents)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

/// Creates `dir` (and parents) with mode 0700 for the last component.
pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    if dir.is_dir() {
        return Ok(());
    }
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = r#"
[oauth]
client_id = "123.apps.googleusercontent.com"
client_secret = "from-file"

[defaults]
cache_limit_gib = 20
poll_interval_secs = 60
docs_mode = "export"
delete_mode = "permanent"
autostart = false
theme = "dark"
language = "es"

[[accounts]]
email = "thiago@example.com"
mount_point = "/home/user/Google Drive/thiago@example.com"
docs_mode = "shortcut"
paused = true
"#;

    fn no_env(_: &str) -> Option<String> {
        None
    }

    #[test]
    fn missing_file_gives_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let config = Config::load(&dir.path().join("config.toml")).unwrap();
        assert_eq!(config, Config::default());
        assert_eq!(config.defaults.cache_limit_gib, 10);
        assert_eq!(config.defaults.poll_interval_secs, 30);
        assert_eq!(config.defaults.language, LanguagePref::System);
    }

    #[test]
    fn parses_documented_example() {
        let config: Config = toml::from_str(EXAMPLE).unwrap();
        config.validate().unwrap();
        assert_eq!(config.defaults.cache_limit_gib, 20);
        assert_eq!(config.defaults.docs_mode, DocsMode::Export);
        assert_eq!(config.defaults.delete_mode, DeleteMode::Permanent);
        assert_eq!(config.defaults.theme, Theme::Dark);
        assert_eq!(config.defaults.language, LanguagePref::Es);
        let account = &config.accounts[0];
        assert_eq!(account.email.as_str(), "thiago@example.com");
        assert_eq!(account.docs_mode, Some(DocsMode::Shortcut));
        assert!(account.paused);
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let config: Config = toml::from_str("[defaults]\nlanguage = \"pt-BR\"\n").unwrap();
        assert_eq!(config.defaults.language, LanguagePref::PtBr);
        assert_eq!(config.defaults.cache_limit_gib, 10);
        assert!(config.accounts.is_empty());
    }

    #[test]
    fn rejects_invalid_values() {
        for (text, needle) in [
            ("[defaults]\ncache_limit_gib = 0\n", "cache_limit_gib"),
            ("[defaults]\npoll_interval_secs = 1\n", "poll_interval_secs"),
            (
                "[[accounts]]\nemail = \"a@b.io\"\nmount_point = \"relative/path\"\n",
                "absolute",
            ),
            (
                "[[accounts]]\nemail = \"a@b.io\"\nmount_point = \"/m/a\"\n\
                 [[accounts]]\nemail = \"A@b.io\"\nmount_point = \"/m/b\"\n",
                "more than once",
            ),
            (
                "[[accounts]]\nemail = \"a@b.io\"\nmount_point = \"/m\"\n\
                 [[accounts]]\nemail = \"c@d.io\"\nmount_point = \"/m\"\n",
                "more than one account",
            ),
        ] {
            let config: Config = toml::from_str(text).unwrap();
            let err = config.validate().unwrap_err().to_string();
            assert!(err.contains(needle), "{err} should mention {needle}");
        }
        assert!(toml::from_str::<Config>("[defaults]\ndocs_mode = \"pdf\"\n").is_err());
        assert!(toml::from_str::<Config>("[defaults]\nlanguage = \"fr\"\n").is_err());
        assert!(
            toml::from_str::<Config>("[[accounts]]\nemail = \"x\"\nmount_point = \"/m\"\n")
                .is_err()
        );
    }

    #[test]
    fn save_and_load_roundtrip_with_private_mode() {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::under(dir.path());
        let path = paths.config_file();
        let mut config: Config = toml::from_str(EXAMPLE).unwrap();
        assert!(config.add_account(&Email::parse("new@example.com").unwrap(), &paths));
        config.save(&path).unwrap();

        let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let dir_mode = fs::metadata(paths.config_dir())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(dir_mode, 0o700);
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    #[test]
    fn add_account_is_idempotent() {
        let paths = Paths::under(Path::new("/home/t"));
        let email = Email::parse("t@example.com").unwrap();
        let mut config = Config::default();
        assert!(config.add_account(&email, &paths));
        assert!(!config.add_account(&email, &paths));
        assert_eq!(config.accounts.len(), 1);
        assert_eq!(
            config.accounts[0].mount_point,
            Path::new("/home/t/Google Drive/t@example.com")
        );
    }

    #[test]
    fn credentials_prefer_environment() {
        let config: Config = toml::from_str(EXAMPLE).unwrap();
        let from_file = config.oauth_credentials_with(no_env).unwrap();
        assert_eq!(from_file.client_secret, "from-file");

        let env = |key: &str| (key == ENV_CLIENT_SECRET).then(|| "from-env".to_owned());
        let creds = config.oauth_credentials_with(env).unwrap();
        assert_eq!(creds.client_id, "123.apps.googleusercontent.com");
        assert_eq!(creds.client_secret, "from-env");
        assert!(!format!("{creds:?}").contains("from-env"));
        assert!(!format!("{config:?}").contains("from-file"));
    }

    #[test]
    fn credentials_missing() {
        let config = Config::default();
        assert!(matches!(
            config.oauth_credentials_with(no_env),
            Err(ConfigError::MissingClientId)
        ));
        let only_id = |key: &str| (key == ENV_CLIENT_ID).then(|| "id".to_owned());
        assert!(matches!(
            config.oauth_credentials_with(only_id),
            Err(ConfigError::MissingClientSecret)
        ));
    }

    #[test]
    fn docs_mode_names_match_the_file() {
        for mode in [DocsMode::Shortcut, DocsMode::Export] {
            assert_eq!(DocsMode::parse(mode.as_str()), Some(mode));
            assert_eq!(serde_json::to_value(mode).unwrap(), mode.as_str());
        }
        assert_eq!(DocsMode::parse(""), None);
        assert_eq!(DocsMode::parse("Export"), None);
    }

    #[test]
    fn cache_limit_in_bytes() {
        let defaults = Defaults {
            cache_limit_gib: 2,
            ..Defaults::default()
        };
        assert_eq!(defaults.cache_limit_bytes(), 2 * 1024 * 1024 * 1024);
    }

    #[test]
    fn settings_merge_from_json() {
        let defaults = Defaults::default();
        let merged = defaults
            .merged(r#"{"cache_limit_gib": 5, "delete_mode": "permanent"}"#)
            .unwrap();
        assert_eq!(merged.cache_limit_gib, 5);
        assert_eq!(merged.delete_mode, DeleteMode::Permanent);
        assert_eq!(merged.poll_interval_secs, defaults.poll_interval_secs);
        for bad in [
            r#"{"cache": 5}"#,
            r#"{"cache_limit_gib": "x"}"#,
            "[]",
            "nope",
        ] {
            assert!(
                matches!(defaults.merged(bad), Err(ConfigError::Invalid(_))),
                "{bad}"
            );
        }
    }
}
