//! The account Claude Code is signed in to: whether there is one, and signing in.
//!
//! `claude auth status` prints a JSON object. Only its `loggedIn` field is read: the rest
//! describes the person, and is neither kept nor logged. `claude auth login --claudeai` opens
//! the browser itself, prints the address in case it did not, and may ask to paste a code.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex, watch};
use tokio::time::{Instant, timeout};

use super::{env_is_set, external_auth, is_yes};
use crate::HarnessError;

/// `claude auth status` normally answers within a second.
const STATUS_TIMEOUT: Duration = Duration::from_secs(8);
/// How long an answer is good for: the sign-in rarely changes.
const STATUS_TTL: Duration = Duration::from_secs(5 * 60);
/// What a command gets to exit by itself, as it may be writing the sign-in.
const GRACE: Duration = Duration::from_secs(5);

/// The sites a sign-in address may lead to: it is opened in the browser of the person.
const SIGN_IN_SITES: &[&str] = &[
    "https://claude.ai/",
    "https://claude.com/",
    "https://platform.claude.com/",
    "https://console.anthropic.com/",
];

/// The Claude Code account of this machine.
#[derive(Debug, Default)]
pub struct ClaudeAccount {
    /// Absent: `claude`, looked up on the `PATH`.
    binary: Option<PathBuf>,
    /// Added to the environment of the commands.
    env: Vec<(String, String)>,
    status: Mutex<Option<(Instant, Option<bool>)>>,
}

impl ClaudeAccount {
    /// The one everybody shares, so that the status is asked once.
    pub fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Arc<ClaudeAccount>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(Arc::default))
    }

    /// The account of another program (tests).
    pub fn with_binary(binary: impl Into<PathBuf>, env: Vec<(String, String)>) -> Self {
        Self {
            binary: Some(binary.into()),
            env,
            status: Mutex::default(),
        }
    }

    fn var_is_set(&self, name: &str) -> bool {
        match self.env.iter().find(|(n, _)| n == name) {
            Some((_, value)) => is_yes(value),
            None => env_is_set(name),
        }
    }

    /// How Claude is authenticated when it is not by the claude.ai sign-in.
    pub fn external(&self) -> Option<&'static str> {
        external_auth(|name| self.var_is_set(name))
    }

    fn command(&self) -> Option<SpawnSpec> {
        let program = match &self.binary {
            Some(binary) => binary.clone(),
            None => find_program("claude")?,
        };
        let mut spec = SpawnSpec::new(program);
        for (name, value) in &self.env {
            spec = spec.env(name, value);
        }
        Some(spec)
    }

    /// Whether Claude is signed in. `None`: cannot tell. Asked again after a few minutes, or
    /// after [`ClaudeAccount::forget`].
    pub async fn signed_in(&self) -> Option<bool> {
        if self.external().is_some() {
            return Some(true);
        }
        // Held during the command: callers that come together share one answer.
        let mut known = self.status.lock().await;
        if let Some((at, answer)) = *known
            && at.elapsed() < STATUS_TTL
        {
            return answer;
        }
        let answer = match self.ask_status().await {
            Some(signed_in) => Some(signed_in),
            None => self.credentials_exist(),
        };
        *known = Some((Instant::now(), answer));
        answer
    }

    /// The next [`ClaudeAccount::signed_in`] asks again.
    pub async fn forget(&self) {
        *self.status.lock().await = None;
    }

    async fn ask_status(&self) -> Option<bool> {
        let spec = self.command()?.args(["auth", "status"]);
        let mut child = SupervisedChild::spawn(&spec).ok()?;
        drop(child.stdin.take());
        let mut stdout = child.stdout.take()?;
        let mut out = String::new();
        let read = timeout(STATUS_TIMEOUT, stdout.read_to_string(&mut out)).await;
        child.stop_gently(None, b"", GRACE).await;
        read.ok()?.ok()?;
        let answer: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
        answer.get("loggedIn")?.as_bool()
    }

    /// Claude Code keeps its login in `~/.claude/.credentials.json` (Windows, Linux) or in
    /// the macOS keychain.
    fn credentials(&self) -> Option<PathBuf> {
        let dir = match self.env.iter().find(|(n, _)| n == "CLAUDE_CONFIG_DIR") {
            Some((_, dir)) => PathBuf::from(dir),
            None => match std::env::var_os("CLAUDE_CONFIG_DIR") {
                Some(dir) => PathBuf::from(dir),
                None => home_dir()?.join(".claude"),
            },
        };
        Some(dir.join(".credentials.json"))
    }

    fn credentials_exist(&self) -> Option<bool> {
        if self.credentials()?.is_file() {
            return Some(true);
        }
        if cfg!(target_os = "macos") {
            None
        } else {
            Some(false)
        }
    }

    /// Whether the stored sign-in was written after `since`. Its content is never read.
    pub fn renewed_since(&self, since: SystemTime) -> bool {
        self.credentials()
            .and_then(|path| path.metadata().ok())
            .and_then(|meta| meta.modified().ok())
            .is_some_and(|written| written > since)
    }

    /// Starts `claude auth login --claudeai`.
    pub fn start_sign_in(&self) -> Result<SignIn, HarnessError> {
        let spec = self
            .command()
            .ok_or_else(|| HarnessError::Spawn("claude: not found".into()))?
            .args(["auth", "login", "--claudeai"]);
        let mut child =
            SupervisedChild::spawn(&spec).map_err(|e| HarnessError::Spawn(e.to_string()))?;
        let (progress, updates) = watch::channel(SignInProgress::default());
        let progress = Arc::new(progress);
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(follow(stdout, Arc::clone(&progress)));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(follow(stderr, progress));
        }
        Ok(SignIn {
            stdin: child.stdin.take(),
            child,
            updates,
        })
    }
}

/// The home folder of the person.
pub(crate) fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .filter(|p| p.as_path() != Path::new(""))
}

/// Where a sign-in is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignInProgress {
    /// The address to open when the browser did not.
    pub url: Option<String>,
    /// The CLI waits for a code to be pasted.
    pub needs_code: bool,
}

/// A running `claude auth login`.
#[derive(Debug)]
pub struct SignIn {
    child: SupervisedChild,
    stdin: Option<ChildStdin>,
    updates: watch::Receiver<SignInProgress>,
}

impl SignIn {
    pub fn updates(&self) -> watch::Receiver<SignInProgress> {
        self.updates.clone()
    }

    /// Gives the CLI the code the site showed.
    pub async fn submit_code(&mut self, code: &str) -> Result<(), HarnessError> {
        let stdin = self.stdin.as_mut().ok_or(HarnessError::Closed)?;
        stdin
            .write_all(format!("{code}\n").as_bytes())
            .await
            .map_err(|_| HarnessError::Closed)?;
        stdin.flush().await.map_err(|_| HarnessError::Closed)
    }

    /// Waits for the end of the command: whether it succeeded.
    pub async fn wait(&mut self) -> bool {
        self.child.wait().await.is_ok_and(|status| status.success())
    }

    /// Gives up.
    pub async fn cancel(&mut self) {
        let stdin = self.stdin.take();
        self.child.stop_gently(stdin, b"", GRACE).await;
    }
}

/// Reads what the CLI prints. Prompts have no line end, so chunks are read, not lines.
async fn follow(mut output: impl AsyncRead + Unpin, progress: Arc<watch::Sender<SignInProgress>>) {
    let mut text = String::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = output.read(&mut chunk).await
        && n > 0
    {
        text.push_str(&String::from_utf8_lossy(&chunk[..n]));
        let url = sign_in_url(&text);
        let needs_code = text.to_ascii_lowercase().contains("paste code");
        progress.send_if_modified(|p| {
            let before = p.clone();
            if url.is_some() {
                p.url.clone_from(&url);
            }
            p.needs_code |= needs_code;
            *p != before
        });
    }
}

/// The sign-in address in `text`, once it is complete (something follows it).
fn sign_in_url(text: &str) -> Option<String> {
    let ends = |c: char| c.is_whitespace() || c.is_control();
    text.match_indices("https://").find_map(|(start, _)| {
        let rest = &text[start..];
        let url = &rest[..rest.find(ends)?];
        (url.contains("oauth/authorize") && SIGN_IN_SITES.iter().any(|s| url.starts_with(s)))
            .then(|| url.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_addresses_of_the_site_are_shown() {
        let url = "https://claude.com/cai/oauth/authorize?code=true&state=x";
        assert_eq!(sign_in_url(&format!("visit: {url}")), None);
        assert_eq!(
            sign_in_url(&format!("docs https://a.b/ visit: {url}\n")).as_deref(),
            Some(url)
        );
        assert_eq!(
            sign_in_url(&format!("visit: {url}\u{1b}[0m")).as_deref(),
            Some(url)
        );
        assert_eq!(
            sign_in_url("https://claude.ai.evil.com/oauth/authorize \n"),
            None
        );
    }
}
