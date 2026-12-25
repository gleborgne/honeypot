//! The code an agent of another machine starts from. Machines tell each other what git says of
//! their copies of a repository: addresses, branches, commits. The code itself only travels
//! through the online repository.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::ProjectId;

/// Where a run starts in one repository: a commit of an online branch.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeStart {
    /// Its name in the run.
    pub repo: String,
    pub branch: String,
    /// The whole id.
    pub commit: String,
}

/// `POST /code`: the copies a launch would work in, on the machine of the agent.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CodeQuestion {
    /// The projects of the task, the main one first.
    pub projects: Vec<ProjectId>,
    pub orchestration: String,
    /// Names of repositories; absent = all of them.
    #[serde(default)]
    pub repos: Option<Vec<String>>,
    /// Ask the online repositories again, whatever they said just before.
    #[serde(default)]
    pub again: bool,
}

/// `POST /code/here`: the copies this machine has of the same online repositories.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CodeHereQuestion {
    pub origins: Vec<CodeOrigin>,
    /// Where to look first, when several copies have the same address.
    #[serde(default)]
    pub projects: Vec<ProjectId>,
    #[serde(default)]
    pub again: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CodeOrigin {
    pub origin: String,
    /// The commit the other copy is on.
    #[serde(default)]
    pub copy: Option<String>,
}

/// The answer to both questions.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeAnswer {
    pub repos: Vec<CodeRepo>,
}

/// One copy of a repository, next to its online one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeRepo {
    pub project: ProjectId,
    /// Its name in the run, or in its project for `/code/here`.
    pub name: String,
    /// `github.com/acme/app`: the same on every machine. Absent: no online repository, or one
    /// that is a folder.
    #[serde(default)]
    pub origin: Option<String>,
    pub online: CodeOnline,
    /// The usual branch.
    #[serde(default)]
    pub main: Option<String>,
    /// What is checked out.
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub head: Option<CodeCommit>,
    /// The usual one, the current one, then the latest first.
    #[serde(default)]
    pub branches: Vec<CodeBranch>,
    /// Files changed since the last commit.
    #[serde(default)]
    pub changed_files: u32,
    /// `/code/here`: how many commits of the usual branch the other copy does not have. Absent:
    /// nobody can tell.
    #[serde(default)]
    pub missing: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CodeOnline {
    Reached,
    Refused {
        /// What git said, in one line.
        why: String,
    },
    /// No online repository.
    #[serde(other)]
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeCommit {
    pub id: String,
    /// Empty when only the id is known: the commit was not brought yet.
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeBranch {
    pub name: String,
    #[serde(default)]
    pub online: Option<CodeCommit>,
    /// This copy has a branch of that name.
    #[serde(default)]
    pub here: bool,
    /// Where it is in this copy, when it is not where the online one is.
    #[serde(default)]
    pub local: Option<CodeCommit>,
    /// The commits only this copy has, newest first; the count covers those not listed.
    #[serde(default)]
    pub commits: Vec<CodeCommit>,
    #[serde(default)]
    pub ahead: u32,
    /// The online commits this copy does not have.
    #[serde(default)]
    pub behind: u32,
}

/// `POST /code/push`: puts online what the human was shown of a branch, nothing newer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodePush {
    pub project: ProjectId,
    pub repo: String,
    pub branch: String,
    pub commit: String,
}

/// `GET /origins`: the online repositories a project works on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectOrigins {
    pub project: ProjectId,
    pub repos: Vec<RepoOrigin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RepoOrigin {
    pub name: String,
    #[serde(default)]
    pub origin: Option<String>,
}

/// Whether two addresses are the same repository: hosts do not agree on capitals.
pub fn same_origin(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
