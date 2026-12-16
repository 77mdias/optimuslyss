use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use specta::Type;

/// Error shape shared by every command (SRS §7.1). No field ever carries a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct ApiError {
    /// Stable snake_case code, e.g. `permission_denied`.
    pub code: String,
    /// i18n key the interface translates.
    pub message_key: String,
    pub params: BTreeMap<String, String>,
    pub retryable: bool,
}

impl ApiError {
    pub fn new(code: &str) -> Self {
        Self {
            code: code.to_owned(),
            message_key: format!("error.{code}"),
            params: BTreeMap::new(),
            retryable: false,
        }
    }

    pub fn with_param(mut self, key: &str, value: impl ToString) -> Self {
        self.params.insert(key.to_owned(), value.to_string());
        self
    }

    /// Contract declared, body not built yet (M1 slices replace these).
    pub fn not_implemented() -> Self {
        Self::new("not_implemented")
    }

    pub(crate) fn invalid_params(e: serde_json::Error) -> Self {
        // Only the position: the serde message may echo user data.
        Self::new("invalid_params")
            .with_param("line", e.line())
            .with_param("column", e.column())
    }

    pub(crate) fn unknown_method(method: &str) -> Self {
        Self::new("unknown_method").with_param("method", method)
    }

    pub(crate) fn internal() -> Self {
        Self::new("internal")
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.code)
    }
}

impl std::error::Error for ApiError {}
