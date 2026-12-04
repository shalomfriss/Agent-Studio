//! Application error type.
//!
//! Mirrors the spec's HTTP error contract
//! (`{ code, message, fieldErrors?, retryable, requestId }`) but travels over
//! Tauri IPC instead of HTTP. Every command returns `Result<T, AppError>`; the
//! UI renders `fieldErrors` beside inputs and `message` as actionable toast text.

use serde::Serialize;
use std::collections::BTreeMap;

/// Stable machine-readable error codes. These map onto the spec's HTTP status
/// semantics (400 / 403 / 404 / 409 / 422 / 429) so a future HTTP transport can
/// reuse them verbatim.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// Malformed input (HTTP 400).
    BadRequest,
    /// Caller is not permitted to perform the action (HTTP 403).
    Forbidden,
    /// Resource or version does not exist (HTTP 404).
    NotFound,
    /// Optimistic-concurrency / lifecycle-state conflict (HTTP 409).
    Conflict,
    /// Semantic validation failed (HTTP 422).
    Unprocessable,
    /// Rate or budget throttling (HTTP 429).
    Throttled,
    /// Unexpected internal failure (HTTP 500).
    Internal,
}

/// A validation problem attached to a specific field path (JSON Pointer-ish).
#[derive(Debug, Clone, Serialize)]
pub struct FieldError {
    pub path: String,
    pub message: String,
}

#[derive(Debug, Serialize)]
pub struct AppError {
    pub code: ErrorCode,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub field_errors: Option<Vec<FieldError>>,
    pub retryable: bool,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let retryable = matches!(code, ErrorCode::Throttled | ErrorCode::Internal);
        AppError {
            code,
            message: message.into(),
            field_errors: None,
            retryable,
        }
    }

    pub fn bad_request(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::BadRequest, msg)
    }

    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, msg)
    }

    pub fn conflict(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Conflict, msg)
    }

    pub fn internal(msg: impl Into<String>) -> Self {
        Self::new(ErrorCode::Internal, msg)
    }

    /// Build a 422 with per-field errors from a validation pass.
    pub fn unprocessable(fields: Vec<FieldError>) -> Self {
        AppError {
            code: ErrorCode::Unprocessable,
            message: format!("{} validation error(s)", fields.len()),
            field_errors: Some(fields),
            retryable: false,
        }
    }
}

impl std::fmt::Display for AppError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}: {}", self.code, self.message)
    }
}

impl std::error::Error for AppError {}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> Self {
        match e {
            sqlx::Error::RowNotFound => AppError::not_found("Resource not found"),
            other => AppError::internal(format!("database error: {other}")),
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::bad_request(format!("invalid JSON: {e}"))
    }
}

/// Convenience alias used throughout the command layer.
pub type AppResult<T> = Result<T, AppError>;

/// Helper to accumulate field errors keyed by path (de-duplicates by last write).
#[derive(Default)]
pub struct FieldErrors(BTreeMap<String, String>);

impl FieldErrors {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, path: impl Into<String>, message: impl Into<String>) {
        self.0.insert(path.into(), message.into());
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn into_vec(self) -> Vec<FieldError> {
        self.0
            .into_iter()
            .map(|(path, message)| FieldError { path, message })
            .collect()
    }
}
