//! API errors: a stable machine-readable `code` plus an English developer message.
//!
//! Clients (CLI, desktop UI) translate the `code` into the user's language; the
//! `message` is only a fallback and a debugging aid.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use honeypot_engine::EngineError;
use honeypot_store::{AccountsError, StoreError};
use serde_json::json;

#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
    /// Extra fields of the error object (`current_hash`, `diagnostics`, `used_by`…).
    pub extra: serde_json::Map<String, serde_json::Value>,
}

pub type ApiResult<T> = Result<T, ApiError>;

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str, message: impl Into<String>) -> Self {
        Self {
            status,
            code,
            message: message.into(),
            extra: serde_json::Map::new(),
        }
    }

    /// Adds a field to the error object.
    #[must_use]
    pub fn with(mut self, key: &str, value: impl Into<serde_json::Value>) -> Self {
        self.extra.insert(key.to_owned(), value.into());
        self
    }

    pub fn not_found(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::NOT_FOUND, code, message)
    }

    pub fn conflict(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::CONFLICT, code, message)
    }

    pub fn invalid(code: &'static str, message: impl Into<String>) -> Self {
        Self::new(StatusCode::UNPROCESSABLE_ENTITY, code, message)
    }

    pub fn internal(message: impl ToString) -> Self {
        Self::new(
            StatusCode::INTERNAL_SERVER_ERROR,
            "internal",
            message.to_string(),
        )
    }
}

impl ApiError {
    /// Why, in one word: the `reason` field when there is one, else the code.
    pub fn reason(&self) -> &str {
        let reason = self.extra.get("reason").and_then(|r| r.as_str());
        reason.unwrap_or(self.code)
    }
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for ApiError {}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        // The client shows a general sentence: the reason must be in the log too.
        if self.status.is_server_error() {
            tracing::error!(code = self.code, "{}", self.message);
        }
        let mut error = self.extra;
        error.insert("code".to_owned(), json!(self.code));
        error.insert("message".to_owned(), json!(self.message));
        let body = Json(json!({ "error": error }));
        (self.status, body).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        Self::internal(e)
    }
}

impl From<AccountsError> for ApiError {
    fn from(e: AccountsError) -> Self {
        let status = match &e {
            AccountsError::Unknown => StatusCode::NOT_FOUND,
            AccountsError::NameTaken => StatusCode::CONFLICT,
            AccountsError::Name | AccountsError::Machine => StatusCode::UNPROCESSABLE_ENTITY,
            AccountsError::Io(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        Self::new(status, e.code(), e.to_string())
    }
}

impl From<EngineError> for ApiError {
    fn from(e: EngineError) -> Self {
        match &e {
            EngineError::UnknownExecution(_) => Self::not_found("unknown_execution", e.to_string()),
            EngineError::UnknownRequest(_) => Self::not_found("unknown_request", e.to_string()),
            EngineError::WrongAnswerKind(_) => Self::invalid("wrong_answer_kind", e.to_string()),
            EngineError::UnknownRepo(_) => Self::invalid("unknown_repo", e.to_string()),
            EngineError::InvalidArtifactName(_) => {
                Self::invalid("invalid_artifact_name", e.to_string())
            }
            EngineError::Invalid(_) => Self::invalid("invalid", e.to_string()),
            // Human messages and chats.
            EngineError::UnknownAgent(_) => Self::not_found("unknown_agent", e.to_string()),
            EngineError::UnknownChat(_) => Self::not_found("unknown_chat", e.to_string()),
            EngineError::UnknownAccount(_) => Self::not_found("unknown_account", e.to_string()),
            EngineError::AgentNotRunning(_) => Self::conflict("agent_not_running", e.to_string()),
            EngineError::NoTurn(_) => Self::conflict("no_turn", e.to_string()),
            EngineError::MessageDelivered(_) => Self::conflict("message_delivered", e.to_string()),
            EngineError::NotSupported(_) => Self::invalid("not_supported", e.to_string()),
            EngineError::InvalidSetting(_) => Self::invalid("invalid_setting", e.to_string()),
            EngineError::EmptyMessage => Self::invalid("empty_message", e.to_string()),
            EngineError::TooManyImages { .. } => Self::invalid("too_many_images", e.to_string()),
            EngineError::ImageTooLarge { .. } => Self::new(
                StatusCode::PAYLOAD_TOO_LARGE,
                "image_too_large",
                e.to_string(),
            ),
            EngineError::ImageTypeUnsupported(_) => Self::new(
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                "image_type_unsupported",
                e.to_string(),
            ),
            EngineError::ImagesUnsupported => Self::invalid("images_unsupported", e.to_string()),
            EngineError::StepNotRunning(_) => Self::conflict("step_not_running", e.to_string()),
            EngineError::RewindUnreachable(_) => {
                Self::conflict("rewind_unreachable", e.to_string())
            }
            EngineError::NoCheckpoint(_) => Self::conflict("no_checkpoint", e.to_string()),
            EngineError::HandEdits => Self::conflict("hand_edits", e.to_string()),
            EngineError::CodeChanged => Self::conflict("code_changed", e.to_string()),
            EngineError::RollbackBlocked => Self::conflict("rollback_blocked", e.to_string()),
            EngineError::NotInterrupted(_) => Self::conflict("not_interrupted", e.to_string()),
            EngineError::Talking(_) => Self::conflict("agent_talking", e.to_string()),
            EngineError::CodeLost(_) => Self::conflict("code_lost", e.to_string()),
            EngineError::WorkspaceGone => Self::conflict("workspace_gone", e.to_string()),
            _ => Self::internal(e),
        }
    }
}

impl From<axum::extract::rejection::QueryRejection> for ApiError {
    fn from(e: axum::extract::rejection::QueryRejection) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", e.body_text())
    }
}

/// JSON body that failed to parse, or a bad query string.
impl From<axum::extract::rejection::JsonRejection> for ApiError {
    fn from(e: axum::extract::rejection::JsonRejection) -> Self {
        Self::new(StatusCode::BAD_REQUEST, "bad_request", e.body_text())
    }
}
