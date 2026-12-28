//! Errors of the workspace operations (developer-facing, English).

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum WorkspaceError {
    #[error(transparent)]
    Git(#[from] honeypot_git::GitError),
    #[error("I/O on {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("unknown repository {0:?}")]
    UnknownRepo(String),
    /// Neither a folder nor the Git history holds the code of this repository any more.
    #[error("the worktree of repository {0:?} is gone, and Git no longer holds its changes")]
    CodeLost(String),
    #[error("{0}")]
    Invalid(String),
}

impl WorkspaceError {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: path.into(),
            source,
        }
    }
}
