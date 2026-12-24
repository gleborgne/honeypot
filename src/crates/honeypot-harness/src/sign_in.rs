//! Signing in to an agent with its own command, which opens the browser and prints the address in
//! case it did not. Nothing of what it prints is kept but that address.

use std::sync::Arc;
use std::time::Duration;

use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::ChildStdin;
use tokio::sync::watch;

use crate::HarnessError;

/// What a command gets to exit by itself, as it may be writing the sign-in.
pub(crate) const GRACE: Duration = Duration::from_secs(5);

/// The site a Codex sign-in address may lead to.
const CODEX_SITES: &[&str] = &["https://auth.openai.com/"];

/// Starts `codex login`: the browser comes back to it by itself, without any code to paste.
pub fn start_codex() -> Result<SignIn, HarnessError> {
    let program =
        find_program("codex").ok_or_else(|| HarnessError::Spawn("codex: not found".into()))?;
    SignIn::start(&SpawnSpec::new(program).arg("login"), CODEX_SITES)
}

/// Where a sign-in is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SignInProgress {
    /// The address to open when the browser did not.
    pub url: Option<String>,
    /// The CLI waits for a code to be pasted.
    pub needs_code: bool,
}

/// The running sign-in command of a CLI (`claude auth login`, `codex login`).
#[derive(Debug)]
pub struct SignIn {
    child: SupervisedChild,
    stdin: Option<ChildStdin>,
    updates: watch::Receiver<SignInProgress>,
}

impl SignIn {
    /// Runs `spec`, which opens the browser itself. `sites`: where its address may lead.
    pub(crate) fn start(
        spec: &SpawnSpec,
        sites: &'static [&'static str],
    ) -> Result<Self, HarnessError> {
        let mut child =
            SupervisedChild::spawn(spec).map_err(|e| HarnessError::Spawn(e.to_string()))?;
        let (progress, updates) = watch::channel(SignInProgress::default());
        let progress = Arc::new(progress);
        if let Some(stdout) = child.stdout.take() {
            tokio::spawn(follow(stdout, sites, Arc::clone(&progress)));
        }
        if let Some(stderr) = child.stderr.take() {
            tokio::spawn(follow(stderr, sites, progress));
        }
        Ok(Self {
            stdin: child.stdin.take(),
            child,
            updates,
        })
    }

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
    sites: &[&str],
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

    const SITES: &[&str] = &["https://claude.ai/", "https://claude.com/"];

    #[test]
    fn only_complete_addresses_of_the_site_are_shown() {
        let url = "https://claude.com/cai/oauth/authorize?code=true&state=x";
        assert_eq!(sign_in_url(&format!("visit: {url}"), SITES), None);
        assert_eq!(
            sign_in_url(&format!("docs https://a.b/ visit: {url}\n"), SITES).as_deref(),
            Some(url)
        );
        assert_eq!(
            sign_in_url(&format!("visit: {url}\u{1b}[0m"), SITES).as_deref(),
            Some(url)
        );
        assert_eq!(
            sign_in_url("https://claude.ai.evil.com/oauth/authorize \n", SITES),
            None
        );
    }
}
