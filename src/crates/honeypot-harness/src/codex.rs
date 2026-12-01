//! Codex connector: an ACP client that launches `codex-acp` (spec §6).
//!
//! `codex-acp` (<https://github.com/zed-industries/codex-acp>, development moved to
//! `agentclientprotocol/codex-acp`) is a regular ACP agent on stdio; credentials come
//! from the environment (`OPENAI_API_KEY` / `CODEX_API_KEY`) or the ChatGPT login.
//! Everything protocol-related lives in [`crate::acp`].
//!
//! `spec.model` / `spec.effort` are forwarded as Codex config overrides
//! (`-c model="..."`, `-c model_reasoning_effort="..."`); this relies on `codex-acp`
//! accepting `-c` overrides like the Codex CLI and is not verified against a real binary.
//! The Rust `codex-acp` parsed `-c`; the newer TypeScript rewrite reads overrides from the
//! `CODEX_CONFIG` JSON environment variable instead, which this connector does not set yet.
//!
//! # Agent options (`mcp_servers`, `skills`, `tools`, `user_settings`)
//!
//! | Option | Codex | How |
//! |---|---|---|
//! | `mcp_servers` | yes | appended to the ACP `session/new` `mcpServers` after HoneyPot's own entry ([`crate::acp::session_mcp_servers`]); stdio and HTTP verified in the ACP schema, SSE depends on the agent's `mcpCapabilities.sse` |
//! | `tools.deny` | partly | only the built-in tools Codex can switch off: `WebSearch` → `-c web_search="disabled"`, `Bash`/`shell` → `-c features.shell_tool=false`, `view_image` → `-c features.view_image=false` ([`codex_tool_switch`]) |
//! | `tools.allow` | no | Codex has no allow list of tools |
//! | `skills` | no | Codex only loads skills from `<cwd>/.agents/skills` (up to the repo root), `$HOME/.agents/skills` and `/etc/codex/skills`; no option adds a directory, and HoneyPot never writes to the repository or the home folder |
//! | `user_settings: false` | no | moving `CODEX_HOME` would also lose the login (`auth.json`) |
//!
//! Unsupported options are ignored here; `honeypot validate` warns about them
//! (`config.diag.harness_option_unsupported`, `config.diag.harness_tool_unsupported`).
//! Sources: <https://developers.openai.com/codex/config-reference>,
//! <https://developers.openai.com/codex/skills>, <https://agentclientprotocol.com/protocol/session-setup>.

use async_trait::async_trait;
use honeypot_core::HarnessKind;
use honeypot_core::capabilities::codex_tool_switch;
use honeypot_process::{ProcessError, SpawnSpec, SupervisedChild};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::ChildStderr;

use crate::acp::AcpSession;
use crate::{Harness, HarnessError, HarnessSession, SessionSpec};

/// Harness that launches `codex-acp` and talks ACP to it.
#[derive(Debug, Clone)]
pub struct CodexHarness {
    program: String,
    base_args: Vec<String>,
}

impl Default for CodexHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl CodexHarness {
    /// Uses `codex-acp` from the `PATH`.
    pub fn new() -> Self {
        Self::with_command("codex-acp", Vec::new())
    }

    /// Custom launch command (absolute path, `npx @zed-industries/codex-acp`, ...).
    pub fn with_command(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            base_args: args,
        }
    }

    fn args_for(&self, spec: &SessionSpec) -> Vec<String> {
        let mut args = self.base_args.clone();
        if let Some(model) = &spec.model {
            args.push("-c".into());
            args.push(format!("model=\"{model}\""));
        }
        if let Some(effort) = &spec.effort {
            args.push("-c".into());
            args.push(format!("model_reasoning_effort=\"{effort}\""));
        }
        // `tools.deny`: the few built-in tools Codex can turn off. Others are ignored
        // (`honeypot validate` warns).
        let mut switches: Vec<&str> = Vec::new();
        for switch in spec
            .tools
            .denied()
            .iter()
            .filter_map(|t| codex_tool_switch(t))
        {
            if !switches.contains(&switch) {
                switches.push(switch);
            }
        }
        for switch in switches {
            args.push("-c".into());
            args.push(switch.to_owned());
        }
        args
    }
}

/// The single place where the agent process is spawned: through [`honeypot_process`], so
/// the whole `codex-acp` process tree (and the commands it runs) dies with HoneyPot (§14).
fn spawn_process(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
) -> Result<SupervisedChild, ProcessError> {
    let mut process = SpawnSpec::new(program).args(args);
    if !spec.workdir.as_os_str().is_empty() {
        process = process.cwd(&spec.workdir);
    }
    for (key, value) in &spec.env {
        process = process.env(key, value);
    }
    SupervisedChild::spawn(&process)
}

/// Drains the agent's stderr (a full pipe would block it) into debug logs.
fn drain_stderr(stderr: ChildStderr) {
    tokio::spawn(async move {
        let mut lines = BufReader::new(stderr).lines();
        while let Ok(Some(line)) = lines.next_line().await {
            tracing::debug!(target: "honeypot_harness::codex", "{line}");
        }
    });
}

#[async_trait]
impl Harness for CodexHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Codex
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let args = self.args_for(&spec);
        let mut child = spawn_process(&self.program, &args, &spec)
            .map_err(|e| HarnessError::Spawn(e.to_string()))?;
        if let Some(stderr) = child.stderr.take() {
            drain_stderr(stderr);
        }
        let (stdin, stdout) = match (child.stdin.take(), child.stdout.take()) {
            (Some(i), Some(o)) => (i, o),
            _ => return Err(HarnessError::Spawn("stdio pipes unavailable".into())),
        };
        let session = AcpSession::connect(stdout, stdin, Some(child), &spec).await?;
        Ok(Box::new(session))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_and_effort_become_config_overrides() {
        let harness = CodexHarness::new();
        let spec = SessionSpec {
            model: Some("gpt-5".into()),
            effort: Some("high".into()),
            ..SessionSpec::default()
        };
        assert_eq!(
            harness.args_for(&spec),
            vec![
                "-c",
                "model=\"gpt-5\"",
                "-c",
                "model_reasoning_effort=\"high\""
            ]
        );
    }

    #[test]
    fn denied_tools_become_codex_switches() {
        let harness = CodexHarness::new();
        let spec = SessionSpec {
            tools: crate::ToolSelection {
                allow: Some(vec!["Read".into()]),
                deny: Some(vec!["WebSearch".into(), "Bash".into(), "WebFetch".into()]),
            },
            ..SessionSpec::default()
        };
        assert_eq!(
            harness.args_for(&spec),
            vec![
                "-c",
                "web_search=\"disabled\"",
                "-c",
                "features.shell_tool=false"
            ]
        );
    }

    #[tokio::test]
    async fn missing_binary_is_a_spawn_error() {
        let harness = CodexHarness::with_command("honeypot-no-such-binary-xyz", vec![]);
        let err = harness.start(SessionSpec::default()).await.err();
        // Spawned through honeypot-process: its error names the program.
        assert!(
            matches!(&err, Some(HarnessError::Spawn(m)) if m.contains("honeypot-no-such-binary-xyz")),
            "{err:?}"
        );
    }
}
