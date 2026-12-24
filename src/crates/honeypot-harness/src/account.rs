//! The account a harness is signed in to: whether there is one, signing in and signing out, all
//! through the commands of the harness itself. The sign-in files are never read.
//!
//! `claude auth status` prints a JSON object. Only its `loggedIn` field is read: the rest
//! describes the person, and is neither kept nor logged. `codex login status` says it with its
//! exit code. `claude auth login --claudeai` and `codex login` open the browser themselves and
//! print the address in case they did not; Claude may ask to paste a code.
//!
//! Both keep everything about an account in one folder that a variable of the environment
//! names: that is how one machine holds several accounts ([`HarnessAccount::in_folder`]).

mod carry;

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, SystemTime};

use honeypot_core::HarnessKind;
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::{Mutex, watch};
use tokio::time::{Instant, timeout};

use crate::HarnessError;
use crate::claude::{env_is_set, external_auth, is_yes};
pub use carry::carry;

/// The status commands normally answer within a second.
const STATUS_TIMEOUT: Duration = Duration::from_secs(8);
/// A sign-out may tell the server.
const SIGN_OUT_TIMEOUT: Duration = Duration::from_secs(20);
/// How long an answer is good for: the sign-in rarely changes.
const STATUS_TTL: Duration = Duration::from_secs(5 * 60);
/// What a command gets to exit by itself, as it may be writing the sign-in.
const GRACE: Duration = Duration::from_secs(5);

/// The commands and the files of one harness.
#[derive(Debug, PartialEq, Eq)]
struct Program {
    name: &'static str,
    /// The variable that names the folder of the account.
    folder_var: &'static str,
    /// The same folder in the home folder, without the variable.
    folder: &'static str,
    /// The file of the sign-in, in that folder.
    file: &'static str,
    status: &'static [&'static str],
    sign_in: &'static [&'static str],
    sign_out: &'static [&'static str],
    /// The sites a sign-in address may lead to: it is opened in the browser of the person.
    sites: &'static [&'static str],
}

const CLAUDE: Program = Program {
    name: "claude",
    folder_var: "CLAUDE_CONFIG_DIR",
    folder: ".claude",
    file: ".credentials.json",
    status: &["auth", "status"],
    sign_in: &["auth", "login", "--claudeai"],
    sign_out: &["auth", "logout"],
    sites: &[
        "https://claude.ai/",
        "https://claude.com/",
        "https://platform.claude.com/",
        "https://console.anthropic.com/",
    ],
};

const CODEX: Program = Program {
    name: "codex",
    folder_var: "CODEX_HOME",
    folder: ".codex",
    file: "auth.json",
    status: &["login", "status"],
    sign_in: &["login"],
    sign_out: &["logout"],
    sites: &["https://auth.openai.com/"],
};

fn program_of(harness: HarnessKind) -> Option<&'static Program> {
    match harness {
        HarnessKind::Claude => Some(&CLAUDE),
        HarnessKind::Codex => Some(&CODEX),
        // Antigravity keeps one sign-in for the whole machine; OpenCode, Pi and the ACP agents
        // hold several providers in one configuration.
        _ => None,
    }
}

/// One account of a harness on this machine.
#[derive(Debug)]
pub struct HarnessAccount {
    program: &'static Program,
    harness: HarnessKind,
    /// Absent: the program, looked up on the `PATH`.
    binary: Option<PathBuf>,
    /// Added to the environment of the commands.
    env: Vec<(String, String)>,
    status: Mutex<Option<(Instant, Option<bool>)>>,
}

impl HarnessAccount {
    /// The sign-in of the machine: the one the person uses in a terminal. `None`: HoneyPot
    /// cannot sign in to this harness, nor keep several accounts of it.
    pub fn of_machine(harness: HarnessKind) -> Option<Self> {
        Some(Self {
            program: program_of(harness)?,
            harness,
            binary: None,
            env: Vec::new(),
            status: Mutex::default(),
        })
    }

    /// The Claude Code account of the machine that everybody shares, so that the status is
    /// asked once.
    pub fn claude() -> Arc<Self> {
        static SHARED: OnceLock<Arc<HarnessAccount>> = OnceLock::new();
        Arc::clone(SHARED.get_or_init(|| {
            Arc::new(HarnessAccount {
                program: &CLAUDE,
                harness: HarnessKind::Claude,
                binary: None,
                env: Vec::new(),
                status: Mutex::default(),
            })
        }))
    }

    /// The same account with another program (tests).
    #[must_use]
    pub fn with_binary(mut self, binary: impl Into<PathBuf>, env: Vec<(String, String)>) -> Self {
        self.binary = Some(binary.into());
        self.env = env;
        self
    }

    /// Another account of the same harness, whose files are all in `folder`.
    #[must_use]
    pub fn in_folder(&self, folder: &Path) -> Self {
        let mut env = self.env.clone();
        env.retain(|(name, _)| name != self.program.folder_var);
        env.push((
            self.program.folder_var.to_owned(),
            folder.to_string_lossy().into_owned(),
        ));
        Self {
            program: self.program,
            harness: self.harness,
            binary: self.binary.clone(),
            env,
            status: Mutex::default(),
        }
    }

    pub fn harness(&self) -> HarnessKind {
        self.harness
    }

    /// What an agent needs in its environment to work under the account whose files are in
    /// `folder`.
    pub fn folder_env(&self, folder: &Path) -> (String, String) {
        (
            self.program.folder_var.to_owned(),
            folder.to_string_lossy().into_owned(),
        )
    }

    fn var_is_set(&self, name: &str) -> bool {
        match self.env.iter().find(|(n, _)| n == name) {
            Some((_, value)) => is_yes(value),
            None => env_is_set(name),
        }
    }

    /// How the harness is authenticated when it is not by its sign-in: a variable of the
    /// environment, which counts for every account.
    pub fn external(&self) -> Option<&'static str> {
        if self.harness == HarnessKind::Codex {
            return self.var_is_set("CODEX_API_KEY").then_some("api_key");
        }
        external_auth(|name| self.var_is_set(name))
    }

    fn command(&self) -> Option<SpawnSpec> {
        let program = match &self.binary {
            Some(binary) => binary.clone(),
            None => find_program(self.program.name)?,
        };
        let mut spec = SpawnSpec::new(program);
        for (name, value) in &self.env {
            spec = spec.env(name, value);
        }
        Some(spec)
    }

    /// Whether somebody is signed in. `None`: cannot tell. Asked again after a few minutes, or
    /// after [`HarnessAccount::forget`].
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

    /// The next [`HarnessAccount::signed_in`] asks again.
    pub async fn forget(&self) {
        *self.status.lock().await = None;
    }

    async fn ask_status(&self) -> Option<bool> {
        let spec = self.command()?.args(self.program.status);
        let mut child = SupervisedChild::spawn(&spec).ok()?;
        drop(child.stdin.take());
        let mut stdout = child.stdout.take()?;
        let mut out = String::new();
        let read = async {
            stdout.read_to_string(&mut out).await.ok()?;
            child.wait().await.ok()
        };
        let ended = timeout(STATUS_TIMEOUT, read).await;
        child.stop_gently(None, b"", GRACE).await;
        let status = ended.ok()??;
        if self.harness == HarnessKind::Codex {
            return Some(status.success());
        }
        let answer: serde_json::Value = serde_json::from_str(out.trim()).ok()?;
        answer.get("loggedIn")?.as_bool()
    }

    /// Where the harness keeps everything about this account.
    pub fn folder(&self) -> Option<PathBuf> {
        let var = self.program.folder_var;
        match self.env.iter().find(|(n, _)| n == var) {
            Some((_, dir)) => Some(PathBuf::from(dir)),
            None => match std::env::var_os(var).filter(|v| !v.is_empty()) {
                Some(dir) => Some(PathBuf::from(dir)),
                None => Some(home_dir()?.join(self.program.folder)),
            },
        }
    }

    /// The file of the sign-in, or none where the system keeps it (macOS keychain).
    fn credentials(&self) -> Option<PathBuf> {
        Some(self.folder()?.join(self.program.file))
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

    /// Starts the sign-in command of the harness, which opens the browser itself.
    pub fn start_sign_in(&self) -> Result<SignIn, HarnessError> {
        let spec = self
            .command()
            .ok_or_else(|| HarnessError::Spawn(format!("{}: not found", self.program.name)))?
            .args(self.program.sign_in);
        let mut child =
            SupervisedChild::spawn(&spec).map_err(|e| HarnessError::Spawn(e.to_string()))?;
        let (progress, updates) = watch::channel(SignInProgress::default());
        let progress = Arc::new(progress);
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(follow(stdout, self.program.sites, Arc::clone(&progress)));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(follow(stderr, self.program.sites, progress));
        }
        Ok(SignIn {
            stdin: child.stdin.take(),
            child,
            updates,
        })
    }

    /// Signs out of this account only, with the command of the harness.
    pub async fn sign_out(&self) -> Result<(), HarnessError> {
        let name = self.program.name;
        let spec = self
            .command()
            .ok_or_else(|| HarnessError::Spawn(format!("{name}: not found")))?
            .args(self.program.sign_out);
        let mut child =
            SupervisedChild::spawn(&spec).map_err(|e| HarnessError::Spawn(e.to_string()))?;
        drop(child.stdin.take());
        // Its output may name the person: it is read to let the command end, and dropped.
        let stdout =
            (child.stdout.take()).map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>);
        let stderr =
            (child.stderr.take()).map(|o| Box::new(o) as Box<dyn AsyncRead + Unpin + Send>);
        for mut output in [stdout, stderr].into_iter().flatten() {
            tokio::spawn(async move {
                let _ = tokio::io::copy(&mut output, &mut tokio::io::sink()).await;
            });
        }
        let ended = timeout(SIGN_OUT_TIMEOUT, child.wait()).await;
        child.stop_gently(None, b"", GRACE).await;
        self.forget().await;
        match ended {
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(status)) => Err(HarnessError::Spawn(format!("{name}: {status}"))),
            Ok(Err(e)) => Err(e.into()),
            Err(_) => Err(HarnessError::Spawn(format!("{name}: no end"))),
        }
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

/// A running sign-in command.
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
async fn follow(
    mut output: impl AsyncRead + Unpin,
    sites: &'static [&'static str],
    progress: Arc<watch::Sender<SignInProgress>>,
) {
    let mut text = String::new();
    let mut chunk = [0u8; 4096];
    while let Ok(n) = output.read(&mut chunk).await
        && n > 0
    {
        text.push_str(&String::from_utf8_lossy(&chunk[..n]));
        let url = sign_in_url(&text, sites);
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
fn sign_in_url(text: &str, sites: &[&str]) -> Option<String> {
    let ends = |c: char| c.is_whitespace() || c.is_control();
    text.match_indices("https://").find_map(|(start, _)| {
        let rest = &text[start..];
        let url = &rest[..rest.find(ends)?];
        (url.contains("oauth/authorize") && sites.iter().any(|s| url.starts_with(s)))
            .then(|| url.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_complete_addresses_of_the_site_are_shown() {
        let sign_in_url = |text: &str| super::sign_in_url(text, CLAUDE.sites);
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
        let openai = "https://auth.openai.com/oauth/authorize?x=1";
        let text = format!("navigate to:\n\n{openai}\n");
        assert_eq!(sign_in_url(&text), None);
        assert_eq!(
            super::sign_in_url(&text, CODEX.sites).as_deref(),
            Some(openai)
        );
    }

    #[test]
    fn another_account_has_its_own_folder() {
        let machine = HarnessAccount::of_machine(HarnessKind::Codex).unwrap();
        let folder = Path::new("accounts").join("codex");
        let other = machine.in_folder(&folder);
        assert_eq!(other.folder(), Some(folder.clone()));
        assert_eq!(other.credentials(), Some(folder.join("auth.json")));
        assert_ne!(machine.folder(), other.folder());
        let (name, value) = machine.folder_env(&folder);
        assert_eq!((name.as_str(), Path::new(&value)), ("CODEX_HOME", &*folder));
        // Again: the last folder wins.
        let third = other.in_folder(Path::new("third"));
        assert_eq!(third.folder(), Some(PathBuf::from("third")));
    }

    #[test]
    fn only_claude_and_codex_hold_several_accounts() {
        assert!(HarnessAccount::of_machine(HarnessKind::Claude).is_some());
        assert!(HarnessAccount::of_machine(HarnessKind::Antigravity).is_none());
        assert!(HarnessAccount::of_machine(HarnessKind::Pi).is_none());
    }
}
