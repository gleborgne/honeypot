//! Why a write is refused, with diagnostics positioned in the text.

use std::path::{Path, PathBuf};

use crate::loader::{Diagnostic, Severity};

/// A [`Diagnostic`] with its position in the text, when it is known (1-based).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Located {
    pub diagnostic: Diagnostic,
    pub line: Option<usize>,
    pub column: Option<usize>,
}

impl Located {
    pub fn new(diagnostic: Diagnostic) -> Self {
        Self {
            diagnostic,
            line: None,
            column: None,
        }
    }

    pub fn is_error(&self) -> bool {
        self.diagnostic.severity == Severity::Error
    }
}

// ---------------------------------------------------------------------------
// Errors and results
// ---------------------------------------------------------------------------

#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The file changed since the client read it (or appeared / vanished). `current` is the
    /// hash of what is on disk now, `None` when the file does not exist.
    #[error("{} changed since it was read", path.display())]
    Conflict {
        path: PathBuf,
        current: Option<String>,
    },
    /// The content does not validate: nothing was written.
    #[error("{} is not valid ({} problem(s))", path.display(), diagnostics.len())]
    Invalid {
        path: PathBuf,
        diagnostics: Vec<Located>,
    },
    #[error("{} already exists", .0.display())]
    Exists(PathBuf),
    #[error("{} does not exist", .0.display())]
    NotFound(PathBuf),
    /// A name that cannot be a file name (`a-z A-Z 0-9 . _ -`, not starting with `.` or `-`).
    #[error("invalid name {0:?}")]
    InvalidName(String),
    #[error("unknown template {0:?}")]
    UnknownTemplate(String),
    /// A learned permission to revoke is not there.
    #[error("no learned permission {0:?}")]
    UnknownRule(String),
    /// Deleting the project's files would delete one of its repositories.
    #[error("repository {} is inside the project folder", .0.display())]
    RepoInsideHome(PathBuf),
    #[error("cannot write {}: {source}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

impl WriteError {
    pub(super) fn io(path: &Path) -> impl FnOnce(std::io::Error) -> Self + '_ {
        move |source| Self::Io {
            path: path.to_path_buf(),
            source,
        }
    }
}
