//! Errors of a tool call.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolErrorCode {
    /// The execution or the agent is not live.
    NotFound,
    /// The caller's role does not allow this tool.
    Forbidden,
    InvalidInput,
    /// Allowed, but not now (e.g. `complete_step` while a sub-agent runs).
    Refused,
    Internal,
}

/// Error of a tool call (developer-facing message, English).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct ToolError {
    pub code: ToolErrorCode,
    pub message: String,
}

impl ToolError {
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::InvalidInput, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::Forbidden, message)
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::Refused, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::NotFound, message)
    }
}

impl From<honeypot_workspace::WorkspaceError> for ToolError {
    fn from(e: honeypot_workspace::WorkspaceError) -> Self {
        crate::error::EngineError::from(e).into()
    }
}

impl From<crate::error::EngineError> for ToolError {
    fn from(e: crate::error::EngineError) -> Self {
        use crate::error::EngineError as E;
        let code = match &e {
            E::InvalidArtifactName(_) | E::UnknownRepo(_) => ToolErrorCode::InvalidInput,
            E::UnknownExecution(_) | E::UnknownRequest(_) => ToolErrorCode::NotFound,
            E::UncommittedChanges(_) => ToolErrorCode::Refused,
            _ => ToolErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}
