//! Is a harness ready on this machine? Installed, which version, logged in.
//!
//! Cheap checks only: a `PATH` lookup, `<cli> --version` (with a short timeout), and what
//! tells the login: `claude auth status` (its answer is kept a few minutes), or the presence
//! of the credentials file or API key the CLI uses. **Never** an LLM call.
//! Login is `None` when it cannot be told cheaply (credentials in the OS keychain, for
//! example).

use std::path::{Path, PathBuf};
use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

use crate::account::{HarnessAccount, home_dir};

/// Longest wait for `<cli> --version`.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// State of one harness on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessHealth {
    pub harness: HarnessKind,
    /// The command HoneyPot launches (`claude`, `codex`, `agy`, `opencode`, `pi`).
    pub program: String,
    /// The command was found.
    pub installed: bool,
    /// Where it was found.
    pub path: Option<PathBuf>,
    /// First line of `--version`, when it answered in time.
    pub version: Option<String>,
    /// `Some(true)`: credentials found; `Some(false)`: none found; `None`: cannot tell.
    pub logged_in: Option<bool>,
}

/// The harnesses HoneyPot knows the command of, checked one after the other.
pub async fn check_all() -> Vec<HarnessHealth> {
    let mut all = Vec::new();
    for kind in [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Antigravity,
        HarnessKind::Opencode,
        HarnessKind::Pi,
    ] {
        if let Some(health) = check(kind).await {
            all.push(health);
        }
    }
    all
}

/// The command of a harness; `None` when it is not known here (`acp`, `fake`).
pub fn program(kind: HarnessKind) -> Option<&'static str> {
    match kind {
        HarnessKind::Claude => Some("claude"),
        HarnessKind::Codex => Some("codex"),
        HarnessKind::Antigravity => Some("agy"),
        HarnessKind::Opencode => Some("opencode"),
        HarnessKind::Pi => Some("pi"),
        HarnessKind::Acp | HarnessKind::Fake => None,
    }
}

pub fn is_installed(kind: HarnessKind) -> bool {
    program(kind).is_some_and(|program| find_program(program).is_some())
}

/// Checks one harness; `None` when its command is not known here (`acp`, `fake`).
pub async fn check(kind: HarnessKind) -> Option<HarnessHealth> {
    let program = program(kind)?;
    let logged_in = match kind {
        HarnessKind::Claude => HarnessAccount::claude().signed_in().await,
        HarnessKind::Codex => codex_logged_in(home_dir().as_deref()),
        // Where `agy` keeps its login cannot be told without running it.
        HarnessKind::Antigravity => None,
        // Both run some models without any login (free ones, local ones).
        _ => None,
    };
    let path = find_program(program);
    let version = match &path {
        Some(bin) => version_of(bin).await,
        None => None,
    };
    Some(HarnessHealth {
        harness: kind,
        program: program.to_owned(),
        installed: path.is_some(),
        path,
        version,
        logged_in,
    })
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// Codex keeps its login in `$CODEX_HOME/auth.json` (default `~/.codex`).
fn codex_logged_in(home: Option<&Path>) -> Option<bool> {
    if env_set("OPENAI_API_KEY") || env_set("CODEX_API_KEY") {
        return Some(true);
    }
    let codex_home = std::env::var_os("CODEX_HOME")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".codex")))?;
    Some(codex_home.join("auth.json").is_file())
}

/// First non-empty line of `<bin> --version`, or `None` after [`VERSION_TIMEOUT`].
pub async fn version_of(bin: &Path) -> Option<String> {
    let mut child = SupervisedChild::spawn(&SpawnSpec::new(bin).arg("--version")).ok()?;
    drop(child.stdin.take());
    let mut stdout = child.stdout.take()?;
    let read = async {
        let mut out = String::new();
        stdout.read_to_string(&mut out).await.ok()?;
        out.lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_owned)
    };
    let version = tokio::time::timeout(VERSION_TIMEOUT, read)
        .await
        .ok()
        .flatten();
    child.kill_tree();
    version
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_login_reads_auth_json() {
        let home = tempfile::tempdir().unwrap();
        if env_set("OPENAI_API_KEY") || env_set("CODEX_API_KEY") || env_set("CODEX_HOME") {
            return;
        }
        assert_eq!(codex_logged_in(Some(home.path())), Some(false));
        std::fs::create_dir_all(home.path().join(".codex")).unwrap();
        std::fs::write(home.path().join(".codex/auth.json"), "{}").unwrap();
        assert_eq!(codex_logged_in(Some(home.path())), Some(true));
    }

    #[tokio::test]
    async fn harnesses_without_a_known_command_are_skipped() {
        assert_eq!(check(HarnessKind::Acp).await, None);
        assert_eq!(check(HarnessKind::Fake).await, None);
    }
}
