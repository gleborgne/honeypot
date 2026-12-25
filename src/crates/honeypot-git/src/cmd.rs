use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::error::{GitError, Result};

/// Environment variables that would redirect git away from the `-C` repo.
const SCRUBBED_ENV: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"];

/// Small builder around `git -C <repo> ...`.
pub(crate) struct Git {
    cmd: Command,
    args: Vec<OsString>,
    stdin: Option<Vec<u8>>,
    limit: Option<Duration>,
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
            limit: None,
        }
    }

    pub(crate) fn limited(mut self, limit: Option<Duration>) -> Self {
        self.limit = limit;
        self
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
        if let Some(limit) = self.limit {
            return self.output_within(limit)?.ok_or(GitError::TimedOut(limit));
        }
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

    /// Like [`Git::output`], but the command and everything it started (hooks, transports,
    /// credential helpers) are killed after `limit`: `None` then. A process a hook leaves
    /// behind, still holding the output, does not keep the caller waiting either.
    pub(crate) fn output_within(mut self, limit: Duration) -> Result<Option<Output>> {
        self.cmd
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .stdin(Stdio::piped());
        // Its own group: the whole tree is reached through it.
        #[cfg(unix)]
        std::os::unix::process::CommandExt::process_group(&mut self.cmd, 0);
        let mut child = self.cmd.spawn().map_err(GitError::GitNotFound)?;
        let input = self.stdin.take().unwrap_or_default();
        if let Some(mut stdin) = child.stdin.take() {
            std::thread::spawn(move || {
                let _ = stdin.write_all(&input);
            });
        }
        let stdout = Collected::from(child.stdout.take());
        let stderr = Collected::from(child.stderr.take());
        let end = Instant::now() + limit;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if Instant::now() >= end {
                kill_tree(child.id());
                let _ = child.kill();
                child.wait()?;
                return Ok(None);
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        Ok(Some(Output {
            status,
            stdout: stdout.take(),
            stderr: stderr.take(),
        }))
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

/// How long the end of an output is awaited once the command is over.
const LAST_OUTPUT: Duration = Duration::from_secs(2);

/// An output read by its own thread.
struct Collected {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: std::thread::JoinHandle<()>,
}

impl Collected {
    fn from(source: Option<impl Read + Send + 'static>) -> Self {
        let bytes = Arc::new(Mutex::new(Vec::new()));
        let shared = Arc::clone(&bytes);
        let reader = std::thread::spawn(move || {
            let Some(mut source) = source else { return };
            let mut chunk = [0; 8192];
            while let Ok(n @ 1..) = source.read(&mut chunk) {
                shared
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .extend_from_slice(&chunk[..n]);
            }
        });
        Self { bytes, reader }
    }

    fn take(self) -> Vec<u8> {
        let end = Instant::now() + LAST_OUTPUT;
        while !self.reader.is_finished() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        std::mem::take(&mut *self.bytes.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// Kills a process we started, with its descendants.
fn kill_tree(pid: u32) {
    #[cfg(windows)]
    let mut kill = {
        use std::os::windows::process::CommandExt;
        let mut kill = Command::new("taskkill");
        kill.args(["/T", "/F", "/PID", &pid.to_string()]);
        kill.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        kill
    };
    #[cfg(not(windows))]
    let mut kill = {
        let mut kill = Command::new("kill");
        kill.args(["-KILL", "--", &format!("-{pid}")]);
        kill
    };
    let _ = kill
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}
