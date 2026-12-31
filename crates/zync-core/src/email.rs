//! Validated account e-mail. It names directories and keyring entries, so it must never
//! contain path separators or control characters.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A Google account e-mail, lowercased.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Email(String);

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid e-mail address {0:?}")]
pub struct EmailError(pub String);

impl Email {
    pub fn parse(raw: &str) -> Result<Self, EmailError> {
        let value = raw.trim().to_ascii_lowercase();
        let invalid = || EmailError(raw.to_owned());
        if value.is_empty() || value.len() > 254 || value.starts_with('.') {
            return Err(invalid());
        }
        if value
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '/' | '\\'))
        {
            return Err(invalid());
        }
        let (local, domain) = value.split_once('@').ok_or_else(invalid)?;
        if local.is_empty() || domain.is_empty() || domain.contains('@') || !domain.contains('.') {
            return Err(invalid());
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Email {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl TryFrom<String> for Email {
    type Error = EmailError;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        Self::parse(&value)
    }
}

impl From<Email> for String {
    fn from(value: Email) -> Self {
        value.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_lowercases() {
        let email = Email::parse("  Thiago.Dev@Example.com ").unwrap();
        assert_eq!(email.as_str(), "thiago.dev@example.com");
    }

    #[test]
    fn rejects_unsafe_values() {
        for raw in [
            "",
            "no-at-sign",
            "@example.com",
            "user@",
            "user@localhost",
            "a@b@c.com",
            "../x@example.com",
            ".hidden@example.com",
            "user/x@example.com",
            "user\\x@example.com",
            "us er@example.com",
            "user\n@example.com",
        ] {
            assert!(Email::parse(raw).is_err(), "{raw:?} should be rejected");
        }
    }

    #[test]
    fn serde_validates() {
        let ok: Email = serde_json::from_str("\"A@B.io\"").unwrap();
        assert_eq!(ok.as_str(), "a@b.io");
        assert!(serde_json::from_str::<Email>("\"a/b@c.io\"").is_err());
    }
}
