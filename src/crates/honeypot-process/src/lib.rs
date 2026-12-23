//! Supervised child processes (spec §14, "Zéro processus orphelin").
//!
//! [`SupervisedChild`] spawns a program so that its **whole process tree** dies with
//! HoneyPot, even if HoneyPot crashes:
//!
//! - **Windows**: the child is attached to a Job Object created with
//!   `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. When the last handle to the job closes (our
//!   [`Drop`], or the OS closing handles when HoneyPot is killed), Windows terminates every
//!   process of the job. The child is also created with `CREATE_NO_WINDOW`.
//!
//!   *Race and choice*: the child is assigned to the job right after `spawn`, not created
//!   suspended. `std`/`tokio` do not expose the primary thread handle, so resuming a
//!   suspended child would need a toolhelp snapshot walk, which is more fragile than the
//!   race it prevents. The window is the few microseconds between `CreateProcess` and
//!   `AssignProcessToJobObject`; a grandchild spawned inside that window would escape the
//!   job. Real harnesses (node, python...) take milliseconds to start and spawn their own
//!   children, so this is accepted and documented. Nested jobs require Windows 8+.
//! - **Unix**: the child becomes the leader of a new process group (`process_group(0)`),
//!   and stop/drop sends `SIGKILL` to the whole group. A grandchild that calls `setsid`
//!   itself escapes (a limit of process groups).

use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::{ExitStatus, Stdio};

use tokio::process::{Child, ChildStderr, ChildStdin, ChildStdout, Command};

mod gentle;
#[cfg(windows)]
mod job;

pub use gentle::{stop_in_background, wait_stopped};

#[derive(Debug, thiserror::Error)]
pub enum ProcessError {
    #[error("cannot spawn `{program}`: {source}")]
    Spawn {
        program: String,
        #[source]
        source: std::io::Error,
    },
    #[error("cannot supervise the process tree: {0}")]
    Supervise(String),
}

/// Description of the process to launch. All three standard streams are piped.
#[derive(Debug, Clone, Default)]
pub struct SpawnSpec {
    pub program: OsString,
    pub args: Vec<OsString>,
    pub cwd: Option<PathBuf>,
    /// Extra environment variables (added to the inherited environment).
    pub env: Vec<(OsString, OsString)>,
}

impl SpawnSpec {
    pub fn new(program: impl Into<OsString>) -> Self {
        Self {
            program: program.into(),
            ..Self::default()
        }
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn cwd(mut self, cwd: impl Into<PathBuf>) -> Self {
        self.cwd = Some(cwd.into());
        self
    }

    pub fn env(mut self, key: impl Into<OsString>, value: impl Into<OsString>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }
}

/// A child process whose whole tree is killed on [`kill_tree`](Self::kill_tree) or drop.
#[derive(Debug)]
pub struct SupervisedChild {
    child: Child,
    pub stdin: Option<ChildStdin>,
    pub stdout: Option<ChildStdout>,
    pub stderr: Option<ChildStderr>,
    #[cfg(windows)]
    job: job::JobObject,
}

impl SupervisedChild {
    /// Spawns the process with piped stdin/stdout/stderr.
    pub fn spawn(spec: &SpawnSpec) -> Result<Self, ProcessError> {
        let mut cmd = Command::new(runnable(&spec.program));
        cmd.args(&spec.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            // Also kills the direct child if we are dropped; the tree kill is in `Drop`.
            .kill_on_drop(true);
        if let Some(cwd) = &spec.cwd {
            cmd.current_dir(cwd);
        }
        for (k, v) in &spec.env {
            cmd.env(k, v);
        }
        #[cfg(unix)]
        cmd.process_group(0);
        #[cfg(windows)]
        cmd.creation_flags(job::CREATE_NO_WINDOW);

        let mut child = cmd.spawn().map_err(|source| ProcessError::Spawn {
            program: spec.program.to_string_lossy().into_owned(),
            source,
        })?;

        #[cfg(windows)]
        let job = match job::JobObject::new().and_then(|j| j.assign(&child).map(|()| j)) {
            Ok(job) => job,
            Err(e) => {
                let _ = child.start_kill();
                return Err(ProcessError::Supervise(e));
            }
        };

        let stdin = child.stdin.take();
        let stdout = child.stdout.take();
        let stderr = child.stderr.take();
        Ok(Self {
            child,
            stdin,
            stdout,
            stderr,
            #[cfg(windows)]
            job,
        })
    }

    /// OS process id, while the child has not been reaped.
    pub fn id(&self) -> Option<u32> {
        self.child.id()
    }

    /// Kills the child and all its descendants. Idempotent.
    pub fn kill_tree(&mut self) {
        #[cfg(windows)]
        self.job.terminate();
        #[cfg(unix)]
        if let Some(pid) = self.child.id() {
            unix_kill_group(pid);
        }
        let _ = self.child.start_kill();
    }

    /// Waits for the direct child to exit (does not kill anything).
    pub async fn wait(&mut self) -> std::io::Result<ExitStatus> {
        self.child.wait().await
    }

    /// Non-blocking exit check.
    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }
}

impl Drop for SupervisedChild {
    fn drop(&mut self) {
        // On Windows, dropping `job` closes the handle, which kills the tree too.
        self.kill_tree();
    }
}

/// What to start for a command name. Windows only looks for an `.exe`, and npm installs its
/// programs as `.cmd` files.
fn runnable(program: &OsStr) -> OsString {
    let found = program
        .to_str()
        .filter(|_| cfg!(windows))
        .and_then(find_program);
    found.map_or_else(|| program.to_owned(), PathBuf::into_os_string)
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn unix_kill_group(pid: u32) {
    // SAFETY: plain syscall; `pid` is the leader of the group we created with setpgid.
    let rc = unsafe { libc::kill(-(pid as libc::pid_t), libc::SIGKILL) };
    if rc != 0 {
        tracing::debug!(pid, "killpg failed (group probably already gone)");
    }
}

/// Finds a program on the `PATH`, like a shell would: on Windows, the extensions of
/// `PATHEXT` are tried (`claude` → `claude.cmd`). A path with a separator is only checked,
/// not searched.
pub fn find_program(program: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    find_program_in(program, std::env::split_paths(&path))
}

/// [`find_program`] in the given folders.
pub fn find_program_in(program: &str, dirs: impl IntoIterator<Item = PathBuf>) -> Option<PathBuf> {
    let direct = std::path::Path::new(program);
    if direct.components().count() > 1 {
        return candidates(direct).into_iter().find(|p| p.is_file());
    }
    dirs.into_iter()
        .flat_map(|dir| candidates(&dir.join(program)))
        .find(|p| p.is_file())
}

/// The files a command name can be.
fn candidates(base: &std::path::Path) -> Vec<PathBuf> {
    if !cfg!(windows) || base.extension().is_some() {
        return vec![base.to_path_buf()];
    }
    // A file without an extension is not runnable on Windows.
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
    exts.split(';')
        .filter(|e| !e.is_empty())
        .map(|ext| {
            let mut name = base.as_os_str().to_owned();
            name.push(ext.to_ascii_lowercase());
            PathBuf::from(name)
        })
        .collect()
}

#[cfg(test)]
mod find_tests {
    use super::*;

    #[test]
    fn finds_a_program_in_the_given_folders() {
        let dir = tempfile::tempdir().unwrap();
        let name = if cfg!(windows) { "tool.cmd" } else { "tool" };
        std::fs::write(dir.path().join(name), "").unwrap();
        let folders = [PathBuf::from("/nope"), dir.path().to_path_buf()];
        assert_eq!(
            find_program_in("tool", folders),
            Some(dir.path().join(name))
        );
        assert_eq!(find_program_in("other", [dir.path().to_path_buf()]), None);
    }

    /// `tool`, installed by npm as `tool.cmd`.
    #[cfg(windows)]
    #[tokio::test]
    async fn a_command_file_starts_by_its_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("tool.cmd"), "@exit /b 7").unwrap();
        let name = dir.path().join("tool");
        let mut child = SupervisedChild::spawn(&SpawnSpec::new(name)).unwrap();
        assert_eq!(child.wait().await.unwrap().code(), Some(7));
    }
}
