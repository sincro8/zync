//! XDG locations (see "Diretórios em disco" in `docs/02-arquitetura.md`).

use std::path::{Path, PathBuf};

use crate::Email;

const APP: &str = "zync";

#[derive(Debug, thiserror::Error)]
#[error("could not determine the home directory")]
pub struct PathsError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
    config: PathBuf,
    data: PathBuf,
    cache: PathBuf,
    runtime: Option<PathBuf>,
}

impl Paths {
    /// Resolves the XDG base directories of the current user.
    pub fn from_env() -> Result<Self, PathsError> {
        let base = directories::BaseDirs::new().ok_or(PathsError)?;
        Ok(Self {
            home: base.home_dir().to_path_buf(),
            config: base.config_dir().join(APP),
            data: base.data_dir().join(APP),
            cache: base.cache_dir().join(APP),
            runtime: base.runtime_dir().map(|dir| dir.join(APP)),
        })
    }

    /// Lays every directory out under `root` as if it were `$HOME` (tests).
    pub fn under(root: &Path) -> Self {
        Self {
            home: root.to_path_buf(),
            config: root.join(".config").join(APP),
            data: root.join(".local/share").join(APP),
            cache: root.join(".cache").join(APP),
            runtime: Some(root.join("run").join(APP)),
        }
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// `~/.local/share/zync`: the accounts' databases and staging, and the third-party
    /// licenses a user install puts there.
    pub fn data_dir(&self) -> &Path {
        &self.data
    }

    /// `~/.cache/zync`: the accounts' caches, and reports the window writes (`reports/`).
    pub fn cache_dir(&self) -> &Path {
        &self.cache
    }

    pub fn config_dir(&self) -> &Path {
        &self.config
    }

    pub fn config_file(&self) -> PathBuf {
        self.config.join("config.toml")
    }

    /// Fallback token files, used only when the Secret Service is unavailable.
    pub fn tokens_dir(&self) -> PathBuf {
        self.config.join("tokens")
    }

    pub fn account_data_dir(&self, email: &Email) -> PathBuf {
        self.data.join(email.as_str())
    }

    pub fn meta_db(&self, email: &Email) -> PathBuf {
        self.account_data_dir(email).join("meta.db")
    }

    /// New and edited files not yet on Drive: data, not cache (it must not be wiped).
    pub fn staging_dir(&self, email: &Email) -> PathBuf {
        self.account_data_dir(email).join("staging")
    }

    /// Everything of the account under `~/.cache` (content and exports).
    pub fn account_cache_dir(&self, email: &Email) -> PathBuf {
        self.cache.join(email.as_str())
    }

    /// Single-instance lock of `zyncd`: in `$XDG_RUNTIME_DIR`, else in the data directory.
    pub fn lock_file(&self) -> PathBuf {
        self.runtime
            .as_deref()
            .unwrap_or(&self.data)
            .join("daemon.lock")
    }

    pub fn content_dir(&self, email: &Email) -> PathBuf {
        self.account_cache_dir(email).join("content")
    }

    pub fn export_dir(&self, email: &Email) -> PathBuf {
        self.account_cache_dir(email).join("export")
    }

    pub fn default_mount_point(&self, email: &Email) -> PathBuf {
        self.home.join("Google Drive").join(email.as_str())
    }

    pub fn runtime_dir(&self) -> Option<&Path> {
        self.runtime.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_under_root() {
        let paths = Paths::under(Path::new("/home/t"));
        let email = Email::parse("t@example.com").unwrap();
        assert_eq!(
            paths.config_file(),
            Path::new("/home/t/.config/zync/config.toml")
        );
        assert_eq!(paths.tokens_dir(), Path::new("/home/t/.config/zync/tokens"));
        assert_eq!(
            paths.meta_db(&email),
            Path::new("/home/t/.local/share/zync/t@example.com/meta.db")
        );
        assert_eq!(
            paths.staging_dir(&email),
            Path::new("/home/t/.local/share/zync/t@example.com/staging")
        );
        assert_eq!(
            paths.content_dir(&email),
            Path::new("/home/t/.cache/zync/t@example.com/content")
        );
        assert_eq!(paths.lock_file(), Path::new("/home/t/run/zync/daemon.lock"));
        assert_eq!(
            paths.account_cache_dir(&email),
            Path::new("/home/t/.cache/zync/t@example.com")
        );
        assert_eq!(
            paths.export_dir(&email),
            Path::new("/home/t/.cache/zync/t@example.com/export")
        );
        assert_eq!(
            paths.default_mount_point(&email),
            Path::new("/home/t/Google Drive/t@example.com")
        );
    }
}
