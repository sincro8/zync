//! Token storage: Secret Service (KWallet on Plasma) with a 0600 file as fallback.
//!
//! The calls are blocking (D-Bus or disk); from async code use `spawn_blocking`.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use super::Tokens;
use crate::Email;
use crate::config::write_private;
use crate::paths::Paths;

/// Keyring service name; the user is the account e-mail.
pub const KEYRING_SERVICE: &str = "zync";

#[derive(Debug, thiserror::Error)]
pub enum TokenStoreError {
    #[error("the Secret Service is unavailable: {0}")]
    Unavailable(String),
    #[error("Secret Service error: {0}")]
    Backend(String),
    #[error("could not access {path}: {source}")]
    Io { path: PathBuf, source: io::Error },
    #[error("stored tokens are unreadable: {0}")]
    Corrupt(String),
}

/// Where the tokens ended up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenLocation {
    SecretService,
    File(PathBuf),
}

pub trait TokenStore: Send + Sync {
    fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError>;
    fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError>;
    /// Removing what does not exist is not an error.
    fn delete(&self, email: &Email) -> Result<(), TokenStoreError>;
}

#[derive(Debug, Clone)]
pub struct KeyringTokenStore {
    service: String,
}

impl Default for KeyringTokenStore {
    fn default() -> Self {
        Self::with_service(KEYRING_SERVICE)
    }
}

impl KeyringTokenStore {
    pub fn with_service(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, email: &Email) -> Result<keyring::Entry, TokenStoreError> {
        keyring::Entry::new(&self.service, email.as_str()).map_err(map_keyring)
    }
}

fn map_keyring(err: keyring::Error) -> TokenStoreError {
    match err {
        keyring::Error::NoStorageAccess(inner) | keyring::Error::PlatformFailure(inner) => {
            TokenStoreError::Unavailable(inner.to_string())
        }
        keyring::Error::NoDefaultStore => {
            TokenStoreError::Unavailable("no credential store could be initialized".into())
        }
        other => TokenStoreError::Backend(other.to_string()),
    }
}

impl TokenStore for KeyringTokenStore {
    fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError> {
        match self.entry(email)?.get_password() {
            Ok(text) => Tokens::from_json(&text)
                .map(Some)
                .map_err(|err| TokenStoreError::Corrupt(err.to_string())),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(err) => Err(map_keyring(err)),
        }
    }

    fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError> {
        self.entry(email)?
            .set_password(&tokens.to_json())
            .map_err(map_keyring)?;
        Ok(TokenLocation::SecretService)
    }

    fn delete(&self, email: &Email) -> Result<(), TokenStoreError> {
        match self.entry(email)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(map_keyring(err)),
        }
    }
}

/// `<dir>/<email>.json` with mode 0600 inside a 0700 directory.
#[derive(Debug, Clone)]
pub struct FileTokenStore {
    dir: PathBuf,
}

impl FileTokenStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn path(&self, email: &Email) -> PathBuf {
        self.dir.join(format!("{email}.json"))
    }
}

impl TokenStore for FileTokenStore {
    fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError> {
        let path = self.path(email);
        let io_err = |source| TokenStoreError::Io {
            path: path.clone(),
            source,
        };
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(err) => return Err(io_err(err)),
        };
        let mode = fs::metadata(&path).map_err(io_err)?.permissions().mode();
        if mode & 0o077 != 0 {
            tracing::warn!(path = %path.display(), "token file was readable by others; restoring mode 0600");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).map_err(io_err)?;
        }
        Tokens::from_json(&text)
            .map(Some)
            .map_err(|err| TokenStoreError::Corrupt(err.to_string()))
    }

    fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError> {
        let path = self.path(email);
        write_private(&path, tokens.to_json().as_bytes()).map_err(|source| {
            TokenStoreError::Io {
                path: path.clone(),
                source,
            }
        })?;
        Ok(TokenLocation::File(path))
    }

    fn delete(&self, email: &Email) -> Result<(), TokenStoreError> {
        let path = self.path(email);
        match fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(source) => Err(TokenStoreError::Io { path, source }),
        }
    }
}

/// Uses `primary` and falls back to `secondary` only when `primary` is unavailable.
#[derive(Debug, Clone)]
pub struct FallbackTokenStore<P, S> {
    primary: P,
    secondary: S,
}

/// Secret Service first, `~/.config/zync/tokens/` when it does not answer.
pub type SystemTokenStore = FallbackTokenStore<KeyringTokenStore, FileTokenStore>;

impl<P, S> FallbackTokenStore<P, S> {
    pub fn new(primary: P, secondary: S) -> Self {
        Self { primary, secondary }
    }
}

impl SystemTokenStore {
    pub fn system(paths: &Paths) -> Self {
        Self::new(
            KeyringTokenStore::default(),
            FileTokenStore::new(paths.tokens_dir()),
        )
    }
}

impl<P: TokenStore, S: TokenStore> TokenStore for FallbackTokenStore<P, S> {
    fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError> {
        match self.primary.load(email) {
            Ok(Some(tokens)) => Ok(Some(tokens)),
            Ok(None) => self.secondary.load(email),
            Err(TokenStoreError::Unavailable(reason)) => {
                tracing::warn!(%reason, "Secret Service unavailable; reading tokens from file");
                self.secondary.load(email)
            }
            Err(err) => Err(err),
        }
    }

    fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError> {
        match self.primary.save(email, tokens) {
            Ok(location) => {
                // Do not leave an older copy behind in the fallback.
                if let Err(err) = self.secondary.delete(email) {
                    tracing::warn!(%err, "could not remove the fallback token copy");
                }
                Ok(location)
            }
            Err(TokenStoreError::Unavailable(reason)) => {
                tracing::warn!(%reason, "Secret Service unavailable; saving tokens to a 0600 file");
                self.secondary.save(email, tokens)
            }
            Err(err) => Err(err),
        }
    }

    fn delete(&self, email: &Email) -> Result<(), TokenStoreError> {
        let primary = match self.primary.delete(email) {
            Err(TokenStoreError::Unavailable(_)) => Ok(()),
            other => other,
        };
        let secondary = self.secondary.delete(email);
        primary.and(secondary)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::Mutex;

    use super::*;
    use crate::auth::Secret;

    fn email() -> Email {
        Email::parse("t@example.com").unwrap()
    }

    fn tokens(tag: &str) -> Tokens {
        Tokens {
            refresh_token: Secret::new(format!("refresh-{tag}")),
            access_token: Secret::new(format!("access-{tag}")),
            expires_at: 42,
        }
    }

    #[derive(Default)]
    struct Memory(Mutex<HashMap<Email, Tokens>>);

    impl TokenStore for Memory {
        fn load(&self, email: &Email) -> Result<Option<Tokens>, TokenStoreError> {
            Ok(self.0.lock().unwrap().get(email).cloned())
        }
        fn save(&self, email: &Email, tokens: &Tokens) -> Result<TokenLocation, TokenStoreError> {
            self.0.lock().unwrap().insert(email.clone(), tokens.clone());
            Ok(TokenLocation::SecretService)
        }
        fn delete(&self, email: &Email) -> Result<(), TokenStoreError> {
            self.0.lock().unwrap().remove(email);
            Ok(())
        }
    }

    struct Failing(fn() -> TokenStoreError);

    impl TokenStore for Failing {
        fn load(&self, _: &Email) -> Result<Option<Tokens>, TokenStoreError> {
            Err((self.0)())
        }
        fn save(&self, _: &Email, _: &Tokens) -> Result<TokenLocation, TokenStoreError> {
            Err((self.0)())
        }
        fn delete(&self, _: &Email) -> Result<(), TokenStoreError> {
            Err((self.0)())
        }
    }

    fn down() -> TokenStoreError {
        TokenStoreError::Unavailable("no secret service".into())
    }

    fn broken() -> TokenStoreError {
        TokenStoreError::Backend("bad encoding".into())
    }

    #[test]
    fn file_store_roundtrip_with_private_modes() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(dir.path().join("tokens"));
        assert_eq!(store.load(&email()).unwrap(), None);

        let location = store.save(&email(), &tokens("a")).unwrap();
        let path = store.path(&email());
        assert_eq!(location, TokenLocation::File(path.clone()));
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let dir_mode = fs::metadata(dir.path().join("tokens"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(dir_mode & 0o777, 0o700);
        assert_eq!(store.load(&email()).unwrap(), Some(tokens("a")));

        store.delete(&email()).unwrap();
        store.delete(&email()).unwrap();
        assert_eq!(store.load(&email()).unwrap(), None);
    }

    #[test]
    fn file_store_tightens_loose_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(dir.path());
        store.save(&email(), &tokens("a")).unwrap();
        let path = store.path(&email());
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
        assert!(store.load(&email()).unwrap().is_some());
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }

    #[test]
    fn file_store_reports_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileTokenStore::new(dir.path());
        write_private(&store.path(&email()), b"not json").unwrap();
        assert!(matches!(
            store.load(&email()),
            Err(TokenStoreError::Corrupt(_))
        ));
    }

    #[test]
    fn falls_back_to_file_when_secret_service_is_down() {
        let dir = tempfile::tempdir().unwrap();
        let store = FallbackTokenStore::new(Failing(down), FileTokenStore::new(dir.path()));
        let location = store.save(&email(), &tokens("a")).unwrap();
        assert!(matches!(location, TokenLocation::File(_)));
        assert_eq!(store.load(&email()).unwrap(), Some(tokens("a")));
        store.delete(&email()).unwrap();
        assert_eq!(store.load(&email()).unwrap(), None);
    }

    #[test]
    fn saving_to_primary_removes_the_fallback_copy() {
        let dir = tempfile::tempdir().unwrap();
        let file = FileTokenStore::new(dir.path());
        file.save(&email(), &tokens("old")).unwrap();
        let store = FallbackTokenStore::new(Memory::default(), file.clone());
        // Nothing in the keyring yet: the file copy is still found.
        assert_eq!(store.load(&email()).unwrap(), Some(tokens("old")));

        assert_eq!(
            store.save(&email(), &tokens("new")).unwrap(),
            TokenLocation::SecretService
        );
        assert_eq!(file.load(&email()).unwrap(), None);
        assert_eq!(store.load(&email()).unwrap(), Some(tokens("new")));
    }

    #[test]
    fn other_secret_service_errors_are_not_hidden() {
        let dir = tempfile::tempdir().unwrap();
        let store = FallbackTokenStore::new(Failing(broken), FileTokenStore::new(dir.path()));
        assert!(matches!(
            store.save(&email(), &tokens("a")),
            Err(TokenStoreError::Backend(_))
        ));
        assert!(matches!(
            store.load(&email()),
            Err(TokenStoreError::Backend(_))
        ));
    }

    /// Needs a desktop session with a Secret Service (KWallet on Plasma):
    /// `cargo test -p zync-core -- --ignored keyring`.
    #[test]
    #[ignore = "uses the real Secret Service of the session"]
    fn keyring_roundtrip() {
        let store = KeyringTokenStore::with_service("zync-test");
        let email = Email::parse("keyring-test@example.com").unwrap();
        store.delete(&email).unwrap();
        assert_eq!(
            store.save(&email, &tokens("k")).unwrap(),
            TokenLocation::SecretService
        );
        assert_eq!(store.load(&email).unwrap(), Some(tokens("k")));
        store.delete(&email).unwrap();
        assert_eq!(store.load(&email).unwrap(), None);
    }
}
