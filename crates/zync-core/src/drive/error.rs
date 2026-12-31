//! Drive API errors and how a failed response is classified.

use serde::Deserialize;

use crate::auth::AuthError;

#[derive(Debug, thiserror::Error)]
pub enum DriveError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    #[error("the Drive API rejected the credentials (HTTP 401)")]
    Unauthorized,
    #[error("not found on Drive")]
    NotFound,
    #[error("permission denied by Drive ({reason})")]
    PermissionDenied { reason: String },
    #[error("Drive storage quota exceeded")]
    QuotaExceeded,
    #[error("Drive API returned HTTP {status}{}: {message}", reason.as_deref().map(|r| format!(" ({r})")).unwrap_or_default())]
    Api {
        status: u16,
        reason: Option<String>,
        message: String,
    },
    #[error("could not reach the Drive API: {0}")]
    Network(#[source] reqwest::Error),
    /// Offline, the single attempt got no answer within the short limit.
    #[error("the Drive API did not answer (offline)")]
    Unreachable,
    #[error("unexpected response from the Drive API: {0}")]
    Decode(String),
    #[error("the upload session expired")]
    UploadSessionExpired,
}

impl DriveError {
    pub fn is_network(&self) -> bool {
        matches!(
            self,
            DriveError::Network(_) | DriveError::Unreachable | DriveError::Auth(AuthError::Http(_))
        )
    }
}

/// What to do with a non-2xx response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Disposition {
    /// Refresh the token once and repeat (401).
    Reauthorize,
    /// Back off and repeat.
    Retry,
    /// Repeat after the longest delay (`dailyLimitExceeded`).
    RetryLong,
    /// Give up now.
    Fail,
}

const RATE_LIMIT_REASONS: [&str; 2] = ["userRateLimitExceeded", "rateLimitExceeded"];
const DAILY_LIMIT_REASON: &str = "dailyLimitExceeded";

pub(crate) fn disposition(status: u16, reason: Option<&str>) -> Disposition {
    match (status, reason) {
        (401, _) => Disposition::Reauthorize,
        (429 | 500 | 502 | 503 | 504, _) => Disposition::Retry,
        (403, Some(reason)) if RATE_LIMIT_REASONS.contains(&reason) => Disposition::Retry,
        (403, Some(DAILY_LIMIT_REASON)) => Disposition::RetryLong,
        _ => Disposition::Fail,
    }
}

/// `{"error": {"code": 403, "message": "...", "errors": [{"reason": "..."}]}}`
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ApiError {
    pub status: u16,
    pub reason: Option<String>,
    pub message: String,
}

impl ApiError {
    pub fn parse(status: u16, body: &[u8]) -> Self {
        #[derive(Deserialize)]
        struct Body {
            error: Detail,
        }
        #[derive(Deserialize)]
        struct Detail {
            #[serde(default)]
            message: String,
            #[serde(default)]
            errors: Vec<Item>,
        }
        #[derive(Deserialize)]
        struct Item {
            reason: Option<String>,
        }
        match serde_json::from_slice::<Body>(body) {
            Ok(Body { error }) => Self {
                status,
                reason: error.errors.into_iter().find_map(|item| item.reason),
                message: error.message,
            },
            Err(_) => Self {
                status,
                reason: None,
                message: String::from_utf8_lossy(body).chars().take(200).collect(),
            },
        }
    }

    pub fn into_error(self) -> DriveError {
        match (self.status, self.reason.as_deref()) {
            (404, _) => DriveError::NotFound,
            (403, Some("storageQuotaExceeded")) => DriveError::QuotaExceeded,
            (403, Some(reason))
                if !RATE_LIMIT_REASONS.contains(&reason) && reason != DAILY_LIMIT_REASON =>
            {
                DriveError::PermissionDenied {
                    reason: reason.to_owned(),
                }
            }
            (403, None) => DriveError::PermissionDenied {
                reason: "forbidden".into(),
            },
            _ => DriveError::Api {
                status: self.status,
                reason: self.reason,
                message: self.message,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(reason: &str) -> Vec<u8> {
        format!(r#"{{"error":{{"code":403,"message":"msg","errors":[{{"reason":"{reason}"}}]}}}}"#)
            .into_bytes()
    }

    #[test]
    fn dispositions() {
        assert_eq!(disposition(401, None), Disposition::Reauthorize);
        for status in [429, 500, 502, 503, 504] {
            assert_eq!(disposition(status, None), Disposition::Retry);
        }
        assert_eq!(
            disposition(403, Some("userRateLimitExceeded")),
            Disposition::Retry
        );
        assert_eq!(
            disposition(403, Some("rateLimitExceeded")),
            Disposition::Retry
        );
        assert_eq!(
            disposition(403, Some("dailyLimitExceeded")),
            Disposition::RetryLong
        );
        assert_eq!(
            disposition(403, Some("insufficientFilePermissions")),
            Disposition::Fail
        );
        assert_eq!(disposition(400, None), Disposition::Fail);
        assert_eq!(disposition(404, Some("notFound")), Disposition::Fail);
    }

    #[test]
    fn parses_google_error_body() {
        let error = ApiError::parse(403, &body("insufficientFilePermissions"));
        assert_eq!(error.reason.as_deref(), Some("insufficientFilePermissions"));
        assert_eq!(error.message, "msg");
        assert!(matches!(
            error.into_error(),
            DriveError::PermissionDenied { .. }
        ));
        assert!(matches!(
            ApiError::parse(403, &body("storageQuotaExceeded")).into_error(),
            DriveError::QuotaExceeded
        ));
        assert!(matches!(
            ApiError::parse(404, b"").into_error(),
            DriveError::NotFound
        ));
        let html = ApiError::parse(502, b"<html>Bad Gateway</html>");
        assert_eq!(html.reason, None);
        assert!(matches!(
            html.into_error(),
            DriveError::Api { status: 502, .. }
        ));
    }
}
