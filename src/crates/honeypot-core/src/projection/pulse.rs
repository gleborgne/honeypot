//! What an agent does right now, read from the events it leaves anyway: nobody asks it.
//!
//! Facts only, no sentence and no guess. A call is an attempt until its result comes; several
//! calls may run at once; a tool nobody knows stays visible as such. The lists are bounded and
//! say when they dropped something.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::tracking::{Tracking, tells_progress};
use super::{ExecutionState, PendingKind};
use crate::event::{AgentOutOfCredit, BackgroundCommandChanged, ExecutionEvent};
use crate::{AgentRunStatus, BackgroundCommand, BackgroundKind, BackgroundStatus, ExecutionStatus};

/// Most running actions kept for one agent; the others are only counted.
const MAX_ACTIONS: usize = 32;
/// Most files kept for one agent, the latest ones.
const MAX_FILES: usize = 10;
/// Longest target of an action, in characters.
const TARGET_CHARS: usize = 200;
/// Most agents one call waits for.
const MAX_WAITED: usize = 64;

/// The kind of work a tool call shows. Reading is no proof of understanding, and a command is
/// `Unknown`: its text does not say what it is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    Exploring,
    Editing,
    /// A check declared by the project, and nothing else.
    Checking,
    Coordinating,
    Waiting,
    Unknown,
}

impl Activity {
    /// From the name of a tool, as the harness adapters write it.
    pub(super) fn of_tool(tool: &str) -> Self {
        let lower = bare(tool).to_ascii_lowercase();
        match lower.as_str() {
            "read" | "glob" | "grep" | "ls" | "read_file" | "read_artifact" | "notebookread"
            | "webfetch" | "websearch" | "web_fetch" | "web_search" | "codesearch"
            | "read_document" | "read_notes" | "list_tasks" | "read_task" | "read_settings"
            | "search_memory" => Self::Exploring,
            "write" | "edit" | "multiedit" | "notebookedit" | "write_file" | "delete"
            | "apply_patch" => Self::Editing,
            "run_check" => Self::Checking,
            "ask_human" | "request_permission" | "wait_agent" => Self::Waiting,
            "send_message" | "read_messages" | "list_agents" | "spawn_agent" | "read_result"
            | "stop_agent" | "report_progress" | "publish_document" | "update_item"
            | "update_items" | "write_note" | "claim_file" | "release_file" | "create_worktree"
            | "integrate_worktree" | "start_run" | "propose_task" | "create_task"
            | "add_task_note" | "propose_memory" | "submit_verdict" | "complete_step"
            | "submit_result" | "write_artifact" | "todowrite" | "taskcreate" | "taskupdate" => {
                Self::Coordinating
            }
            _ => Self::Unknown,
        }
    }

    /// Whether a call of this tool may change files: all those not known to leave them alone.
    pub(crate) fn may_write(tool: &str) -> bool {
        bare(tool) == "integrate_worktree"
            || matches!(
                Self::of_tool(tool),
                Self::Editing | Self::Checking | Self::Unknown
            )
    }

    /// Whether the call runs a command: what that one writes is not told.
    pub(crate) fn is_command(tool: &str, input: &Value) -> bool {
        match Self::of_tool(tool) {
            Self::Checking => true,
            Self::Unknown => input.get("command").is_some(),
            _ => false,
        }
    }
}

/// The name of a tool of HoneyPot without the prefix of its MCP server. The tools of the other
/// servers keep theirs: `mcp__other__read` is not our `read`.
pub(super) fn bare(tool: &str) -> &str {
    tool.strip_prefix("mcp__honeypot__")
        .or_else(|| tool.strip_prefix("honeypot__"))
        .unwrap_or(tool)
}

/// A tool call without its result yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenAction {
    /// Harness id of the call. Empty: its harness gives none.
    pub call: String,
    pub tool: String,
    pub activity: Activity,
    /// The file, the command, the check…: the first line of it, shortened. Whole for a file it
    /// writes: its path says which one it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    /// The agents the call waits for, when it names them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
    /// What the agent says its command is for, shortened. Only some harnesses ask for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
    pub started_at: Timestamp,
    pub seq: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileOutcome {
    /// The call was made, nothing says that it worked.
    Attempted,
    Confirmed,
    Failed,
}

/// A file the agent wrote or tried to write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TouchedFile {
    pub path: String,
    pub outcome: FileOutcome,
    pub at: Timestamp,
}

/// The result of a `run_check` of HoneyPot.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub name: String,
    pub passed: bool,
    pub at: Timestamp,
}

/// Where the declared plan of an agent comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanSource {
    /// The to-do list of its harness.
    Native,
    /// `report_progress`.
    Report,
}

/// The plan an agent declared: what it says, not what was seen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlanTrack {
    pub source: PlanSource,
    /// How many times it changed, starting at 1.
    pub revision: u32,
    pub changed_at: Timestamp,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentPulse {
    /// The last thing it did, whatever it is, and its place in the journal.
    #[serde(default)]
    pub seen_at: Option<Timestamp>,
    #[serde(default)]
    pub seen_seq: u64,
    /// Its last accepted report, even one that changed nothing.
    #[serde(default)]
    pub reported_at: Option<Timestamp>,
    /// Its last result: a file written, a check that ended, an artifact.
    #[serde(default)]
    pub outcome_at: Option<Timestamp>,
    /// When its status last changed.
    #[serde(default)]
    pub status_since: Option<Timestamp>,
    /// Its running actions, oldest first.
    #[serde(default)]
    pub actions: Vec<OpenAction>,
    /// The last action that ended.
    #[serde(default)]
    pub last_action: Option<OpenAction>,
    /// Running actions not in the list.
    #[serde(default)]
    pub more_actions: u32,
    /// The files it touched last, latest last.
    #[serde(default)]
    pub files: Vec<TouchedFile>,
    /// Files were left out of the list.
    #[serde(default)]
    pub more_files: bool,
    #[serde(default)]
    pub check: Option<CheckResult>,
    #[serde(default)]
    pub plan: Option<PlanTrack>,
    /// How often it says where it is.
    #[serde(default)]
    pub tracking: Tracking,
    /// Its harness does not number its calls: when they end is not known.
    #[serde(default)]
    pub partial: bool,
    /// What the human may answer to its last turn, as its harness guesses it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl AgentPulse {
    /// Folds an event of this agent. What a human sent it is not one.
    pub(super) fn apply(&mut self, event: &ExecutionEvent, seq: u64, ts: Timestamp) {
        self.seen_at = Some(ts);
        self.seen_seq = seq;
        // A call without id lasts until the agent does anything else.
        self.actions.retain(|a| !a.call.is_empty());
        match event {
            ExecutionEvent::ToolCall {
                tool,
                input,
                call_id,
                ..
            } => {
                if !tells_progress(tool) {
                    self.tracking.acted(ts);
                } else if call_id.is_none() {
                    // No result will come to confirm it.
                    self.tracking.told(ts);
                }
                self.called(tool, input, call_id.as_deref(), seq, ts);
            }
            ExecutionEvent::ToolResult {
                call_id,
                output,
                is_error,
                ..
            } => self.answered(call_id, output, *is_error, ts),
            ExecutionEvent::BackgroundCommandChanged(changed) => {
                self.background(&changed.command, seq, ts);
            }
            ExecutionEvent::AgentProgress { progress, .. } => {
                self.reported_at = Some(ts);
                self.tracking.told(ts);
                if progress.current > 0 {
                    self.tracking.reported_step();
                }
                self.plan = Some(PlanTrack {
                    source: if progress.steps.is_empty() {
                        PlanSource::Report
                    } else {
                        PlanSource::Native
                    },
                    revision: self.plan.map_or(0, |p| p.revision) + 1,
                    changed_at: ts,
                });
            }
            ExecutionEvent::AgentPlanReset { .. } => {
                self.tracking.end_turn();
                self.tracking.by_request = true;
                self.tracking.quiet_actions = 0;
                self.tracking.quiet_since = None;
                self.plan = None;
                self.reported_at = None;
            }
            ExecutionEvent::AgentStatusChanged { status, .. } => {
                self.status_since = Some(ts);
                if !status.is_live() {
                    self.tracking.end_turn();
                }
                // An agent which sleeps, waits or is over runs no tool.
                if *status != AgentRunStatus::Running {
                    self.close();
                }
            }
            // No call outlives its turn or its process.
            ExecutionEvent::AgentTurnCompleted { .. }
            | ExecutionEvent::AgentTurnStopped { .. }
            | ExecutionEvent::AgentSessionStarted { .. } => {
                self.tracking.end_turn();
                self.close();
            }
            ExecutionEvent::AgentError { .. } => self.close(),
            _ => {}
        }
    }

    /// The process of the agent is gone.
    pub(super) fn ended(&mut self, ts: Timestamp) {
        self.status_since = Some(ts);
        self.tracking.end_turn();
        self.close();
    }

    fn close(&mut self) {
        self.actions.clear();
        self.more_actions = 0;
    }

    fn called(&mut self, tool: &str, input: &Value, call: Option<&str>, seq: u64, ts: Timestamp) {
        let activity = Activity::of_tool(tool);
        let target = match activity {
            Activity::Editing => target_of(input).map(str::to_owned),
            _ => target_of(input).map(shortened),
        };
        if activity == Activity::Editing
            && let Some(path) = &target
        {
            self.touched(path, FileOutcome::Attempted, ts);
        }
        // Its harness does not number its calls. Only a wait says why nothing follows.
        let call = call.unwrap_or_default();
        if call.is_empty() {
            self.partial = true;
            if activity != Activity::Waiting {
                return;
            }
        }
        if self.actions.len() >= MAX_ACTIONS {
            self.more_actions += 1;
            return;
        }
        self.actions.push(OpenAction {
            call: call.to_owned(),
            tool: tool.to_owned(),
            activity,
            target,
            agents: waited_for(tool, input),
            purpose: purpose_of(input),
            started_at: ts,
            seq,
        });
    }

    /// A background command is an action until it ends: its call has a result at once.
    fn background(&mut self, command: &BackgroundCommand, seq: u64, ts: Timestamp) {
        let known = self.actions.iter().position(|a| a.call == command.id);
        match (command.status, known) {
            (BackgroundStatus::Running, None) => {
                let tool = match command.kind {
                    BackgroundKind::Command => "Bash",
                    BackgroundKind::Agent => "Agent",
                };
                let input = serde_json::json!({ "command": command.description });
                self.called(tool, &input, Some(&command.id), seq, ts);
            }
            (BackgroundStatus::Running, Some(_)) => {}
            (_, Some(at)) => {
                self.actions.remove(at);
            }
            (_, None) => self.more_actions = self.more_actions.saturating_sub(1),
        }
    }

    fn answered(&mut self, call: &str, output: &Value, failed: bool, ts: Timestamp) {
        let Some(at) = self.actions.iter().position(|a| a.call == call) else {
            self.more_actions = self.more_actions.saturating_sub(1);
            return;
        };
        let action = self.actions.remove(at);
        if !failed && tells_progress(&action.tool) {
            self.tracking.told(ts);
        } else {
            self.last_action = Some(action.clone());
        }
        match (action.activity, action.target) {
            (Activity::Editing, Some(path)) => {
                let outcome = if failed {
                    FileOutcome::Failed
                } else {
                    self.outcome_at = Some(ts);
                    FileOutcome::Confirmed
                };
                self.touched(&path, outcome, ts);
            }
            // A check that could not run says nothing about the code.
            (Activity::Checking, name) if !failed => {
                if let Some(passed) = passed(output) {
                    self.outcome_at = Some(ts);
                    self.check = Some(CheckResult {
                        name: name.unwrap_or_default(),
                        passed,
                        at: ts,
                    });
                }
            }
            _ if !failed => match bare(&action.tool) {
                "report_progress" => self.reported_at = Some(ts),
                "write_artifact" | "publish_document" | "update_item" | "update_items"
                | "submit_verdict" | "integrate_worktree" => self.outcome_at = Some(ts),
                _ => {}
            },
            _ => {}
        }
    }

    fn touched(&mut self, path: &str, outcome: FileOutcome, ts: Timestamp) {
        let before = self
            .files
            .iter()
            .position(|f| f.path == path)
            .map(|at| self.files.remove(at).outcome);
        // The file was changed: a later attempt, even a failed one, does not undo that.
        let outcome = match before {
            Some(FileOutcome::Confirmed) => FileOutcome::Confirmed,
            _ => outcome,
        };
        if self.files.len() >= MAX_FILES {
            self.files.remove(0);
            self.more_files = true;
        }
        self.files.push(TouchedFile {
            path: path.to_owned(),
            outcome,
            at: ts,
        });
    }
}

/// What a call acts on, from the usual names of its arguments: its first line.
pub(super) fn target_of(input: &Value) -> Option<&str> {
    let text = [
        "file_path",
        "notebook_path",
        "path",
        "command",
        "check",
        "pattern",
        "url",
        "query",
        "name",
        "agent",
        "to",
    ]
    .iter()
    .find_map(|key| input.get(*key).and_then(Value::as_str))?;
    first_line(text)
}

/// Why a command runs, in the words of its agent. The `description` of another tool is about
/// something else: what it creates, whom it calls.
fn purpose_of(input: &Value) -> Option<String> {
    input.get("command")?;
    first_line(input.get("description")?.as_str()?).map(shortened)
}

/// The agents a `wait_agent` names.
fn waited_for(tool: &str, input: &Value) -> Vec<String> {
    if bare(tool) != "wait_agent" {
        return Vec::new();
    }
    let any = input.get("any").and_then(Value::as_array);
    let named = input
        .get("agent_id")
        .into_iter()
        .chain(any.into_iter().flatten());
    let names = named.filter_map(Value::as_str).map(str::trim);
    let names = names.filter(|name| !name.is_empty());
    names.take(MAX_WAITED).map(str::to_owned).collect()
}

fn first_line(text: &str) -> Option<&str> {
    text.lines().map(str::trim).find(|l| !l.is_empty())
}

fn shortened(line: &str) -> String {
    let mut out: String = line.chars().take(TARGET_CHARS).collect();
    if line.chars().count() > TARGET_CHARS {
        out.push('…');
    }
    out
}

/// The `passed` of the answer of `run_check`: an object, its JSON text (whose end may have been
/// cut), or a list of contents holding that text.
pub(super) fn passed(output: &Value) -> Option<bool> {
    match output {
        Value::Object(map) => map
            .get("passed")
            .and_then(Value::as_bool)
            .or_else(|| map.get("text").and_then(passed)),
        Value::Array(parts) => parts.iter().find_map(passed),
        Value::String(text) => match serde_json::from_str::<Value>(text) {
            Ok(Value::String(_)) => None,
            Ok(value) => passed(&value),
            Err(_) => {
                let rest = text.trim_start().strip_prefix('{')?.trim_start();
                let rest = rest.strip_prefix("\"passed\"")?.trim_start();
                let rest = rest.strip_prefix(':')?.trim_start();
                match () {
                    () if rest.starts_with("true") => Some(true),
                    () if rest.starts_with("false") => Some(false),
                    () => None,
                }
            }
        },
        _ => None,
    }
}

/// The agent an event tells about, when the event is something this agent did.
pub(super) fn doer(event: &ExecutionEvent) -> Option<&str> {
    match event {
        ExecutionEvent::AgentMessage { agent, .. }
        | ExecutionEvent::AgentImages { agent, .. }
        | ExecutionEvent::ToolCall { agent, .. }
        | ExecutionEvent::ToolResult { agent, .. }
        | ExecutionEvent::AgentTurnCompleted { agent, .. }
        | ExecutionEvent::AgentTurnStopped { agent, .. }
        | ExecutionEvent::ConversationCompacted { agent, .. }
        | ExecutionEvent::BackgroundCommandChanged(BackgroundCommandChanged { agent, .. })
        | ExecutionEvent::AgentError { agent, .. }
        | ExecutionEvent::AgentSessionStarted { agent, .. }
        | ExecutionEvent::AgentOutOfCredit(AgentOutOfCredit { agent, .. })
        | ExecutionEvent::AgentRegistered { agent, .. }
        | ExecutionEvent::AgentStatusChanged { agent, .. }
        | ExecutionEvent::AgentProgress { agent, .. }
        | ExecutionEvent::AgentPlanReset { agent, .. } => Some(agent),
        _ => None,
    }
}

/// What a live agent is known to wait for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitReason {
    /// The answer to its question.
    Human,
    Permission,
    /// The agents it created.
    Children,
    /// The next message of the human, who stopped its turn.
    Message,
    SignIn,
    /// A free place.
    Slot,
    /// The quota of its harness.
    Quota,
    /// The execution is paused.
    Paused,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentWait {
    pub reason: WaitReason,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<Timestamp>,
    /// The agents it waits for ([`WaitReason::Children`]).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<String>,
}

impl ExecutionState {
    /// What the agent `id` waits for; `None` when it works, is over, or nothing says why it is
    /// still.
    pub fn agent_wait(&self, id: &str) -> Option<AgentWait> {
        let track = self.agents.get(id)?;
        if !track.status.is_live() {
            return None;
        }
        let wait = |reason, since| {
            Some(AgentWait {
                reason,
                since,
                agents: Vec::new(),
            })
        };
        // What it asked for comes first: only the human can end that.
        let asked = self
            .pending
            .values()
            .filter_map(|p| match &p.kind {
                PendingKind::Permission { agent, .. } if agent == id => {
                    Some((p.requested_at, WaitReason::Permission))
                }
                PendingKind::Human {
                    agent: Some(agent), ..
                } if agent == id => Some((p.requested_at, WaitReason::Human)),
                _ => None,
            })
            .min_by_key(|(at, _)| *at);
        if let Some((at, reason)) = asked {
            return wait(reason, Some(at));
        }
        let since = track.pulse.status_since;
        let children = |since| {
            let mut agents: Vec<String> = self
                .agents
                .iter()
                .filter(|(_, a)| a.parent.as_deref() == Some(id) && a.status.is_live())
                .map(|(id, _)| id.clone())
                .collect();
            agents.sort();
            Some(AgentWait {
                reason: WaitReason::Children,
                since,
                agents,
            })
        };
        match track.status {
            AgentRunStatus::Asleep => return children(since),
            AgentRunStatus::WaitingMessage => return wait(WaitReason::Message, since),
            AgentRunStatus::WaitingSignIn => return wait(WaitReason::SignIn, since),
            _ => {}
        }
        match self.lifecycle {
            ExecutionStatus::PausedQuota => return wait(WaitReason::Quota, None),
            ExecutionStatus::Paused if track.status == AgentRunStatus::Queued => {
                return wait(WaitReason::Paused, None);
            }
            _ => {}
        }
        if track.status == AgentRunStatus::Queued {
            return wait(WaitReason::Slot, since);
        }
        let waits = track.pulse.actions.iter();
        let waits: Vec<&OpenAction> = waits.filter(|a| bare(&a.tool) == "wait_agent").collect();
        let mut wait = children(Some(waits.last()?.started_at))?;
        // It said for whom: its other agents do not hold it.
        if waits.iter().all(|a| !a.agents.is_empty()) {
            let live = |id: &&String| self.agents.get(*id).is_some_and(|a| a.status.is_live());
            let named = waits.iter().flat_map(|a| &a.agents);
            wait.agents = named.filter(live).cloned().collect();
            wait.agents.sort();
            wait.agents.dedup();
        }
        Some(wait)
    }
}

#[cfg(test)]
mod tests;
