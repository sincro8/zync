//! Tokens of one account. Secrets never show up in `Debug` output or logs.

use std::fmt;
use std::time::Duration;

use serde::{Deserialize, Serialize};

/// A secret string whose `Debug` output is redacted.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(***)")
    }
}

/// What the token store keeps: `{refresh_token, access_token, expires_at}`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub refresh_token: Secret,
    pub access_token: Secret,
    /// Unix seconds.
    pub expires_at: i64,
}

impl Tokens {
    /// True when the access token expires in less than `margin` from `now` (Unix seconds).
    pub fn expires_within(&self, margin: Duration, now: i64) -> bool {
        let margin = i64::try_from(margin.as_secs()).unwrap_or(i64::MAX);
        self.expires_at.saturating_sub(now) < margin
    }

    pub fn to_json(&self) -> String {
        // Serializing three strings and an integer cannot fail.
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn from_json(text: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Tokens {
        Tokens {
            refresh_token: Secret::new("refresh-secret"),
            access_token: Secret::new("access-secret"),
            expires_at: 1_000,
        }
    }

    #[test]
    fn debug_is_redacted() {
        let text = format!("{:?}", sample());
        assert!(!text.contains("secret\""), "{text}");
        assert!(!text.contains("refresh-secret") && !text.contains("access-secret"));
    }

    #[test]
    fn json_shape() {
        let json = sample().to_json();
        assert_eq!(
            json,
            r#"{"refresh_token":"refresh-secret","access_token":"access-secret","expires_at":1000}"#
        );
        assert_eq!(Tokens::from_json(&json).unwrap(), sample());
    }

    #[test]
    fn expiry_margin() {
        let tokens = sample();
        let minute = Duration::from_secs(60);
        assert!(!tokens.expires_within(minute, 900));
        assert!(tokens.expires_within(minute, 941));
        assert!(tokens.expires_within(minute, 2_000));
    }
}
