//! Installing a coding agent on this machine, with the command its maker gives.

use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_process::{SpawnSpec, SupervisedChild, find_program};
use tokio::io::{AsyncRead, AsyncReadExt};

/// A download on a slow line takes minutes.
const LIMIT: Duration = Duration::from_secs(15 * 60);

/// Longest reason kept from what the installer prints.
const REASON_CHARS: usize = 300;

/// Why an agent could not be installed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InstallError {
    /// This agent has no installer, or it needs a program that is not there.
    #[error("no installer for this agent on this machine")]
    Unavailable,
    #[error("the installer took too long")]
    TooLong,
    /// The last words of the installer.
    #[error("{0}")]
    Failed(String),
}

/// The program HoneyPot launches for an agent.
pub fn program(kind: HarnessKind) -> Option<&'static str> {
    Some(match kind {
        HarnessKind::Claude => "claude",
        HarnessKind::Codex => "codex",
        HarnessKind::Antigravity => "agy",
        HarnessKind::Opencode => "opencode",
        HarnessKind::Pi => "pi",
        HarnessKind::Acp | HarnessKind::Fake => return None,
    })
}

/// The command to type to install an agent, as its maker gives it.
pub fn command_line(kind: HarnessKind) -> Option<&'static str> {
    let (windows, unix) = match kind {
        HarnessKind::Claude => (
            "irm https://claude.ai/install.ps1 | iex",
            "curl -fsSL https://claude.ai/install.sh | bash",
        ),
        HarnessKind::Codex => (
            "irm https://chatgpt.com/codex/install.ps1 | iex",
            "curl -fsSL https://chatgpt.com/codex/install.sh | sh",
        ),
        HarnessKind::Antigravity => (
            "irm https://antigravity.google/cli/install.ps1 | iex",
            "curl -fsSL https://antigravity.google/cli/install.sh | bash",
        ),
        HarnessKind::Opencode => (NPM_OPENCODE, NPM_OPENCODE),
        HarnessKind::Pi => (
            "irm https://pi.dev/install.ps1 | iex",
            "curl -fsSL https://pi.dev/install.sh | sh",
        ),
        HarnessKind::Acp | HarnessKind::Fake => return None,
    };
    Some(if cfg!(windows) { windows } else { unix })
}

const NPM_OPENCODE: &str = "npm install -g opencode-ai";

/// Whether HoneyPot can run the installer by itself. Those of OpenCode and Pi need npm.
pub fn can_install(kind: HarnessKind) -> bool {
    match kind {
        HarnessKind::Claude | HarnessKind::Codex | HarnessKind::Antigravity => true,
        HarnessKind::Opencode | HarnessKind::Pi => find_program("npm").is_some(),
        HarnessKind::Acp | HarnessKind::Fake => false,
    }
}

fn spec(command: &str) -> SpawnSpec {
    let spec = if cfg!(windows) {
        SpawnSpec::new("powershell")
            .args(["-NoProfile", "-NonInteractive"])
            .args(["-ExecutionPolicy", "Bypass", "-Command", command])
    } else {
        SpawnSpec::new("sh").args(["-c", command])
    };
    // Codex asks whether to start right away.
    spec.env("CODEX_NON_INTERACTIVE", "1")
}

/// Installs an agent, and waits for the end. The command of the agent must be there after: an
/// installer may say that all went well when nothing was written.
pub async fn install(kind: HarnessKind) -> Result<(), InstallError> {
    let (Some(command), Some(program)) = (command_line(kind), program(kind)) else {
        return Err(InstallError::Unavailable);
    };
    if !can_install(kind) {
        return Err(InstallError::Unavailable);
    }
    let said = run(&spec(command)).await?;
    if find_program(program).is_some() {
        Ok(())
    } else {
        Err(InstallError::Failed(said))
    }
}

/// Runs the installer. What it said last comes back, for a failure that shows only later.
async fn run(spec: &SpawnSpec) -> Result<String, InstallError> {
    let failed = |e: &dyn std::fmt::Display| InstallError::Failed(e.to_string());
    let mut child = SupervisedChild::spawn(spec).map_err(|e| failed(&e))?;
    drop(child.stdin.take());
    let (out, err) = (child.stdout.take(), child.stderr.take());
    let work = async {
        let (out, err) = tokio::join!(all_of(out), all_of(err));
        (out, err, child.wait().await)
    };
    let (out, err, status) = tokio::time::timeout(LIMIT, work)
        .await
        .map_err(|_| InstallError::TooLong)?;
    let said = reason(&err).or_else(|| reason(&out)).unwrap_or_default();
    match status {
        Ok(status) if status.success() => Ok(said),
        Ok(_) => Err(InstallError::Failed(said)),
        Err(e) => Err(failed(&e)),
    }
}

async fn all_of(output: Option<impl AsyncRead + Unpin>) -> String {
    let mut bytes = Vec::new();
    if let Some(mut output) = output {
        let _ = output.read_to_end(&mut bytes).await;
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The first line that says something: PowerShell writes the cause first, then where it is.
fn reason(text: &str) -> Option<String> {
    let line = text.lines().map(str::trim).find(|line| !line.is_empty())?;
    Some(line.chars().take(REASON_CHARS).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_agent_with_a_program_has_an_install_command() {
        for kind in [
            HarnessKind::Claude,
            HarnessKind::Codex,
            HarnessKind::Antigravity,
            HarnessKind::Opencode,
            HarnessKind::Pi,
        ] {
            assert!(program(kind).is_some() && command_line(kind).is_some());
        }
        assert_eq!(command_line(HarnessKind::Fake), None);
        assert!(!can_install(HarnessKind::Acp));
    }

    #[tokio::test]
    async fn a_failed_installer_says_why() {
        let (ok, ko) = if cfg!(windows) {
            (
                "Write-Output 'done'",
                "[Console]::Error.WriteLine('no network'); exit 3",
            )
        } else {
            ("echo done", "echo 'no network' >&2; exit 3")
        };
        assert_eq!(run(&spec(ok)).await, Ok("done".into()));
        assert_eq!(
            run(&spec(ko)).await,
            Err(InstallError::Failed("no network".into()))
        );
    }
}
