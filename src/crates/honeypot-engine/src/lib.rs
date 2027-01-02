//! Orchestration engine (spec milestone 2), with no dependency on the UI.
//!
//! - [`Engine`] runs an orchestration *resolved* and frozen at launch (§3): the
//!   6 step types, `on_reject` + `rollback`, `on_error`, `complete_step`, the
//!   `until` conditions of loops (§7), checkpoints before each step that may write.
//! - Every durable event goes to the execution's journal (`honeypot-store`) and is
//!   broadcast; streaming deltas are only broadcast ([`EngineEvent`]).
//! - Two-level **scheduler** (global + per project), deadlock-free: an agent that
//!   waits gives up its slot (§3) — see [`scheduler`].
//! - [`EngineTools`]: the semantics of HoneyPot's MCP tools, transport-free.
//!
//! Everything is testable with the fake harness (`honeypot_harness::fake`).

pub mod accounts;
pub mod artifacts;
pub mod chat;
pub mod checks;
pub mod concierge;
pub mod documents;
pub mod error;
pub mod events;
mod execution;
mod handover;
mod journal;
mod mailbox;
pub mod mcp;
pub mod messages;
pub mod notes;
mod quota;
pub mod recovery;
pub mod registry;
pub mod runs;
mod sign_in;
mod slot;
mod sync;
pub mod tasks;
pub mod tools;
mod turns;
mod typing;
mod unread;

// The parts of the engine that live in their own crate, under their engine names.
pub use honeypot_permissions as permissions;
pub use honeypot_scheduler as scheduler;
pub use honeypot_workspace::{actions, git_env, lost, marks, release, workspace};

pub use accounts::{AccountHost, AccountUse, AccountUser};
pub use actions::{FakeGitHost, GitHost, GitHostCall, PrInfo, PrRequest, PushRequest};
pub use concierge::{
    ConciergeEnd, ConciergeHost, ConciergeOutcome, ConciergeRun, ConciergeToolError, ConciergeWork,
    JOB_ROLE, SessionUse,
};
pub use documents::{DocumentBrief, DocumentCaller, DocumentHost, ItemKey, NewDocument, Published};
pub use error::EngineError;
pub use events::EngineEvent;
pub use execution::{
    AtRest, ENV_AGENT, ENV_AGENT_ID, ENV_EXECUTION, ENV_MCP_URL, ENV_ROLE, ENV_STEP, Engine,
    EngineConfig, ExecutionHandle, ExecutionOutcome, GateEdits, HeldAgent, HeldAgentState, HeldRun,
    INVALID_ANSWER, Left, NO_VERDICT, ReviewRequest, ReviewWords, StartRequest, StartedRun,
    TaskSpec, at_rest,
};
pub use mcp::McpBackend;
pub use registry::HarnessRegistry;
pub use runs::{RunHost, RunRequest, RunStarted};
pub use sign_in::SignedOut;
pub use tasks::{ChatCaller, ChatTaskCall, MemoryCaller, TaskDraft, TaskHost};
pub use tools::{Caller, EngineTools, ToolError, ToolRequest, ToolResponse};
pub use turns::is_model_name;
pub use typing::Typed;
pub use workspace::WorkspaceMode;
