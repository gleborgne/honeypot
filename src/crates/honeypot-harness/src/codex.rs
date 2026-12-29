//! Codex connector: a client of `codex app-server`, the JSON-RPC server of the Codex CLI
//! (spec §6). It is what the editors of OpenAI talk to; no other program is needed.
//!
//! # Protocol (checked against codex 0.180.0; `codex app-server generate-ts` writes the types)
//!
//! - One JSON-RPC message per line on stdio, in both directions; no `jsonrpc` field.
//! - `initialize`, then the notification `initialized`.
//! - `thread/start` or `thread/resume` opens the conversation, with the settings of the user's
//!   `config.toml` and the overrides of `config` on top.
//! - `turn/start` runs a turn, `turn/steer` adds a message to it, `turn/interrupt` stops it.
//!   What happens comes as `item/started`, `item/completed` and `turn/completed`.
//! - Codex asks before some actions with a request of its own (`…/requestApproval`).
//!
//! # Permissions
//!
//! Codex decides **when** to ask: its `approval_policy`, `approvals_reviewer` and `sandbox_mode`
//! normally follow the user's settings. Full access uses an open sandbox with untrusted
//! approvals routed to HoneyPot. What Codex asks goes to the permission policy of HoneyPot,
//! in the words that policy knows (`approvals.rs`).
//!
//! # Agent options
//!
//! | Option | Codex | How |
//! |---|---|---|
//! | `mcp_servers` | yes | `config.mcp_servers`, after HoneyPot's own; they add to the user's |
//! | `tools.deny` | partly | only the built-in tools Codex can switch off: `WebSearch` → `web_search = "disabled"`, `Bash`/`shell` → `features.shell_tool = false`, `view_image` → `features.view_image = false` ([`codex_tool_switch`](honeypot_core::capabilities::codex_tool_switch)) |
//! | `tools.allow` | only `[]` | Codex has no allow list of tools; an empty one takes them all away (`no_tools.rs`) |
//! | `skills` | no | Codex only loads skills from `<cwd>/.agents/skills` (up to the repo root), `$HOME/.agents/skills` and `/etc/codex/skills`; no option adds a directory, and HoneyPot never writes to the repository or the home folder |
//! | `user_settings: false` | no | moving `CODEX_HOME` would also lose the login (`auth.json`) |
//!
//! Unsupported options are ignored here; `honeypot validate` warns about them
//! (`config.diag.harness_option_unsupported`, `config.diag.harness_tool_unsupported`).
//! Sources: <https://developers.openai.com/codex/app-server>,
//! <https://developers.openai.com/codex/config-reference>,
//! <https://developers.openai.com/codex/skills>.

mod access;
mod approvals;
mod command_line;
mod commands;
mod handshake;
mod incoming;
mod items;
mod limits;
mod no_tools;
mod params;
mod session;
mod turns;

use async_trait::async_trait;
use honeypot_core::{HarnessKind, LimitReport, SessionControls, SlashCommand, ToolSelection};

use self::session::CodexSession;
use crate::commands::{Question, within_time};
use crate::{Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec, json_rpc};

/// Harness that launches `codex app-server`.
#[derive(Debug, Clone)]
pub struct CodexHarness {
    program: String,
    args: Vec<String>,
}

impl Default for CodexHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl CodexHarness {
    /// Uses `codex` from the `PATH`.
    pub fn new() -> Self {
        Self::with_command("codex", vec!["app-server".into()])
    }

    /// Custom launch command; `args` must start its app server.
    pub fn with_command(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            args,
        }
    }

    /// A process that said hello, without a conversation.
    async fn launch(&self, spec: &SessionSpec) -> Result<CodexSession, HarnessError> {
        let (child, stdin, stdout) = json_rpc::spawn(&self.program, &self.args, spec)?;
        let mut session = CodexSession::connect(stdout, stdin, child, spec).await?;
        session.access = access::Access::new(self.clone(), spec);
        Ok(session)
    }
}

#[async_trait]
impl Harness for CodexHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Codex
    }

    fn own_means(&self, tools: &ToolSelection) -> OwnMeans {
        OwnMeans {
            // Its plan is a tool of its own, that goes only with all the others.
            plan: !tools.allow.as_ref().is_some_and(Vec::is_empty),
            permissions: true,
        }
    }

    fn controls(&self) -> SessionControls {
        SessionControls {
            stop_turn: true,
            // HoneyPot enables the access control for eligible run agents.
            access_mode: false,
            model: true,
            effort: true,
            context_use: true,
        }
    }

    async fn commands(&self, spec: SessionSpec) -> Result<Vec<SlashCommand>, HarnessError> {
        let question = Question::new(spec);
        within_time(async {
            let mut session = self.launch(&question.spec).await?;
            let commands = session.offered_commands().await;
            session.stop().await?;
            commands
        })
        .await
    }

    async fn limits(&self, spec: SessionSpec) -> Result<LimitReport, HarnessError> {
        let question = Question::new(spec);
        within_time(async {
            let mut session = self.launch(&question.spec).await?;
            let limits = session.read_limits().await;
            session.stop().await?;
            limits
        })
        .await
    }

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let mut session = self.launch(&spec).await?;
        session.open_thread(&spec).await?;
        Ok(Box::new(session))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
