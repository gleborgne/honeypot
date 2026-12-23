//! The commands an ACP agent offers. It sends them by itself, a moment after the session opens.

use std::time::Duration;

use honeypot_core::SlashCommand;
use serde_json::Value;

use super::{AcpOptions, AcpSession, launch};
use crate::commands::{read_list, within_time};
use crate::json_rpc::Incoming;
use crate::{HarnessError, HarnessSession, SessionSpec};

/// How long the agent gets to send them once its session is open. An agent without commands
/// may say nothing.
const WAIT: Duration = Duration::from_secs(3);

/// The commands of an agent started for the question only.
pub(crate) async fn list(
    program: &str,
    args: &[String],
    spec: &SessionSpec,
    options: AcpOptions,
) -> Result<Vec<SlashCommand>, HarnessError> {
    within_time(async {
        let mut session = launch(program, args, spec, options).await?;
        let commands = session.offered_commands().await;
        session.stop().await?;
        Ok(commands)
    })
    .await
}

/// `available_commands_update` of `session/update`.
pub(super) fn read_update(update: &Value) -> Vec<SlashCommand> {
    read_list(&update["availableCommands"], |c| {
        c["input"]["hint"].as_str()
    })
}

impl AcpSession {
    pub(super) async fn offered_commands(&mut self) -> Vec<SlashCommand> {
        let heard = async {
            while self.commands.is_empty() {
                match self.rx.recv().await {
                    None | Some(Incoming::Closed) => break,
                    Some(message) => self.handle_incoming(message, false).await,
                }
            }
        };
        let _ = tokio::time::timeout(WAIT, heard).await;
        std::mem::take(&mut self.commands)
    }
}
