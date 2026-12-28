//! Engine errors.
//!
//! [`EngineError`] is for callers of the Rust API (developer-facing, English).
//! Failures of a step are not errors: they are journaled as step states.

use std::path::PathBuf;

use honeypot_core::{ChatId, ExecutionId, RequestId, StepId};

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
    /// A run started by an agent begins at the last commit: the rest would be missing.
    #[error(
        "repository {0:?} has changes that are not committed: the new run would not see them. \
         Commit them first"
    )]
    UncommittedChanges(String),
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
    /// "Stop the turn" when no turn runs.
    #[error("agent {0:?} has no turn to stop")]
    NoTurn(String),
    /// Too late to change, take back or send this message now: the agent has it.
    #[error("message {0} was already delivered")]
    MessageDelivered(String),
    /// The harness of the agent cannot do it (see `SessionControls`).
    #[error("this agent's harness cannot {0}")]
    NotSupported(&'static str),
    #[error("unknown model or effort {0:?}")]
    InvalidSetting(String),
    #[error("unknown chat {0}")]
    UnknownChat(ChatId),
    /// An account HoneyPot does not have (any more), as its quota names it.
    #[error("unknown account {0}")]
    UnknownAccount(String),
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
    /// "Cancel this step" when that step (or any step, for `None`) is not running.
    #[error("step {0:?} is not running")]
    StepNotRunning(Option<StepId>),
    /// "Go back before X" when X is not in the step list of a running step.
    #[error("cannot go back to step {0}: it is not part of the running steps' lists")]
    RewindUnreachable(StepId),
    #[error("step {0} has no checkpoint to go back to")]
    NoCheckpoint(StepId),
    /// The human answers a gate without having seen what changed by hand since it opened.
    #[error("files changed by hand since this gate opened: look at them before you answer")]
    HandEdits,
    /// The human saw an older state of the code.
    #[error("the code changed since it was read: look at it again before you answer")]
    CodeChanged,
    /// Other executions work on the same current branch (§8): forcing is needed.
    #[error("other executions share the branch: going back would erase their work")]
    RollbackBlocked,
    /// Only an execution the service stopped by crashing or closing can be resumed.
    #[error("execution {0} was not interrupted: there is nothing to resume")]
    NotInterrupted(ExecutionId),
    /// An agent of this finished or interrupted execution answers the human.
    #[error("an agent of execution {0} is answering the user: wait for the end of its turn")]
    Talking(ExecutionId),
    /// The folder where the agent worked was removed (the task was closed, for example).
    #[error("the folder where this agent worked no longer exists")]
    WorkspaceGone,
    /// The worktree of a run disappeared, and its changes are not in the Git history either.
    #[error("the worktree of repository {0:?} is gone, and Git no longer holds its changes")]
    CodeLost(String),
}

impl From<honeypot_workspace::WorkspaceError> for EngineError {
    fn from(error: honeypot_workspace::WorkspaceError) -> Self {
        use honeypot_workspace::WorkspaceError as W;
        match error {
            W::Git(e) => Self::Git(e),
            W::Io { path, source } => Self::Io { path, source },
            W::UnknownRepo(name) => Self::UnknownRepo(name),
            W::CodeLost(repo) => Self::CodeLost(repo),
            W::Invalid(why) => Self::Invalid(why),
        }
    }
}

impl EngineError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
