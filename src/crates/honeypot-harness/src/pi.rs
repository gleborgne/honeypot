//! Pi connector: a client of `pi --mode rpc`. Checked against Pi 1.9.1, which does not speak ACP.
//!
//! # Protocol
//!
//! One JSON object per line on stdio. HoneyPot sends commands (`prompt`, `abort`, `set_model`…)
//! with an `id`, which the `response` repeats. What happens comes as events: `agent_start`,
//! `message_start`, `tool_execution_start`… until `agent_settled`.
//!
//! # Permissions
//!
//! Pi asks nobody before it uses a tool. HoneyPot loads an extension of its own
//! (`pi/honeypot.js`), called before every tool, MCP ones included: it asks HoneyPot with a
//! `confirm` dialog, and refuses the call if anything goes wrong. The session does not start
//! without it. The extensions of the person are loaded too; what a tool of theirs does by itself
//! is not seen (`pi-subagents` starts other Pi processes), but using that tool asks.
//!
//! # Messages during a run
//!
//! A message is always sent with `streamingBehavior: steer`: the agent reads it during the run
//! if there is one, else it starts a run. `message_start` of a `user` message says it was read.
//!
//! # Agent options
//!
//! | Option | Pi | How |
//! |---|---|---|
//! | `mcp_servers` | yes, not `sse` | `registerMcpServer` of the extension |
//! | `skills` | yes | copied in the session folder, `--skill` |
//! | `tools.allow` / `tools.deny` | yes | `--tools`, `--exclude-tools` |
//! | `user_settings: false` | no | the login is with them |
//!
//! The model is named `provider/model`. Neither it nor the effort is saved in the settings of
//! the person.

mod commands;
mod events;
mod launch;
mod session;
mod tools;
mod turns;

use async_trait::async_trait;
use honeypot_core::{HarnessKind, SessionControls, SlashCommand, ToolSelection};

use self::session::PiSession;
use crate::commands::{Question, within_time};
use crate::{Harness, HarnessError, HarnessSession, OwnMeans, SessionSpec};

/// Harness that launches `pi --mode rpc`.
#[derive(Debug, Clone)]
pub struct PiHarness {
    program: String,
    args: Vec<String>,
}

impl Default for PiHarness {
    fn default() -> Self {
        Self::new()
    }
}

impl PiHarness {
    /// Uses `pi` from the `PATH`.
    pub fn new() -> Self {
        Self::with_command("pi", vec!["--mode".into(), "rpc".into()])
    }

    /// Custom launch command; `args` must start its RPC mode.
    pub fn with_command(program: impl Into<String>, args: Vec<String>) -> Self {
        Self {
            program: program.into(),
            args,
        }
    }
}

#[async_trait]
impl Harness for PiHarness {
    fn kind(&self) -> HarnessKind {
        HarnessKind::Pi
    }

    fn own_means(&self, _tools: &ToolSelection) -> OwnMeans {
        // Pi has no to-do list.
        OwnMeans {
            plan: false,
            permissions: true,
        }
    }

    fn controls(&self) -> SessionControls {
        SessionControls {
            stop_turn: true,
            access_mode: true,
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

    async fn start(&self, spec: SessionSpec) -> Result<Box<dyn HarnessSession>, HarnessError> {
        let mut session: PiSession = self.launch(&spec).await?;
        session.open(&spec).await?;
        Ok(Box::new(session))
    }
}
