//! Deterministic actions of the engine (spec §7, step type `action`):
//! shell commands (`run_command`, `run_check`, `command` exit conditions) and the
//! git host operations (`git_push`, `create_pr`) behind the [`GitHost`] trait.

use std::path::{Path, PathBuf};
use std::process::Stdio;

use async_trait::async_trait;
use honeypot_core::ExecutionId;
use serde::{Deserialize, Serialize};

use crate::error::EngineError;
use crate::sync::lock;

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

/// Runs a repository check under the per-repository check lock: one build/test at a time
/// per working directory (they share a target folder). Used by the `run_check` tool and
/// the `run_checks` action.
pub async fn run_locked_check(
    locks: &crate::scheduler::CheckLocks<PathBuf>,
    workdir: &Path,
    command: &str,
) -> Result<CommandOutput, EngineError> {
    let _guard = locks.lock(workdir.to_path_buf()).await;
    run_shell(command, workdir).await
}

fn shell(command: &str) -> (String, Vec<String>) {
    if cfg!(windows) {
        ("cmd".into(), vec!["/C".into(), command.into()])
    } else {
        ("sh".into(), vec!["-c".into(), command.into()])
    }
}

/// Runs `command` through the platform shell in `dir`.
pub async fn run_shell(command: &str, dir: &Path) -> Result<CommandOutput, EngineError> {
    let (program, args) = shell(command);
    let output = tokio::process::Command::new(&program)
        .args(&args)
        .current_dir(dir)
        .envs(crate::git_env::platform_git_config())
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .map_err(|e| EngineError::io(dir, e))?;
    Ok(CommandOutput {
        exit_code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

/// Blocking variant, for the workspace preparation.
pub(crate) fn run_shell_blocking(command: &str, dir: &Path) -> Result<CommandOutput, EngineError> {
    let (program, args) = shell(command);
    let output = std::process::Command::new(&program)
        .args(&args)
        .current_dir(dir)
        .envs(crate::git_env::platform_git_config())
        .stdin(Stdio::null())
        .output()
        .map_err(|e| EngineError::io(dir, e))?;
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

/// Remote git operations. The real implementation (git CLI + GitHub / Azure DevOps)
/// lives outside the engine; tests use [`FakeGitHost`].
#[async_trait]
pub trait GitHost: Send + Sync {
    async fn push(&self, request: &PushRequest) -> Result<(), String>;
    async fn create_pr(&self, request: &PrRequest) -> Result<PrInfo, String>;
}

/// Default host: every remote operation fails with a clear message.
#[derive(Debug, Default, Clone, Copy)]
pub struct UnconfiguredGitHost;

#[async_trait]
impl GitHost for UnconfiguredGitHost {
    async fn push(&self, _request: &PushRequest) -> Result<(), String> {
        Err("no git host is configured".into())
    }

    async fn create_pr(&self, _request: &PrRequest) -> Result<PrInfo, String> {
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
}

impl FakeGitHost {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next `n` pushes fail.
    pub fn fail_next_pushes(&self, n: u32) {
        *lock(&self.fail_push) = n;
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

    async fn create_pr(&self, request: &PrRequest) -> Result<PrInfo, String> {
        let mut calls = lock(&self.calls);
        calls.push(GitHostCall::CreatePr(request.clone()));
        Ok(PrInfo {
            url: format!("https://example.invalid/pr/{}", calls.len()),
        })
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
