//! Engine errors.
//!
//! [`EngineError`] is for callers of the Rust API (developer-facing, English).
//! Failures of a step are not errors: they are journaled as step states.

use std::path::PathBuf;

use honeypot_core::{ChatId, ExecutionId, RequestId};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Store(#[from] honeypot_store::StoreError),
    #[error(transparent)]
    Git(#[from] honeypot_git::GitError),
    #[error("I/O on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot serialize: {0}")]
    Json(#[from] serde_json::Error),
    #[error("unknown execution {0}")]
    UnknownExecution(ExecutionId),
    #[error("no pending request {0}")]
    UnknownRequest(RequestId),
    #[error("request {0} does not take this kind of answer")]
    WrongAnswerKind(RequestId),
    #[error("unknown repository {0:?}")]
    UnknownRepo(String),
    #[error("invalid artifact name {0:?}")]
    InvalidArtifactName(String),
    #[error("{0}")]
    Invalid(String),

    // --- Human messages to agent sessions (see `crate::messages`) ---
    #[error("unknown agent {0:?}")]
    UnknownAgent(String),
    /// The agent exists but has no live session to write to (queued, parked, finished).
    #[error("agent {0:?} has no running session")]
    AgentNotRunning(String),
    #[error("unknown chat {0}")]
    UnknownChat(ChatId),
    #[error("the message is empty")]
    EmptyMessage,
    #[error("too many images: {count} (at most {max})")]
    TooManyImages { count: usize, max: usize },
    #[error("image of {size} bytes is too large (at most {max})")]
    ImageTooLarge { size: usize, max: usize },
    #[error("unsupported image type {0:?} (png, jpeg, gif or webp)")]
    ImageTypeUnsupported(String),
    /// The agent's harness takes no images.
    #[error("this agent's harness does not accept images")]
    ImagesUnsupported,
}

impl EngineError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
