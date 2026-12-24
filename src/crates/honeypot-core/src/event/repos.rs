//! The repositories an execution works in.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// One repository of an execution's workspace.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceRepo {
    pub name: String,
    /// Branch the agents work on, when known.
    #[serde(default)]
    pub branch: Option<String>,
    /// Directory the agents work in (the repository, or its worktree).
    pub workdir: PathBuf,
}

/// One repository of a named worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorktreeRepo {
    pub name: String,
    pub branch: String,
    pub workdir: PathBuf,
    /// Commit the branch starts from.
    pub base: String,
}

impl From<&WorktreeRepo> for WorkspaceRepo {
    fn from(repo: &WorktreeRepo) -> Self {
        Self {
            name: repo.name.clone(),
            branch: Some(repo.branch.clone()),
            workdir: repo.workdir.clone(),
        }
    }
}
