//! Progress, and the agents and runs that agents start, follow and stop.

use honeypot_core::HarnessKind;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReportProgressRequest {
    /// Number of the step you are starting, from 1.
    pub current: u32,
    /// What this step is, in a few words.
    #[serde(default)]
    pub step: Option<String>,
    /// Number of steps. Without it the human sees no progress bar: give your best estimate, you
    /// may change it later. Not needed with `steps`.
    #[serde(default)]
    pub total: Option<u32>,
    /// With your first call, and when your plan changes: the titles of all your steps, in order,
    /// a few words each. The human sees them as a list that ticks off as you move on.
    #[serde(default)]
    pub steps: Vec<String>,
    /// With your first call: a name for you, two to four words that say what you work on, in the
    /// language of the task (e.g. `Review screen`). The human sees it instead of your id.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnAgentRequest {
    /// Agent profile to launch: one of the `available_profiles` of `list_agents`.
    pub profile: String,
    /// Complete instructions for the new agent. It has no other context.
    pub task: String,
    /// Program that runs it, when it must not be that of the profile (`codex` for a GPT model,
    /// `antigravity` for Gemini, `claude` for Claude): one of the `available_harnesses` of
    /// `list_agents`. The model of the profile is then forgotten: give `model` too.
    #[serde(default)]
    pub harness: Option<HarnessKind>,
    /// Model, by the name its harness gives it (`models_of` in `list_agents`), when it must not
    /// be that of the profile.
    #[serde(default)]
    pub model: Option<String>,
    /// Effort level, by the name its harness gives it (e.g. `high`).
    #[serde(default)]
    pub effort: Option<String>,
    /// Short name shown to the human (e.g. `query audit`).
    #[serde(default)]
    pub name: Option<String>,
    /// Short slug, unique among the agents you create (e.g. `query-audit`): calling again
    /// with the same key returns the existing agent instead of creating another one.
    #[serde(default)]
    pub key: Option<String>,
    /// Optional repository: the agent starts directly in that repository (or its worktree).
    #[serde(default)]
    pub repo: Option<String>,
    /// Where it works: `same` (default), the same files as you; `new`, its own copy of the
    /// code (a git worktree on its own branch) starting from your last commit; or the name
    /// of a worktree made with `create_worktree`.
    #[serde(default)]
    pub worktree: Option<String>,
    /// Items of the documents of the task it is in charge of (e.g. `cache-audit#F1`): they
    /// become `doing`, and the agent is told to report on each one.
    #[serde(default)]
    pub items: Vec<String>,
    /// True when you can finish your work without this agent: its failure is then told with
    /// the results of the others, instead of at once.
    #[serde(default)]
    pub optional: bool,
    /// True when you can use its result while your other agents still work: you are woken up
    /// with it as soon as it ends, instead of when they have all ended.
    #[serde(default)]
    pub early_result: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SpawnAgentResponse {
    pub agent_id: String,
    /// True when an agent with this `key` already existed: nothing was created.
    #[serde(default)]
    pub existing: bool,
    /// Named worktree it works in, if any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Branch holding its commits: `integrate_worktree` merges it once the agent has finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Set when other agents already work in the same files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadResultRequest {
    /// Id returned by `spawn_agent` or `start_run`.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ReadResultResponse {
    /// `queued`, `running`, `asleep`, `succeeded` or `failed`.
    pub status: String,
    /// The agent's final report (or why it failed), once it has finished.
    #[serde(default)]
    pub result: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StopAgentRequest {
    /// Id of an agent you created, directly or through another agent, or of a run you started.
    pub agent_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StopAgentResponse {
    /// Every agent that was stopped (empty when it had already finished).
    pub stopped: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WaitAgentRequest {
    /// Id returned by `spawn_agent` or `start_run`.
    #[serde(default)]
    pub agent_id: Option<String>,
    /// Instead of `agent_id`: wait for the first of these agents to finish. Call again with
    /// `remaining` for the next one.
    #[serde(default)]
    pub any: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct WaitAgentResponse {
    /// Final status of the agent: `done` or `failed`. `running`: it still works, the wait
    /// ended because of `failed_meanwhile` or `requests`, here or in another `wait_agent` you
    /// called at the same time. Call again to go on waiting. `read`: other calls gave you the
    /// results of all these agents.
    pub status: String,
    /// With `any`: the agent that finished.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<String>,
    /// The agent's final report, if any.
    #[serde(default)]
    pub result: Option<String>,
    /// With `any`: the agents whose result you do not have yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remaining: Vec<String>,
    /// Other agents of yours that failed while you were waiting.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed_meanwhile: Vec<FailedAgent>,
    /// Requests of other agents: answer them with `send_message`, one of them may be the agent
    /// you wait for.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub requests: Vec<super::AgentMessage>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FailedAgent {
    pub agent_id: String,
    /// Why it failed, when known.
    #[serde(default)]
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartRunRequest {
    /// Short slug naming the run (e.g. `website`), unique in your own run: calling again with
    /// the same key returns the same run, or a new one if it had failed.
    pub key: String,
    /// Complete instructions for the run. Its agents have no other context, except `inputs`.
    pub prompt: String,
    /// Title shown to the human. Default: the key.
    #[serde(default)]
    pub title: Option<String>,
    /// Orchestration to run. Default: the usual one of the project.
    #[serde(default)]
    pub orchestration: Option<String>,
    /// Another project linked to the task. Default: yours.
    #[serde(default)]
    pub project: Option<String>,
    /// Repositories the run works in. Default: yours, or all of those of `project`.
    #[serde(default)]
    pub repos: Vec<String>,
    /// Names of artifacts of YOUR run to copy into the new one.
    #[serde(default)]
    pub inputs: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct StartRunResponse {
    /// Id of the run: give it to `wait_agent`, `read_result`, `stop_agent` or `send_message`
    /// like the id of an agent.
    pub run_id: String,
    pub orchestration: String,
    /// Branch holding its commits, in every repository: `git merge` it once the run is over.
    pub branch: String,
    /// True when a run with this `key` already existed: nothing was started.
    #[serde(default)]
    pub existing: bool,
}
