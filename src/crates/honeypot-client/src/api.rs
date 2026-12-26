//! The JSON of the service API (`honeypot-service/API.md`) and its mapping onto the screen DTOs.
//!
//! Pure functions only (no I/O), so the mapping is tested without a network. Unknown or missing
//! fields fall back to defaults: a newer service must not break the app.

use super::*;

mod cards;
mod catalog;
mod chats;
mod diff;
mod errors;
mod executions;
mod inbox;
mod journal;
mod lanes;
mod shapes;
mod time;

pub use cards::{active_tasks, counters, task_card};
pub use catalog::{
    agent_detail, agent_setting, orch_steps, orchestration_summary, permission_profile,
    project_settings, same_path, step_detail, step_kind,
};
pub use chats::{
    ApiChat, ApiChatDetail, ApiConversation, ApiLive, ApiSent, ApiSession, ApiTranscript,
    agent_session, agent_transcript, chat_detail, chat_summary, harness_label, message_body,
    new_chat_body, transcript_entries,
};
pub use diff::{diff_stats, parse_diff};
pub use errors::error_from;
use executions::duration_minutes;
pub use executions::{
    checkpoints, current_step, execution_view, queued_step, quota_state, step_agent, step_views,
    task_info,
};
pub use inbox::{
    alert_decision, answer_body, current_verdict, decision, input_summary, parse_verdict,
    proposal_call, proposal_decision, verdict_artifact, with_missing,
};
pub use journal::log_entry;
use journal::tool_kind;
pub use lanes::{AgentActivity, lanes};
pub use shapes::{
    ApiAgent, ApiAgents, ApiAlert, ApiAlertDetails, ApiArtifact, ApiCatalogEntry, ApiCheckpoint,
    ApiCloseReport, ApiColumn, ApiDiagnostic, ApiDiagnostics, ApiEvents, ApiExecution,
    ApiExecutionSummary, ApiHarnessUsage, ApiHarnesses, ApiInbox, ApiInboxItem, ApiKanban,
    ApiPending, ApiProject, ApiProposal, ApiProposalItem, ApiQueued, ApiRepo, ApiScheduled,
    ApiStep, ApiStepAgent, ApiTask, ApiWorkspace, ApiWorkspaceRepo, NO_PROJECT, closed_task,
    is_final,
};
pub use time::{clock, minutes_between, parse_local_time};

#[cfg(test)]
use honeypot_core::{EventEnvelope, ExecutionEvent, ProjectId, StepId, StepState};
#[cfg(test)]
use jiff::Timestamp;
#[cfg(test)]
use jiff::tz::TimeZone;
#[cfg(test)]
use serde_json::{Value, json};

#[cfg(test)]
mod tests;
