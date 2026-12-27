//! Semantics of HoneyPot's internal MCP tools (spec §10), as a plain async Rust API.
//!
//! [`EngineTools`] executes one tool call for a [`Caller`]: the execution and the
//! agent run that made the call. The engine resolves the rest (step, agent name,
//! role) from its registry of live agents, so a caller cannot claim a role it does
//! not have. The MCP transport (`honeypot-mcp`) maps each session token to a
//! [`Caller`] and forwards [`ToolRequest`]s here; every request and response type is
//! serde-friendly and transport-free.
//!
//! Harnesses registered as *bridged* (the fake harness, which has no MCP client)
//! get their HoneyPot tool calls executed by the engine directly, from the
//! `tool_call` events of their stream (see [`engine_tool_name`]).

mod api;
mod error;
mod noting;
mod ops;
mod read_only;
mod records;
mod remarks;
mod request;
mod response;
mod tasks;
#[cfg(test)]
mod tests;
mod verdict;

pub(crate) use ops::dispatch;
pub(crate) use read_only::hidden as hidden_from_readers;

pub use api::EngineTools;
pub use error::{ToolError, ToolErrorCode};
pub use records::{
    AgentId, AgentInfo, AgentMail, Caller, CheckResult, CriterionVerdict, ProfileInfo,
    SubAgentResult, TaskProposal, Verdict, VerdictRecord,
};
pub use request::{ItemChange, TOOL_NAMES, ToolRequest, engine_tool_name};
pub use response::{RefusedItem, RepoMerge, ToolResponse};

pub use honeypot_core::{AgentRole as Role, AgentRunStatus as AgentStatus};
