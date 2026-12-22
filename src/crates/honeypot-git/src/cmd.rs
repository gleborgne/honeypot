use std::ffi::{OsStr, OsString};
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use crate::error::{GitError, Result};

/// Environment variables that would redirect git away from the `-C` repo.
const SCRUBBED_ENV: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"];

/// Small builder around `git -C <repo> ...`.
pub(crate) struct Git {
    cmd: Command,
    args: Vec<OsString>,
    stdin: Option<Vec<u8>>,
}

impl Git {
    pub(crate) fn new(repo: &Path) -> Self {
        let mut cmd = Command::new("git");
        for var in SCRUBBED_ENV {
            cmd.env_remove(var);
        }
        cmd.arg("-C").arg(repo);
        // Raw UTF-8 paths in output, no pager, no prompts.
        cmd.args(["-c", "core.quotepath=off"]);
        // Worktrees live deep under the data folder (…/tasks/<task>/worktrees/<name>/<repo>/…):
        // without this, Windows' 260-character limit makes `git worktree add` fail with
        // "Filename too long" on ordinary repositories. Ignored on other platforms.
        cmd.args(["-c", "core.longpaths=true"]);
        cmd.env("GIT_TERMINAL_PROMPT", "0");
        cmd.env("GIT_PAGER", "cat");
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        Self {
            cmd,
            args: Vec::new(),
            stdin: None,
        }
    }

    pub(crate) fn arg(mut self, a: impl AsRef<OsStr>) -> Self {
        self.cmd.arg(a.as_ref());
        self.args.push(a.as_ref().to_os_string());
        self
    }

    pub(crate) fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<OsStr>,
    {
        for a in args {
            self = self.arg(a);
        }
        self
    }

    pub(crate) fn env(mut self, k: &str, v: impl AsRef<OsStr>) -> Self {
        self.cmd.env(k, v);
        self
    }

    pub(crate) fn input(mut self, data: Vec<u8>) -> Self {
        self.stdin = Some(data);
        self
    }

    fn display(&self) -> String {
        self.args
            .iter()
            .map(|a| a.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Runs the command and returns its output whatever the exit status.
    pub(crate) fn output(mut self) -> Result<Output> {
        self.cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(if self.stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            });
        let mut child = self.cmd.spawn().map_err(GitError::GitNotFound)?;
        if let Some(data) = self.stdin.take()
            && let Some(mut stdin) = child.stdin.take()
        {
            // A broken pipe means git exited early; its status explains why.
            let _ = stdin.write_all(&data);
        }
        Ok(child.wait_with_output()?)
    }

    /// Runs the command and fails on a non-zero exit status.
    pub(crate) fn run(self) -> Result<Output> {
        let display = self.display();
        let out = self.output()?;
        if out.status.success() {
            Ok(out)
        } else {
            Err(GitError::CommandFailed {
                args: display,
                code: out.status.code(),
                stderr: String::from_utf8_lossy(&out.stderr).trim().to_string(),
            })
        }
    }

    /// Runs the command and returns trimmed stdout.
    pub(crate) fn text(self) -> Result<String> {
        let out = self.run()?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }
}
