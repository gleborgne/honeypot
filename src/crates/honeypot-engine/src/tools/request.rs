//! What a tool call asks for, and the names of the tools.

use honeypot_core::review_guide::PointVerdict;
use honeypot_core::{
    DocumentKind, DocumentQuestion, DocumentTry, HarnessKind, ItemSpec, ItemStatus, RunsOn,
    TaskUpdateKind,
};
use serde::{Deserialize, Serialize};

use crate::notes::NoteScope;

use super::{AgentId, CriterionVerdict, ToolError, Verdict};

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
        /// Every question left to the human. Absent: those still open stay.
        #[serde(default)]
        questions: Option<Vec<DocumentQuestion>>,
        /// Everything left to the human to try. Absent: those still open stay.
        #[serde(default)]
        tries: Option<Vec<DocumentTry>>,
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
    UpdateItems {
        items: Vec<ItemChange>,
    },
    WriteNote {
        topic: String,
        text: String,
        #[serde(default)]
        scope: NoteScope,
        /// Also shown to the human, in the thread of the task.
        #[serde(default)]
        for_human: Option<TaskUpdateKind>,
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
        /// The titles of all the steps, in order.
        #[serde(default)]
        steps: Vec<String>,
        #[serde(default)]
        result: Option<String>,
        /// What the agent calls itself.
        #[serde(default)]
        name: Option<String>,
    },
    SendMessage {
        /// Agent id, name of the only agent called so, or the id of a run of the task.
        to: String,
        text: String,
        /// The caller expects an answer or an action: the reader is woken up, and does not
        /// finish without having received it.
        #[serde(default)]
        needs_reply: bool,
        /// The request it answers.
        #[serde(default)]
        reply_to: Option<String>,
        /// Wait so long for the answer, two minutes at most. It is then a request.
        #[serde(default)]
        wait_seconds: Option<u32>,
        /// Tell the caller when no answer came after so long. It is then a request.
        #[serde(default)]
        reply_within: Option<u32>,
    },
    ReadMessages,
    ListAgents {
        /// Also say which models this harness offers.
        #[serde(default)]
        models_of: Option<HarnessKind>,
    },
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
        /// The caller can finish without it: its failure waits for the end of the others.
        #[serde(default)]
        optional: bool,
        /// The caller is woken up with its result, before the end of the others.
        #[serde(default)]
        early_result: bool,
        /// Once it succeeds, it leaves the lists of the user.
        #[serde(default)]
        worker: bool,
        /// `harness`, `model` and `effort`, instead of those of the profile.
        #[serde(flatten)]
        runs_on: RunsOn,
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
        /// The human chooses the version of each file where the merge stops.
        #[serde(default)]
        ask_human: bool,
    },
    WaitAgent {
        /// Empty: every agent the caller created and every run it started.
        #[serde(default)]
        agents: Vec<AgentId>,
        /// Until one of them ends, whose result the caller does not have yet.
        #[serde(default)]
        any: bool,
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
    /// The short hand-back of an agent another one created (see [`honeypot_core::HandBack`]).
    SubmitResult {
        #[serde(default)]
        done: Vec<String>,
        #[serde(default)]
        left: Vec<String>,
        #[serde(default)]
        risks: Vec<String>,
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
        /// See [`super::VerdictRecord::checked`].
        #[serde(default)]
        checked: Vec<PointVerdict>,
        /// Read by `remarks`, which says what is wrong with them.
        #[serde(default)]
        remarks: Vec<serde_json::Value>,
    },
    ProposeTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
    },
    /// Creates a task for later. Nothing starts (see [`crate::tasks`]).
    CreateTask {
        title: String,
        #[serde(default)]
        description: String,
        #[serde(default)]
        success_criteria: Vec<String>,
        /// Absent: the projects of the caller's task.
        #[serde(default)]
        project: Option<String>,
    },
    ListTasks {
        #[serde(default)]
        closed: bool,
    },
    ReadTask {
        /// Absent: the task of the caller.
        #[serde(default)]
        task: Option<String>,
    },
    AddTaskNote {
        task: String,
        text: String,
        #[serde(default)]
        topic: Option<String>,
    },
    ReadSettings,
    /// Proposes a fact to remember in the project: the human decides.
    ProposeMemory {
        fact: String,
    },
    SearchMemory {
        #[serde(default)]
        query: String,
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

/// One change of `update_items`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemChange {
    /// `<document>#<item>`.
    pub id: String,
    pub status: ItemStatus,
    #[serde(default)]
    pub note: Option<String>,
}

/// Names of the tools, as the MCP server exposes them.
pub const TOOL_NAMES: &[&str] = &[
    "ask_human",
    "request_permission",
    "run_check",
    "publish_document",
    "read_document",
    "update_item",
    "update_items",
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
    "submit_result",
    "write_artifact",
    "submit_verdict",
    "propose_task",
    "create_task",
    "list_tasks",
    "read_task",
    "add_task_note",
    "read_settings",
    "propose_memory",
    "search_memory",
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
