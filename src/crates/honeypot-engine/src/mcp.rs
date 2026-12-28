//! Bridge between the internal MCP server (`honeypot-mcp`) and [`EngineTools`].
//!
//! # Why here
//!
//! `honeypot-engine` depends on `honeypot-mcp`, never the reverse. The MCP crate
//! stays a transport (HTTP, JSON-RPC, tokens, tool catalogue) that knows nothing
//! about executions; the engine owns the tool semantics *and* the session
//! lifecycle: it is the one that must register a token when it starts an agent
//! session and revoke it when the session ends. Putting the adapter in the engine
//! keeps the graph acyclic without a third crate the engine would depend on anyway.
//!
//! # Mapping
//!
//! - [`CallerIdentity`] → [`Caller`]: `execution` and `agent` (the run id). The
//!   engine re-checks the role from its own registry of live agents.
//! - Errors: [`ToolErrorCode`] `NotFound`/`Forbidden`/`InvalidInput` →
//!   `NotFound`/`Forbidden`/`Invalid`; `Refused` and `Internal` → `Failed`
//!   (see [`to_mcp_error`], [`from_mcp_error`]).
//! - `request_permission` returns Claude Code's permission-prompt shape:
//!   `{"behavior":"allow","updatedInput":<input>}` / `{"behavior":"deny","message":…}`.

mod backend;
mod chat_tasks;
mod mapping;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, Weak};

use honeypot_mcp::{
    Ack, CallerIdentity, McpServerHandle, SessionRegistry, ToolBackend, ToolError as McpToolError,
    ToolResult,
};

use crate::execution::ctx::Services;
use crate::tools::{EngineTools, ToolRequest, ToolResponse};

pub use mapping::{answer_text, caller_of, from_mcp_error, mcp_role, to_mcp_error};

/// Message given to an agent whose permission request is denied.
pub const PERMISSION_DENIED_MESSAGE: &str =
    "Permission denied by HoneyPot (agent policy or human decision).";
/// Said when a command would have started an agent out of HoneyPot's sight.
const LAUNCH_DENIED_MESSAGE: &str = "HoneyPot does not let a command start another agent: the \
     human would not see it and its result would not reach you. Create it with `spawn_agent`, \
     with `harness` and `model` to choose them, whatever a skill or a note says. If that is \
     refused, do the work yourself and say so. Only the human can allow such a command, with a \
     pattern in the `run_commands` rule of this agent.";

/// The MCP server the engine runs, and its session registry.
pub(crate) struct McpLink {
    pub registry: SessionRegistry,
    pub url: String,
    pub handle: Mutex<Option<McpServerHandle>>,
}

enum Target {
    Tools(EngineTools),
    /// Used by the engine's own server: no reference cycle with the server handle
    /// the engine services hold.
    Services(Weak<Services>),
}

/// [`ToolBackend`] over [`EngineTools`]: give it to [`honeypot_mcp::McpServer`].
pub struct McpBackend {
    target: Target,
}

impl std::fmt::Debug for McpBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpBackend").finish_non_exhaustive()
    }
}

impl McpBackend {
    pub fn new(tools: EngineTools) -> Self {
        Self {
            target: Target::Tools(tools),
        }
    }

    pub(crate) fn weak(services: Weak<Services>) -> Self {
        Self {
            target: Target::Services(services),
        }
    }

    fn tools(&self) -> ToolResult<EngineTools> {
        match &self.target {
            Target::Tools(tools) => Ok(tools.clone()),
            Target::Services(weak) => weak
                .upgrade()
                .map(EngineTools::new)
                .ok_or_else(|| McpToolError::Failed("the engine is shut down".to_owned())),
        }
    }

    fn services(&self) -> ToolResult<Arc<Services>> {
        match &self.target {
            Target::Tools(tools) => Ok(tools.services()),
            Target::Services(weak) => weak
                .upgrade()
                .ok_or_else(|| McpToolError::Failed("the engine is shut down".to_owned())),
        }
    }

    async fn call(
        &self,
        caller: &CallerIdentity,
        request: ToolRequest,
    ) -> ToolResult<ToolResponse> {
        self.tools()?
            .call(&caller_of(caller), request)
            .await
            .map_err(to_mcp_error)
    }

    async fn call_ack(&self, caller: &CallerIdentity, request: ToolRequest) -> ToolResult<Ack> {
        self.call(caller, request).await.map(|_| Ack::ok())
    }
}

/// Convenience: the backend the engine's own server uses.
pub(crate) fn engine_backend(services: &Arc<Services>) -> Arc<dyn ToolBackend> {
    Arc::new(McpBackend::weak(Arc::downgrade(services)))
}
