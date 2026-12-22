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

mod ops;

use std::fmt;

use std::collections::BTreeMap;
use std::path::PathBuf;

use honeypot_core::{
    DocumentKind, ExecutionId, HumanAnswer, ItemSpec, ItemStatus, PermissionDecision, Progress,
    StepId,
};
use serde::{Deserialize, Serialize};

pub(crate) use ops::dispatch;

use crate::documents::{DocumentBrief, DocumentExcerpt, Published};
use crate::execution::ctx::Services;
use crate::notes::NoteScope;
use std::sync::Arc;

/// Identifier of one agent run inside an execution (`dev-3`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AgentId(String);

impl AgentId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for AgentId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<String> for AgentId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for AgentId {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Who calls a tool.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Caller {
    pub execution: ExecutionId,
    pub agent: AgentId,
}

pub use honeypot_core::{AgentRole as Role, AgentRunStatus as AgentStatus};

/// What `list_agents` shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentInfo {
    pub id: AgentId,
    pub name: String,
    pub step: StepId,
    pub role: Role,
    pub status: AgentStatus,
    pub repo: Option<String>,
    /// The agent that created it.
    pub parent: Option<AgentId>,
    /// Short name its parent gave it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Named worktree it works in. Absent: the workspace of the run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Where it is in its work, when it says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
}

/// A direct message between agents of one execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentMail {
    pub from: AgentId,
    pub from_name: String,
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Approved,
    ChangesRequested,
}

impl Verdict {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Approved => "approved",
            Self::ChangesRequested => "changes_requested",
        }
    }
}

/// Verdict on one success criterion of the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionVerdict {
    pub criterion: String,
    pub met: bool,
    #[serde(default)]
    pub comment: Option<String>,
}

/// Content of the `verdict` artifact written by `submit_verdict`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VerdictRecord {
    pub verdict: Verdict,
    #[serde(default)]
    pub points: Vec<String>,
    #[serde(default)]
    pub criteria: Vec<CriterionVerdict>,
    /// Name of the agent that gave it.
    pub agent: String,
    /// Step (journal id) and local id of the step, as written in its YAML.
    pub step: StepId,
    pub step_local: String,
}

/// Result of an agent, or of a run (whose id stands for the agent id), returned by
/// `wait_agent`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubAgentResult {
    pub agent: AgentId,
    pub name: String,
    pub succeeded: bool,
    /// Last complete message of the agent.
    #[serde(default)]
    pub message: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl SubAgentResult {
    pub(crate) fn failed(agent: AgentId, name: String, error: String) -> Self {
        Self {
            agent,
            name,
            succeeded: false,
            message: None,
            error: Some(error),
        }
    }
}

/// Result of `run_check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub repo: String,
    pub check: String,
    pub command: String,
    pub exit_code: Option<i32>,
    pub success: bool,
    /// Last lines of stdout + stderr.
    pub output: String,
}

/// A task proposed by an agent (`propose_task`), for the inbox.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskProposal {
    pub title: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub success_criteria: Vec<String>,
    pub proposed_by: String,
    pub step: StepId,
}

/// One tool call. The JSON shape is `{"tool": "<name>", ...arguments}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "tool", rename_all = "snake_case")]
pub enum ToolRequest {
    AskHuman {
        question: String,
        #[serde(default)]
        options: Vec<String>,
    },
    RequestPermission {
        #[serde(rename = "tool_name")]
        tool: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    RunCheck {
        #[serde(default)]
        repo: Option<String>,
        check: String,
    },
    /// Publishes a document of the task, or a new version of it (see [`crate::documents`]).
    PublishDocument {
        name: String,
        #[serde(default)]
        kind: DocumentKind,
        title: String,
        summary: String,
        #[serde(default)]
        content: Option<String>,
        /// File to publish, absolute or relative to the agent's working directory.
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        items: Vec<ItemSpec>,
        /// Version it replaces. Needed when the human wrote the last one.
        #[serde(default)]
        based_on: Option<u32>,
    },
    ReadDocument {
        /// Absent: the list of the documents.
        #[serde(default)]
        name: Option<String>,
        #[serde(default)]
        section: Option<String>,
        #[serde(default)]
        item: Option<String>,
    },
    UpdateItem {
        /// `<document>#<item>`.
        item: String,
        status: ItemStatus,
        #[serde(default)]
        note: Option<String>,
    },
    WriteNote {
        topic: String,
        text: String,
        #[serde(default)]
        scope: NoteScope,
    },
    ReadNotes {
        #[serde(default)]
        topic: Option<String>,
        #[serde(default)]
        scope: NoteScope,
    },
    ReportProgress {
        current: u32,
        #[serde(default)]
        step: Option<String>,
        #[serde(default)]
        total: Option<u32>,
    },
    SendMessage {
        /// Agent id, agent name, or the id of a run of the task.
        to: String,
        text: String,
    },
    ReadMessages,
    ListAgents,
    ClaimFile {
        path: String,
    },
    ReleaseFile {
        path: String,
    },
    /// Creates an agent below the caller. Returns at once.
    SpawnAgent {
        agent: String,
        prompt: String,
        /// Absent: the repository of the caller.
        #[serde(default)]
        repo: Option<String>,
        /// Calling again with the same key returns the existing agent.
        #[serde(default)]
        key: Option<String>,
        #[serde(default)]
        label: Option<String>,
        /// `same` (or absent), `new`, or the name of a worktree of the run.
        #[serde(default)]
        worktree: Option<String>,
        /// Items (`<document>#<item>`) it is put in charge of.
        #[serde(default)]
        items: Vec<String>,
    },
    /// Creates a named worktree, starting from the last commit of the caller.
    CreateWorktree {
        name: String,
        /// Empty: every repository of the caller.
        #[serde(default)]
        repos: Vec<String>,
        /// Revision to start from instead.
        #[serde(default)]
        base: Option<String>,
    },
    /// Merges a worktree into the files of the caller, then removes it.
    IntegrateWorktree {
        name: String,
    },
    WaitAgent {
        /// Empty: every agent the caller created and every run it started.
        #[serde(default)]
        agents: Vec<AgentId>,
    },
    /// Status of an agent (or a run) below the caller, with its result once it ended.
    ReadResult {
        agent: AgentId,
    },
    /// Stops an agent (or a run) below the caller, and everything below it.
    StopAgent {
        agent: AgentId,
    },
    CompleteStep {
        #[serde(default)]
        summary: Option<String>,
    },
    WriteArtifact {
        name: String,
        #[serde(default)]
        content: Option<String>,
        /// File to copy, absolute or relative to the agent's working directory.
        #[serde(default)]
        path: Option<String>,
    },
    SubmitVerdict {
        verdict: Verdict,
        #[serde(default)]
        points: Vec<String>,
        #[serde(default)]
        criteria: Vec<CriterionVerdict>,
    },
    ProposeTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
    },
    /// Starts a whole recipe inside the task, in its own worktree (see [`crate::runs`]).
    /// Returns at once. Supervisors only.
    StartRun {
        /// Unique in the caller's run: the same key gives the same run back.
        key: String,
        prompt: String,
        /// Absent: the key.
        #[serde(default)]
        title: Option<String>,
        /// Absent: the default one of the project.
        #[serde(default)]
        orchestration: Option<String>,
        /// A project linked to the task. Absent: the project of the caller.
        #[serde(default)]
        project: Option<String>,
        /// Empty: every repository of the caller, or of the other project.
        #[serde(default)]
        repos: Vec<String>,
        /// Artifacts of the caller copied into the run.
        #[serde(default)]
        inputs: Vec<String>,
    },
}

/// Names of the tools, as the MCP server exposes them.
pub const TOOL_NAMES: &[&str] = &[
    "ask_human",
    "request_permission",
    "run_check",
    "publish_document",
    "read_document",
    "update_item",
    "write_note",
    "read_notes",
    "report_progress",
    "send_message",
    "read_messages",
    "list_agents",
    "claim_file",
    "release_file",
    "spawn_agent",
    "create_worktree",
    "integrate_worktree",
    "wait_agent",
    "read_result",
    "stop_agent",
    "complete_step",
    "write_artifact",
    "submit_verdict",
    "propose_task",
    "start_run",
];

/// The HoneyPot tool called by `name`, if any: accepts the bare name and the
/// `mcp__honeypot__` / `honeypot__` prefixed forms used by harnesses.
pub fn engine_tool_name(name: &str) -> Option<&str> {
    let bare = name
        .strip_prefix("mcp__honeypot__")
        .or_else(|| name.strip_prefix("honeypot__"))
        .unwrap_or(name);
    TOOL_NAMES.contains(&bare).then_some(bare)
}

impl ToolRequest {
    /// Builds a request from a tool name and its JSON arguments.
    pub fn from_call(name: &str, input: serde_json::Value) -> Result<Self, ToolError> {
        let tool = engine_tool_name(name)
            .ok_or_else(|| ToolError::invalid(format!("unknown tool {name:?}")))?;
        let mut object = match input {
            serde_json::Value::Object(map) => map,
            serde_json::Value::Null => serde_json::Map::new(),
            other => {
                return Err(ToolError::invalid(format!(
                    "arguments must be an object, got {other}"
                )));
            }
        };
        object.insert("tool".into(), serde_json::Value::String(tool.to_owned()));
        serde_json::from_value(serde_json::Value::Object(object))
            .map_err(|e| ToolError::invalid(e.to_string()))
    }
}

/// What `integrate_worktree` did in one repository.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum RepoMerge {
    Merged {
        commit: String,
    },
    /// There was nothing to merge.
    UpToDate,
    /// Nothing changed in this repository: these files need a human or an agent.
    Conflict {
        files: Vec<String>,
    },
}

impl RepoMerge {
    pub fn is_done(&self) -> bool {
        !matches!(self, Self::Conflict { .. })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ToolResponse {
    /// Nothing to return.
    Ok,
    HumanAnswer {
        answer: HumanAnswer,
    },
    Permission {
        decision: PermissionDecision,
    },
    Check(CheckResult),
    Published(Published),
    Documents {
        documents: Vec<DocumentBrief>,
    },
    Document(DocumentExcerpt),
    Notes {
        content: String,
    },
    Messages {
        messages: Vec<AgentMail>,
    },
    MessageSent {
        recipients: Vec<AgentId>,
    },
    Agents {
        agents: Vec<AgentInfo>,
        /// Profiles the caller can create agents from.
        #[serde(default)]
        available: Vec<String>,
    },
    Claimed {
        /// Other agents that announced the same file (indicative, not a lock).
        also_claimed_by: Vec<AgentId>,
    },
    Spawned {
        agent: AgentId,
        /// The agent already existed (same `key`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
        /// Named worktree it works in, and its branch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worktree: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        branch: Option<String>,
        /// Other agents work in the same files.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    Integrated {
        /// Everything is merged and the worktree is gone.
        integrated: bool,
        branch: String,
        repos: BTreeMap<String, RepoMerge>,
    },
    Worktree {
        name: String,
        branch: String,
        /// The run already had it.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
        /// Folder of each repository.
        repos: BTreeMap<String, PathBuf>,
    },
    AgentResult {
        status: AgentStatus,
        result: Option<SubAgentResult>,
    },
    Stopped {
        agents: Vec<AgentId>,
    },
    Waited {
        results: Vec<SubAgentResult>,
    },
    ArtifactWritten {
        name: String,
        path: String,
        /// The document of the task it became (Markdown artifacts).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        document: Option<Published>,
        /// Why it did not become one. The artifact itself is written.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        warning: Option<String>,
    },
    RunStarted {
        run: AgentId,
        orchestration: String,
        /// The same in every repository of the run.
        branch: String,
        /// The caller's run already had it (same `key`).
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        existing: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolErrorCode {
    /// The execution or the agent is not live.
    NotFound,
    /// The caller's role does not allow this tool.
    Forbidden,
    InvalidInput,
    /// Allowed, but not now (e.g. `complete_step` while a sub-agent runs).
    Refused,
    Internal,
}

/// Error of a tool call (developer-facing message, English).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[error("{code:?}: {message}")]
pub struct ToolError {
    pub code: ToolErrorCode,
    pub message: String,
}

impl ToolError {
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::InvalidInput, message)
    }

    pub fn forbidden(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::Forbidden, message)
    }

    pub fn refused(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::Refused, message)
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::NotFound, message)
    }
}

impl From<honeypot_workspace::WorkspaceError> for ToolError {
    fn from(e: honeypot_workspace::WorkspaceError) -> Self {
        crate::error::EngineError::from(e).into()
    }
}

impl From<crate::error::EngineError> for ToolError {
    fn from(e: crate::error::EngineError) -> Self {
        use crate::error::EngineError as E;
        let code = match &e {
            E::InvalidArtifactName(_) | E::UnknownRepo(_) => ToolErrorCode::InvalidInput,
            E::UnknownExecution(_) | E::UnknownRequest(_) => ToolErrorCode::NotFound,
            E::UncommittedChanges(_) => ToolErrorCode::Refused,
            _ => ToolErrorCode::Internal,
        };
        Self::new(code, e.to_string())
    }
}

/// Entry point of the tools for the MCP adapter (and tests).
#[derive(Clone)]
pub struct EngineTools {
    services: Arc<Services>,
}

impl EngineTools {
    pub(crate) fn services(&self) -> Arc<Services> {
        Arc::clone(&self.services)
    }
}

impl fmt::Debug for EngineTools {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EngineTools").finish_non_exhaustive()
    }
}

impl EngineTools {
    pub(crate) fn new(services: Arc<Services>) -> Self {
        Self { services }
    }

    /// Executes one tool call.
    pub async fn call(
        &self,
        caller: &Caller,
        request: ToolRequest,
    ) -> Result<ToolResponse, ToolError> {
        let ctx = self
            .services
            .execution(&caller.execution)
            .ok_or_else(|| ToolError::not_found(format!("execution {}", caller.execution)))?;
        dispatch(&ctx, &caller.agent, request).await
    }

    /// Executes one tool call given as a name and JSON arguments; returns JSON.
    pub async fn call_json(
        &self,
        caller: &Caller,
        name: &str,
        input: serde_json::Value,
    ) -> Result<serde_json::Value, ToolError> {
        let request = ToolRequest::from_call(name, input)?;
        let response = self.call(caller, request).await?;
        serde_json::to_value(response)
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))
    }

    /// Information about the calling agent (what its session token stands for).
    pub fn whoami(&self, caller: &Caller) -> Result<AgentInfo, ToolError> {
        let ctx = self
            .services
            .execution(&caller.execution)
            .ok_or_else(|| ToolError::not_found(format!("execution {}", caller.execution)))?;
        ctx.with_agent(&caller.agent, |e| e.info.clone())
            .ok_or_else(|| ToolError::not_found(format!("agent {}", caller.agent)))
    }

    pub async fn ask_human(
        &self,
        caller: &Caller,
        question: &str,
    ) -> Result<HumanAnswer, ToolError> {
        match self
            .call(
                caller,
                ToolRequest::AskHuman {
                    question: question.to_owned(),
                    options: Vec::new(),
                },
            )
            .await?
        {
            ToolResponse::HumanAnswer { answer } => Ok(answer),
            other => Err(unexpected(other)),
        }
    }

    pub async fn write_artifact(
        &self,
        caller: &Caller,
        name: &str,
        content: &str,
    ) -> Result<(), ToolError> {
        self.call(
            caller,
            ToolRequest::WriteArtifact {
                name: name.to_owned(),
                content: Some(content.to_owned()),
                path: None,
            },
        )
        .await
        .map(|_| ())
    }

    pub async fn submit_verdict(
        &self,
        caller: &Caller,
        verdict: Verdict,
        points: Vec<String>,
    ) -> Result<(), ToolError> {
        self.call(
            caller,
            ToolRequest::SubmitVerdict {
                verdict,
                points,
                criteria: Vec::new(),
            },
        )
        .await
        .map(|_| ())
    }

    pub async fn spawn_agent(
        &self,
        caller: &Caller,
        agent: &str,
        prompt: &str,
        repo: Option<&str>,
    ) -> Result<AgentId, ToolError> {
        match self
            .call(
                caller,
                ToolRequest::SpawnAgent {
                    agent: agent.to_owned(),
                    prompt: prompt.to_owned(),
                    repo: repo.map(str::to_owned),
                    key: None,
                    label: None,
                    worktree: None,
                    items: Vec::new(),
                },
            )
            .await?
        {
            ToolResponse::Spawned { agent, .. } => Ok(agent),
            other => Err(unexpected(other)),
        }
    }

    pub async fn wait_agent(
        &self,
        caller: &Caller,
        agents: Vec<AgentId>,
    ) -> Result<Vec<SubAgentResult>, ToolError> {
        match self.call(caller, ToolRequest::WaitAgent { agents }).await? {
            ToolResponse::Waited { results } => Ok(results),
            other => Err(unexpected(other)),
        }
    }

    pub async fn complete_step(&self, caller: &Caller) -> Result<(), ToolError> {
        self.call(caller, ToolRequest::CompleteStep { summary: None })
            .await
            .map(|_| ())
    }

    pub async fn list_agents(&self, caller: &Caller) -> Result<Vec<AgentInfo>, ToolError> {
        match self.call(caller, ToolRequest::ListAgents).await? {
            ToolResponse::Agents { agents, .. } => Ok(agents),
            other => Err(unexpected(other)),
        }
    }
}

fn unexpected(response: ToolResponse) -> ToolError {
    ToolError::new(
        ToolErrorCode::Internal,
        format!("unexpected response {response:?}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tool_names_accept_mcp_prefixes() {
        assert_eq!(engine_tool_name("write_artifact"), Some("write_artifact"));
        assert_eq!(
            engine_tool_name("mcp__honeypot__complete_step"),
            Some("complete_step")
        );
        assert_eq!(engine_tool_name("Bash"), None);
    }

    #[test]
    fn requests_parse_from_name_and_arguments() {
        let r = ToolRequest::from_call(
            "write_artifact",
            serde_json::json!({"name": "plan.md", "content": "x"}),
        )
        .unwrap();
        assert_eq!(
            r,
            ToolRequest::WriteArtifact {
                name: "plan.md".into(),
                content: Some("x".into()),
                path: None
            }
        );
        assert_eq!(
            ToolRequest::from_call("list_agents", serde_json::Value::Null).unwrap(),
            ToolRequest::ListAgents
        );
        let err = ToolRequest::from_call("spawn_agent", serde_json::json!({})).unwrap_err();
        assert_eq!(err.code, ToolErrorCode::InvalidInput);
        // Round trip of a response.
        let json = serde_json::to_value(ToolResponse::Spawned {
            agent: AgentId::from("dev-2"),
            existing: false,
            worktree: None,
            branch: None,
            warning: None,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "spawned", "agent": "dev-2"})
        );
    }
}
