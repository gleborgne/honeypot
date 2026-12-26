use std::path::PathBuf;

/// Errors of the git layer. Messages are English diagnostics; the caller
/// translates user-visible text.
#[derive(Debug, thiserror::Error)]
pub enum GitError {
    /// The `git` executable could not be started (not installed / not on PATH).
    #[error("git executable not found or not runnable: {0}")]
    GitNotFound(#[source] std::io::Error),
    /// The given path is not inside a git repository.
    #[error("not a git repository: {}", .0.display())]
    NotARepository(PathBuf),
    /// A git command exited with a failure status.
    #[error("git {args} failed (exit {code:?}): {stderr}")]
    CommandFailed {
        args: String,
        code: Option<i32>,
        stderr: String,
    },
    /// A git command was killed: it took longer than its limit.
    #[error("git took longer than {} s", .0.as_secs())]
    TimedOut(std::time::Duration),
    /// An execution id, step name or branch name is not usable in a ref.
    #[error("invalid name for a git ref: {0:?}")]
    InvalidName(String),
    /// No checkpoint exists for this execution/step.
    #[error("checkpoint not found: {0}")]
    CheckpointNotFound(String),
    /// Filesystem error (temporary index, file removal...).
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Git produced output that could not be parsed.
    #[error("unexpected git output: {0}")]
    Parse(String),
}

pub type Result<T> = std::result::Result<T, GitError>;
