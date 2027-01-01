//! Deterministic actions of the engine (spec §7, step type `action`):
//! shell commands (`run_command`, `run_check`, `command` exit conditions) and the
//! git host operations (`git_push`, `create_pr`) behind the [`GitHost`] trait.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use honeypot_core::ExecutionId;
use honeypot_core::pull_request::{PullEnd, PullRequest};
use honeypot_i18n::{tr, trf};
use serde::{Deserialize, Serialize};

use crate::error::WorkspaceError;
/// Locks a mutex, ignoring poisoning: no critical section here leaves data half written.
fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|p| p.into_inner())
}

/// Result of a shell command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CommandOutput {
    /// `None` when the process was killed by a signal.
    pub exit_code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl CommandOutput {
    pub fn success(&self) -> bool {
        self.exit_code == Some(0)
    }

    /// Last lines of the combined output, for error messages.
    pub fn tail(&self) -> String {
        let all = format!("{}{}", self.stdout, self.stderr);
        let lines: Vec<&str> = all.lines().collect();
        let start = lines.len().saturating_sub(20);
        lines[start..].join("\n")
    }

    /// Last `max` lines of the combined output; a first line says how many were dropped.
    pub fn tail_lines(&self, max: usize) -> String {
        let all = format!("{}{}", self.stdout, self.stderr);
        let lines: Vec<&str> = all.lines().collect();
        let start = lines.len().saturating_sub(max);
        let kept = lines[start..].join("\n");
        if start == 0 {
            kept
        } else {
            format!("[... {start} earlier lines omitted ...]\n{kept}")
        }
    }
}

fn shell(command: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("cmd".into(), vec!["/C".into(), command.into()])
    } else {
        ("sh".into(), vec!["-c".into(), command.into()])
    }
}

/// Runs `command` through the platform shell in `dir`.
pub async fn run_shell(command: &str, dir: &Path) -> Result<CommandOutput, WorkspaceError> {
    let (program, args) = shell(command);
    let output = tokio::process::Command::new(&program)
        .args(&args)
        .current_dir(dir)
        .envs(crate::git_env::platform_git_config())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| WorkspaceError::io(dir, e))?;
    Ok(CommandOutput {
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Blocking variant, for the workspace preparation.
pub fn run_shell_blocking(command: &str, dir: &Path) -> Result<CommandOutput, WorkspaceError> {
    let (program, args) = shell(command);
    let output = std::process::Command::new(&program)
        .args(&args)
        .current_dir(dir)
        .envs(crate::git_env::platform_git_config())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| WorkspaceError::io(dir, e))?;
    Ok(CommandOutput {
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// `git_push` of one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRequest {
    pub execution: ExecutionId,
    pub repo: String,
    pub workdir: PathBuf,
    /// Worktree branch, `None` in current-branch mode (push the current branch).
    pub branch: Option<String>,
}

/// `create_pr` for one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrRequest {
    pub execution: ExecutionId,
    pub repo: String,
    pub workdir: PathBuf,
    pub branch: Option<String>,
    pub title: String,
    /// `summary.md` when it exists, else the task description.
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrInfo {
    pub url: String,
}

/// What a run may ask of the remote of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteAction {
    Push,
    PullRequest,
}

/// What is missing for a [`RemoteAction`] to ever work.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Lack {
    #[error("the repository has no remote")]
    NoRemote,
    #[error("the remote is a folder: a pull request needs GitHub or Azure DevOps")]
    LocalFolder,
    #[error("{host} is not supported: a pull request needs GitHub or Azure DevOps")]
    UnsupportedHost { host: String },
    /// The command line tool of the site.
    #[error("the program {program} is not installed")]
    MissingProgram { program: &'static str },
}

impl Lack {
    /// In the words of the human.
    pub fn text(&self) -> String {
        match self {
            Self::NoRemote => tr("engine.git_host.no_remote"),
            Self::LocalFolder => tr("engine.git_host.folder"),
            Self::UnsupportedHost { host } => {
                trf("engine.git_host.unsupported", &[("host", host.clone())])
            }
            Self::MissingProgram { program } => trf(
                "engine.git_host.no_program",
                &[("program", (*program).to_owned())],
            ),
        }
    }
}

/// Remote git operations. The real one is [`crate::git_host::CliGitHost`]; tests use
/// [`FakeGitHost`].
#[async_trait]
pub trait GitHost: Send + Sync {
    async fn push(&self, request: &PushRequest) -> Result<(), String>;
    /// `None` when the run changed nothing in this repository. A pull request already open for
    /// the branch is given back, never doubled.
    async fn create_pr(&self, request: &PrRequest) -> Result<Option<PrInfo>, String>;
    /// The open pull requests of these branches of a repository, with their tests and their
    /// remarks.
    async fn open_pulls(
        &self,
        _repo: &Path,
        _branches: &[String],
    ) -> Result<Vec<PullRequest>, String> {
        Ok(Vec::new())
    }
    /// How a pull request of this repository ended. `None`: it is still open.
    async fn pull_end(&self, _repo: &Path, _number: u64) -> Result<Option<PullEnd>, String> {
        Err("no git host is configured".into())
    }
    /// Why this action is certain to fail in `repo`, known before any agent starts.
    /// `own_branch`: the run will work on a branch of its own.
    fn lacks(&self, _action: RemoteAction, _repo: &Path, _own_branch: bool) -> Option<Lack> {
        None
    }
    /// The same for a repository whose remote is known already (`None`: it has none), without
    /// reading it.
    fn lacks_for(&self, _action: RemoteAction, _remote_url: Option<&str>) -> Option<Lack> {
        None
    }
}

/// Default host: every remote operation fails with a clear message.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnconfiguredGitHost;

#[async_trait]
impl GitHost for UnconfiguredGitHost {
    async fn push(&self, _request: &PushRequest) -> Result<(), String> {
        Err("no git host is configured".into())
    }

    async fn create_pr(&self, _request: &PrRequest) -> Result<Option<PrInfo>, String> {
        Err("no git host is configured".into())
    }
}

/// One call received by the [`FakeGitHost`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitHostCall {
    Push(PushRequest),
    CreatePr(PrRequest),
}

/// Records calls; can be told to fail.
#[derive(Debug, Default)]
pub struct FakeGitHost {
    calls: std::sync::Mutex<Vec<GitHostCall>>,
    fail_push: std::sync::Mutex<u32>,
    pulls: std::sync::Mutex<Vec<PullRequest>>,
    ends: std::sync::Mutex<BTreeMap<u64, PullEnd>>,
}

impl FakeGitHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next `n` pushes fail.
    pub fn fail_next_pushes(&self, n: u32) {
        *lock(&self.fail_push) = n;
    }

    /// What the site says of the open pull requests from now on.
    pub fn set_pulls(&self, pulls: Vec<PullRequest>) {
        *lock(&self.pulls) = pulls;
    }

    /// The site says from now on how this pull request ended.
    pub fn end_pull(&self, number: u64, end: PullEnd) {
        lock(&self.pulls).retain(|p| p.number != number);
        lock(&self.ends).insert(number, end);
    }

    pub fn calls(&self) -> Vec<GitHostCall> {
        lock(&self.calls).clone()
    }
}

#[async_trait]
impl GitHost for FakeGitHost {
    async fn push(&self, request: &PushRequest) -> Result<(), String> {
        lock(&self.calls).push(GitHostCall::Push(request.clone()));
        let failing = {
            let mut remaining = lock(&self.fail_push);
            match remaining.checked_sub(1) {
                Some(n) => {
                    *remaining = n;
                    true
                }
                None => false,
            }
        };
        if failing {
            Err("fake push failure".into())
        } else {
            Ok(())
        }
    }

    async fn create_pr(&self, request: &PrRequest) -> Result<Option<PrInfo>, String> {
        let mut calls = lock(&self.calls);
        calls.push(GitHostCall::CreatePr(request.clone()));
        Ok(Some(PrInfo {
            url: format!("https://example.invalid/pr/{}", calls.len()),
        }))
    }

    async fn open_pulls(
        &self,
        _repo: &Path,
        branches: &[String],
    ) -> Result<Vec<PullRequest>, String> {
        let mut pulls = lock(&self.pulls).clone();
        pulls.retain(|p| branches.contains(&p.branch));
        Ok(pulls)
    }

    async fn pull_end(&self, _repo: &Path, number: u64) -> Result<Option<PullEnd>, String> {
        if lock(&self.pulls).iter().any(|p| p.number == number) {
            return Ok(None);
        }
        let end = lock(&self.ends).get(&number).copied();
        end.map(Some).ok_or_else(|| "fake site failure".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn shell_reports_exit_codes() {
        let dir = tempfile::tempdir().unwrap();
        let ok = run_shell("echo hello", dir.path()).await.unwrap();
        assert!(ok.success());
        assert!(ok.stdout.contains("hello"));
        let ko = run_shell("exit 3", dir.path()).await.unwrap();
        assert_eq!(ko.exit_code, Some(3));
    }
}
