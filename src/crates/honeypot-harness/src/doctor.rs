//! Is a harness ready on this machine? Installed, which version, logged in.
//!
//! Cheap checks only: a `PATH` lookup, `<cli> --version` (with a short timeout), and the
//! presence of the credentials file or API key the CLI uses. **Never** an LLM call.
//! Login is `None` when it cannot be told cheaply (credentials in the OS keychain, for
//! example).

use std::path::{Path, PathBuf};
use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncReadExt;

/// Longest wait for `<cli> --version`.
pub const VERSION_TIMEOUT: Duration = Duration::from_secs(5);

/// State of one harness on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HarnessHealth {
    pub harness: HarnessKind,
    /// The command HoneyPot launches (`claude`, `codex-acp`, `agy`).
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

/// The harnesses that have a connector, checked one after the other.
pub async fn check_all() -> Vec<HarnessHealth> {
    let mut all = Vec::new();
    for kind in [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Antigravity,
    ] {
        if let Some(health) = check(kind).await {
            all.push(health);
        }
    }
    all
}

/// Checks one harness; `None` for a harness without a connector.
pub async fn check(kind: HarnessKind) -> Option<HarnessHealth> {
    let home = home_dir();
    let (program, version_program, logged_in) = match kind {
        HarnessKind::Claude => ("claude", "claude", claude_logged_in(home.as_deref())),
        // HoneyPot runs `codex-acp`; the `codex` CLI gives the version.
        HarnessKind::Codex => ("codex-acp", "codex", codex_logged_in(home.as_deref())),
        // Where `agy` keeps its login cannot be told without running it.
        HarnessKind::Antigravity => ("agy", "agy", None),
        _ => return None,
    };
    let path = find_program(program);
    let version = match find_program(version_program) {
        Some(bin) if path.is_some() => version_of(&bin).await,
        _ => None,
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

fn home_dir() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn env_set(name: &str) -> bool {
    std::env::var_os(name).is_some_and(|v| !v.is_empty())
}

/// Claude Code keeps its login in `~/.claude/.credentials.json` (Windows, Linux) or in the
/// macOS keychain.
fn claude_logged_in(home: Option<&Path>) -> Option<bool> {
    if env_set("ANTHROPIC_API_KEY") || env_set("CLAUDE_CODE_OAUTH_TOKEN") {
        return Some(true);
    }
    let config_dir = std::env::var_os("CLAUDE_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(|| home.map(|h| h.join(".claude")))?;
    if config_dir.join(".credentials.json").is_file() {
        return Some(true);
    }
    if cfg!(target_os = "macos") {
        None
    } else {
        Some(false)
    }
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
    async fn harnesses_without_a_connector_are_skipped() {
        assert_eq!(check(HarnessKind::Pi).await, None);
        assert_eq!(check(HarnessKind::Fake).await, None);
    }
}
