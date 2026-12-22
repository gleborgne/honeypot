//! HoneyPot domain types.
//!
//! This crate depends on neither the UI, nor storage, nor any specific harness.
//! All other crates build on it (spec §3: "UI-independent core").

pub mod capabilities;
pub mod concierge;
pub mod event;
pub mod harness;
pub mod ids;
pub mod projection;
pub mod stall;
pub mod status;
pub mod workstream;

pub use capabilities::{AgentOption, HONEYPOT_MCP_SERVER, McpServer, McpTransport, ToolSelection};
pub use concierge::{
    ConciergeEvent, DigestTime, ScheduleState, SkipReason, WakeFailure, WakeTrigger,
};
pub use event::{
    Attachment, EventEnvelope, EventPayload, ExecutionEvent, GlobalEvent, HumanAnswer,
    HumanRequestKind, LearnScope, MessageDelivery, PermissionDecision, ProjectEvent,
    QuestionEscalation, TaskEvent, TaskParent, WorkMode, WorkspaceRepo, WorkstreamStart,
    WorktreeRepo,
};
pub use harness::HarnessKind;
pub use ids::{ChatId, DeviceId, ExecutionId, ProjectId, RequestId, StepId, TaskId};
pub use projection::{ExecutionState, GlobalState, ProjectState, Projection, TaskBoard, TaskState};
pub use stall::{StallAlert, StallDetails, StallRule, StallThresholds, stall_alerts};
pub use status::{AgentRole, AgentRunStatus, ExecutionStatus, KanbanColumn, StepState};
pub use workstream::{StateFamily, WorkstreamEnd};
