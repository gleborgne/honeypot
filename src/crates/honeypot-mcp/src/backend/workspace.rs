//! The shared workspace: checks, file claims and worktrees.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunCheckRequest {
    /// Name of the check to run, as declared in the project configuration (e.g. `build`, `test`).
    pub check: String,
    /// Repository whose check to run. Omit to use your own repository.
    #[serde(default)]
    pub repo: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RunCheckResponse {
    /// Whether the check succeeded.
    pub passed: bool,
    /// Process exit code, if the check ran a process to completion.
    #[serde(default)]
    pub exit_code: Option<i32>,
    /// Captured output, possibly truncated to its most relevant part.
    pub output: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClaimFileRequest {
    /// Path relative to the workspace root.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ClaimFileResponse {
    /// True if you now hold the claim.
    pub granted: bool,
    /// Agent currently holding the claim when it was not granted.
    #[serde(default)]
    pub held_by: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReleaseFileRequest {
    /// Path relative to the workspace root.
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateWorktreeRequest {
    /// Lowercase letters, digits and `-`, 24 characters at most. Unique in the task;
    /// calling again with the same name returns the same worktree.
    pub name: String,
    /// Repositories to copy. Default: all of yours.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Commit, branch or tag to start from. Default: your last commit.
    #[serde(default)]
    pub base: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct CreateWorktreeResponse {
    pub name: String,
    /// Its branch, with the same name in every repository.
    pub branch: String,
    /// True when the worktree already existed: nothing was created.
    #[serde(default)]
    pub existing: bool,
    /// Folder of each repository, by repository name.
    pub repos: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IntegrateWorktreeRequest {
    /// Name of the worktree (`worktree` in the result of `spawn_agent`).
    pub name: String,
    /// On a conflict, ask the human which version of each file to keep, and wait for it. Only
    /// when you cannot tell yourself.
    #[serde(default)]
    pub ask_human: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct IntegrateWorktreeResponse {
    /// True: everything is merged and the worktree is gone.
    pub integrated: bool,
    /// What to do when it is not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// By repository name.
    pub repos: std::collections::BTreeMap<String, MergedRepo>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct MergedRepo {
    /// `merged`, `up_to_date` or `conflict` (nothing changed in this repository).
    pub outcome: String,
    /// The commit you are on now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    /// Files changed on both sides.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conflicts: Vec<String>,
}
