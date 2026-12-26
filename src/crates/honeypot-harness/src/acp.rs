//! Generic ACP (Agent Client Protocol) client over newline-delimited JSON-RPC 2.0.
//!
//! The protocol subset is implemented by hand (no `agent-client-protocol` crate): the
//! subset is small, and we need to map it onto [`HarnessEvent`] anyway.
//!
//! # Protocol points verified (agentclientprotocol.com, schema + tool-calls +
//! session-setup pages)
//!
//! - Transport: one JSON-RPC message per line on stdio.
//! - `initialize` `{protocolVersion: 1, clientCapabilities: {fs: {readTextFile,
//!   writeTextFile}, terminal}, clientInfo}`; we declare every capability `false`.
//! - `session/new` `{cwd, mcpServers, additionalDirectories?}` -> `{sessionId}`;
//!   `session/load` `{sessionId, cwd, mcpServers}` replays the history as
//!   `session/update` notifications (dropped here) then answers `{}`.
//! - `mcpServers` entries: stdio `{name, command, args, env: [{name, value}]}`; http/sse
//!   `{type, name, url, headers: [{name, value}]}`.
//! - `session/prompt` `{sessionId, prompt: [ContentBlock]}` -> `{stopReason}`
//!   (`end_turn`, `max_tokens`, `max_turn_requests`, `refusal`, `cancelled`).
//!   `session/cancel` is a notification; the agent then answers the prompt with
//!   `cancelled`.
//! - `session/update` `{sessionId, update: {sessionUpdate: agent_message_chunk |
//!   tool_call | tool_call_update | plan | ...}}`; tool calls carry `toolCallId`, `title`,
//!   `kind`, `status` (`pending`, `in_progress`, `completed`, `failed`), `rawInput`,
//!   `rawOutput`, `content`.
//! - `session/update` with `sessionUpdate: plan` carries `entries: [{content, priority,
//!   status}]` (`status`: `pending`, `in_progress`, `completed`), always the whole list.
//!   Emitted as [`HarnessEvent::Plan`]; `priority` is dropped.
//! - `session/request_permission` (agent -> client request) `{toolCall, options:
//!   [{optionId, name, kind: allow_once | allow_always | reject_once | reject_always}]}`;
//!   answer `{outcome: {outcome: "selected", optionId}}` or `{outcome: {outcome:
//!   "cancelled"}}`.
//! - Error codes: -32601 method not found, -32000 auth required.
//!
//! - `session/update` with `sessionUpdate: usage_update` carries `used` and `size`: what the
//!   context holds, emitted as [`HarnessEvent::ContextUse`]. The prompt response may carry
//!   `usage.{inputTokens, outputTokens}`, reported as the tokens of the turn. That field is
//!   unstable and the protocol does not say whether an agent may count since the beginning of
//!   the session: the figure is the agent's own, passed on as it is.
//!
//! The quota error wording is a heuristic.
//!
//! # Mid-turn messages
//!
//! ACP has no "inject input into a running turn" method: a prompt turn ends with the
//! `session/prompt` response. The session reports [`MidTurn::Queue`], so callers hold
//! such messages until the turn ends; a message sent anyway while a turn runs is queued
//! here and sent as a new `session/prompt` as soon as the current turn completes.
//!
//! # Images
//!
//! A user message's images become `{"type": "image", "mimeType", "data"}` content blocks
//! (base64 data), after the text block. They are only accepted when the agent's
//! `initialize` result declares `agentCapabilities.promptCapabilities.image: true` (the ACP
//! baseline is text and resource links only).
//!
//! The other way round, an image block of `agent_message_chunk` becomes a
//! [`HarnessEvent::Image`], and the pictures of a tool call stay in its output (`results.rs`).
//!
//! # Event semantics
//!
//! `next_event` returns `None` when the session is idle (no turn running), waits for a
//! permission answer, or has ended. Agent message text is emitted as `MessageDelta`; the
//! accumulated text is flushed as one `Message` before each tool call and at end of turn.

mod calls;
pub(crate) mod commands;
mod handshake;
mod incoming;
mod launch;
mod mcp_servers;
mod options;
mod results;
mod session;
mod settings;
pub(crate) mod tool_names;

use std::collections::{HashMap, VecDeque};

use honeypot_core::{SessionControls, SlashCommand};
use honeypot_process::SupervisedChild;
use serde_json::{Value, json};
use tokio::io::AsyncWrite;
use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use self::calls::Call;
use crate::json_rpc::{Incoming, write_message};
use crate::{HarnessError, HarnessEvent, UserMessage};

pub(crate) use launch::launch;
pub use mcp_servers::{acp_mcp_entry, session_mcp_servers};
pub use options::{AcpOptions, ResumeMethod, ToolTranslator};

/// The kind of the option that allows a tool this time only.
const ALLOW_ONCE: &str = "allow_once";

/// What the human can do with a session of an ACP agent. The model and the effort are given
/// when the session opens or resumes, so they change by resuming it.
pub(crate) const CONTROLS: SessionControls = SessionControls {
    stop_turn: true,
    access_mode: true,
    model: true,
    effort: true,
    context_use: true,
};

struct PendingPermission {
    rpc_id: Value,
    options: Vec<Value>,
}

/// An ACP agent session over any pair of async streams.
pub struct AcpSession {
    writer: Box<dyn AsyncWrite + Send + Unpin>,
    rx: mpsc::UnboundedReceiver<Incoming>,
    reader_task: JoinHandle<()>,
    child: Option<SupervisedChild>,
    session_id: String,
    next_id: u64,
    events: VecDeque<HarnessEvent>,
    /// JSON-RPC id of the running `session/prompt`.
    turn: Option<u64>,
    queued: VecDeque<UserMessage>,
    message_buf: String,
    permissions: HashMap<String, PendingPermission>,
    /// The tool calls of the turn that have no result yet, oldest first.
    calls: Vec<Call>,
    /// The last `configOptions` of the agent.
    offered: Value,
    closed: bool,
    system_prompt: Option<String>,
    /// `agentCapabilities.promptCapabilities.image` of the `initialize` result.
    images: bool,
    options: AcpOptions,
    /// The running turn produced a message, a tool call or a permission request.
    turn_active: bool,
    /// `session/cancel` was sent for the running turn.
    interrupting: bool,
    /// What the agent offers after a `/`.
    commands: Vec<SlashCommand>,
}

impl Drop for AcpSession {
    fn drop(&mut self) {
        self.reader_task.abort();
    }
}

impl AcpSession {
    async fn write(&mut self, value: &Value) -> Result<(), HarnessError> {
        write_message(&mut self.writer, value).await
    }

    async fn start_prompt(&mut self, message: UserMessage) -> Result<(), HarnessError> {
        let mut blocks = Vec::new();
        if let Some(system) = self.system_prompt.take() {
            blocks.push(json!({"type": "text", "text": system}));
        }
        blocks.push(json!({"type": "text", "text": message.text}));
        for image in &message.images {
            blocks.push(
                json!({"type": "image", "mimeType": image.media_type, "data": image.base64()}),
            );
        }
        let id = self.next_id;
        self.next_id += 1;
        self.write(&json!({
            "jsonrpc": "2.0", "id": id, "method": "session/prompt",
            "params": {"sessionId": self.session_id, "prompt": blocks}
        }))
        .await?;
        self.turn = Some(id);
        self.turn_active = false;
        Ok(())
    }
}

#[cfg(test)]
mod generic_tests;
#[cfg(test)]
mod tests;
