use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex, PoisonError, RwLock};
use std::time::{Duration, Instant};

use crate::error::{GitError, Result};

/// Environment variables that would redirect git away from the `-C` repo.
const SCRUBBED_ENV: &[&str] = &["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_PREFIX"];

/// What moves a branch, or changes where one goes: nothing read before it is trusted after.
const CHANGES: &[&str] = &[
    "branch",
    "commit",
    "fetch",
    "merge",
    "push",
    "update-ref",
    "worktree",
];

/// Small builder around `git -C <repo> ...`.
pub(crate) struct Git {
    cmd: Command,
    repo: PathBuf,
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
            repo: repo.to_owned(),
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

    /// The command of git it runs, after the settings given with `-c`.
    fn name(&self) -> &str {
        let mut args = self.args.iter().filter_map(|arg| arg.to_str());
        loop {
            match args.next() {
                Some("-c") => args.next(),
                Some(name) => return name,
                None => return "",
            };
        }
    }

    /// Once dropped, what is known of the repository is read again. Even after a failure: a
    /// push stopped too late may be there.
    fn forgets(&self) -> Option<Forgets> {
        CHANGES
            .contains(&self.name())
            .then(|| Forgets(self.repo.clone()))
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
        #[cfg(test)]
        started::note(&self);
        let _forgets = self.forgets();
        let _timed = Timed::start(&self);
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
        #[cfg(test)]
        started::note(&self);
        let _forgets = self.forgets();
        let _timed = Timed::start(&self);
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
        self.accept(0)
    }

    /// [`Git::run`], where the exit status `also` is an answer too ("nothing found").
    pub(crate) fn accept(self, also: i32) -> Result<Output> {
        let display = self.display();
        let out = self.output()?;
        if out.status.success() || out.status.code() == Some(also) {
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

type Observer = Arc<dyn Fn(&str, Duration) + Send + Sync>;

static OBSERVER: RwLock<Option<Observer>> = RwLock::new(None);

/// Says that the commands are observed, until it is dropped.
pub struct Observing(Observer);

/// `observer` is told the name of each command of git of this process, and how long it took, as
/// long as what this returns is kept. The last one that came takes the place of the others.
#[must_use = "nothing is observed once this is dropped"]
pub fn observe(observer: impl Fn(&str, Duration) + Send + Sync + 'static) -> Observing {
    let observer: Observer = Arc::new(observer);
    *OBSERVER.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&observer));
    Observing(observer)
}

impl Drop for Observing {
    fn drop(&mut self) {
        let mut now = OBSERVER.write().unwrap_or_else(PoisonError::into_inner);
        now.take_if(|observer| Arc::ptr_eq(observer, &self.0));
    }
}

/// A command that runs, when somebody observes them.
struct Timed(String, Instant, Observer);

impl Timed {
    fn start(git: &Git) -> Option<Self> {
        let observer = OBSERVER.read().unwrap_or_else(PoisonError::into_inner);
        let observer = observer.clone()?;
        Some(Self(git.name().to_owned(), Instant::now(), observer))
    }
}

impl Drop for Timed {
    fn drop(&mut self) {
        (self.2)(&self.0, self.1.elapsed());
    }
}

struct Forgets(PathBuf);

impl Drop for Forgets {
    fn drop(&mut self) {
        crate::place_state::forget(&self.0);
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

/// The programs started, for the tests that count them.
#[cfg(test)]
pub(crate) mod started {
    use super::Git;
    use std::path::{Path, PathBuf};
    use std::sync::{Mutex, PoisonError};

    static ALL: Mutex<Vec<(PathBuf, String)>> = Mutex::new(Vec::new());

    pub(super) fn note(git: &Git) {
        let mut all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
        all.push((git.repo.clone(), git.name().to_owned()));
    }

    /// The commands started in `dir` during `work`, sorted: some run side by side.
    pub(crate) fn during<T>(dir: &Path, work: impl FnOnce() -> T) -> (T, Vec<String>) {
        let here = || {
            let all = ALL.lock().unwrap_or_else(PoisonError::into_inner);
            let here = all.iter().filter(|(at, _)| at == dir);
            here.map(|(_, name)| name.clone()).collect::<Vec<_>>()
        };
        let before = here().len();
        let out = work();
        let mut new = here().split_off(before);
        new.sort();
        (out, new)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The service starts again in the same process: the end of the first one takes nothing from
    /// the second, and nothing is left after both.
    #[test]
    fn git_is_observed_as_long_as_somebody_wants_it() {
        let first = observe(|_, _| {});
        let told = Arc::new(Mutex::new(Vec::new()));
        let heard = Arc::clone(&told);
        let second = observe(move |name, _| heard.lock().unwrap().push(name.to_owned()));
        drop(first);
        let dir = tempfile::tempdir().unwrap();
        Git::new(dir.path()).args(["version"]).output().unwrap();
        assert!(told.lock().unwrap().iter().any(|name| name == "version"));
        drop(second);
        assert!(OBSERVER.read().unwrap().is_none());
    }
}
