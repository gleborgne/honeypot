//! Types of the YAML files.
//!
//! `deny_unknown_fields` everywhere: a typo in a YAML file gives a clear error
//! instead of being silently ignored.

use std::collections::BTreeMap;

pub use crate::effort::Effort;
use honeypot_core::HarnessKind;
pub use honeypot_core::{McpServer, McpTransport, ToolSelection};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Common helpers
// ---------------------------------------------------------------------------

/// A single value or a list: `input: plan.md` ou `input: [plan.md, task.md]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(from = "OneOrManyRepr", into = "OneOrManyRepr")]
pub struct OneOrMany(pub Vec<String>);

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
enum OneOrManyRepr {
    One(String),
    Many(Vec<String>),
}

impl From<OneOrManyRepr> for OneOrMany {
    fn from(value: OneOrManyRepr) -> Self {
        match value {
            OneOrManyRepr::One(s) => Self(vec![s]),
            OneOrManyRepr::Many(v) => Self(v),
        }
    }
}

impl From<OneOrMany> for OneOrManyRepr {
    fn from(value: OneOrMany) -> Self {
        Self::Many(value.0)
    }
}

impl OneOrMany {
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }
}

// ---------------------------------------------------------------------------
// Agents (§5)
// ---------------------------------------------------------------------------

/// Agent definition: harness + model + instructions + skills + permissions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentDef {
    pub name: String,
    pub harness: HarnessKind,
    /// `harness: acp` only: the command that starts the agent, in one line (`goose acp`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    /// Effort level, if the harness supports it. The levels are those of the harness.
    #[serde(default)]
    pub effort: Option<Effort>,
    #[serde(default)]
    pub instructions: Option<String>,
    /// Skills given to the agent, by name: folders `skills/<name>/` (with a `SKILL.md`) of the
    /// project's home folder or of the root folder (the project's wins). Only these are
    /// installed, in the agent's session directory.
    #[serde(default)]
    pub skills: Vec<String>,
    /// Built-in tools available to the agent (availability, not approval: approval is
    /// `permissions`). HoneyPot's own MCP tools are always available.
    #[serde(default, skip_serializing_if = "ToolSelection::is_empty")]
    pub tools: ToolSelection,
    #[serde(default)]
    pub permissions: PermissionPolicy,
    /// Rules learned as "always for this agent" (§5). Added to `permissions`, never replacing them.
    #[serde(default, skip_serializing_if = "PermissionPolicy::is_empty")]
    pub learned_permissions: PermissionPolicy,
    /// Extra MCP servers (HoneyPot's own, `honeypot`, is always plugged in). Their tools are
    /// not pre-approved: calls go through the permission policy like any tool.
    #[serde(default)]
    pub mcp_servers: Vec<McpServer>,
    /// Fallback agent used when the quota is exhausted.
    #[serde(default)]
    pub fallback: Option<String>,
    /// Whether the harness loads the user's personal settings (default `true`: same as
    /// running it by hand). `false` leaves them out; for Claude Code only the repository's
    /// settings apply (`--setting-sources project,local`). Other harnesses have no
    /// equivalent yet and ignore it.
    #[serde(default = "default_true")]
    pub user_settings: bool,
}

fn default_true() -> bool {
    true
}

/// Permission policy. A missing field = unspecified (the next level decides).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PermissionPolicy {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edit_files: Option<PermissionRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_commands: Option<PermissionRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<PermissionRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete_files: Option<PermissionRule>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub git_push: Option<PermissionRule>,
}

impl PermissionPolicy {
    /// No field is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    /// The rules an agent runs with: `self`, then what "always" taught. Unlike
    /// [`Self::with_learned`], an unset `edit_files` counts as its default (free inside the
    /// workspace): learning about one file elsewhere must not take that away.
    #[must_use]
    pub fn taught(&self, learned: &Self) -> Self {
        let mut base = self.clone();
        if base.edit_files.is_none() && learned.edit_files.is_some() {
            base.edit_files = Some(PermissionRule::Mode(PermissionMode::Workspace));
        }
        base.with_learned(learned)
    }

    /// Adds learned rules on top of `self` (see [`PermissionRule::merge_learned`]).
    pub fn with_learned(&self, learned: &Self) -> Self {
        let merge = |base: &Option<PermissionRule>, l: &Option<PermissionRule>| match (base, l) {
            (base, None) => base.clone(),
            (None, Some(l)) => Some(l.clone()),
            (Some(base), Some(l)) => Some(base.merge_learned(l)),
        };
        Self {
            edit_files: merge(&self.edit_files, &learned.edit_files),
            run_commands: merge(&self.run_commands, &learned.run_commands),
            network: merge(&self.network, &learned.network),
            delete_files: merge(&self.delete_files, &learned.delete_files),
            git_push: merge(&self.git_push, &learned.git_push),
        }
    }

    /// Applies `other` on top of `self`: each field set in `other` wins.
    pub fn overlay(&self, other: &Self) -> Self {
        Self {
            edit_files: other.edit_files.clone().or_else(|| self.edit_files.clone()),
            run_commands: other
                .run_commands
                .clone()
                .or_else(|| self.run_commands.clone()),
            network: other.network.clone().or_else(|| self.network.clone()),
            delete_files: other
                .delete_files
                .clone()
                .or_else(|| self.delete_files.clone()),
            git_push: other.git_push.clone().or_else(|| self.git_push.clone()),
        }
    }
}

/// `allow` | `ask` | `deny` | `workspace`, or a list of allowed patterns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(untagged)]
pub enum PermissionRule {
    Mode(PermissionMode),
    Patterns(Vec<String>),
}

/// In a list of patterns: free inside the workspace, as [`PermissionMode::Workspace`].
pub const WORKSPACE_PATTERN: &str = "workspace";

impl PermissionRule {
    /// Merges a learned rule into this one:
    /// - `deny` is never loosened by a learned rule, and a learned `deny` always wins;
    /// - `allow` stays `allow`;
    /// - two pattern lists are united (sorted, without duplicates);
    /// - `workspace` stays, as a pattern next to the learned ones ([`WORKSPACE_PATTERN`]);
    /// - otherwise the learned rule replaces `ask` / `workspace` / a pattern list.
    #[must_use]
    pub fn merge_learned(&self, learned: &Self) -> Self {
        use PermissionMode::{Allow, Deny, Workspace};
        match (self, learned) {
            (_, Self::Mode(Deny)) | (Self::Mode(Deny), _) => Self::Mode(Deny),
            (Self::Mode(Allow), _) => Self::Mode(Allow),
            (Self::Patterns(a), Self::Patterns(b)) => {
                let mut all: Vec<String> = a.iter().chain(b).cloned().collect();
                all.sort();
                all.dedup();
                Self::Patterns(all)
            }
            (Self::Mode(Workspace), Self::Patterns(_)) => {
                Self::Patterns(vec![WORKSPACE_PATTERN.to_owned()]).merge_learned(learned)
            }
            (_, learned) => learned.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PermissionMode {
    Allow,
    Ask,
    Deny,
    /// Free inside the workspace, asks elsewhere.
    Workspace,
}

/// Override of an agent by an orchestration or a project. `tools` can be overridden like
/// `permissions` (it narrows what a step may use); `skills` and `mcp_servers` belong to the
/// agent's definition and are not overridable: use another agent.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentOverride {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub harness: Option<HarnessKind>,
    /// The command that starts the agent, when its harness is `acp`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effort: Option<Effort>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<PermissionPolicy>,
    /// Available built-in tools; each field set here wins over the lower levels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tools: Option<ToolSelection>,
}

// ---------------------------------------------------------------------------
// Projects (§4)
// ---------------------------------------------------------------------------

/// Content of `projects/<project>/project.yaml`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ProjectConfig {
    pub name: String,
    /// What the project is for, in one or two sentences.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default)]
    pub repos: Vec<RepoConfig>,
    /// Maximum number of agents active at the same time for this project.
    #[serde(default)]
    pub max_agents: Option<u32>,
    /// Project rules applying to every agent of the project.
    #[serde(default)]
    pub permissions: PermissionPolicy,
    /// Project rules for one agent, by agent name (harness, model, effort, permissions).
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub agents: BTreeMap<String, AgentOverride>,
    /// Rules learned as "always in this project" (§5). Added to the policies, never replacing them.
    #[serde(default, skip_serializing_if = "PermissionPolicy::is_empty")]
    pub learned_permissions: PermissionPolicy,
    /// Deprecated and ignored: agents start runs in the projects linked to the task (§8).
    /// Still accepted, like the next three, so that existing `project.yaml` files keep loading.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delegate_to: Vec<String>,
    /// Deprecated and ignored.
    #[serde(default, skip_serializing_if = "is_false")]
    pub delegate_auto_launch: bool,
    /// Orchestration of the runs that agents start in this project (`start_run`, §8) when
    /// they name none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_orchestration: Option<String>,
    /// Deprecated and ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_workstreams: Option<u32>,
    /// Deprecated and ignored.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_answer_timeout_minutes: Option<u32>,
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct RepoConfig {
    /// Short name, used by `workdir:` and the `repo` parameter of `spawn_agent`.
    pub name: String,
    pub path: String,
    /// Command run when each worktree is created (e.g. `npm install`).
    #[serde(default)]
    pub setup: Option<String>,
    /// Build / test commands, run through the MCP tool `run_check` (one at a time per repository).
    #[serde(default)]
    pub checks: BTreeMap<String, String>,
}

// ---------------------------------------------------------------------------
// Orchestrations (§7)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Orchestration {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    /// Input contract (artifacts expected from the parent).
    #[serde(default)]
    pub inputs: Vec<String>,
    /// Output contract (artifacts returned to the parent).
    #[serde(default)]
    pub outputs: Vec<String>,
    /// Maximum number of agents active at the same time inside this orchestration's own scope.
    #[serde(default)]
    pub max_agents: Option<u32>,
    /// Overrides of the agents used by this orchestration, by agent name
    /// ("child orchestration" level of the priority order, §5).
    #[serde(
        default,
        rename = "override",
        skip_serializing_if = "BTreeMap::is_empty"
    )]
    pub overrides: BTreeMap<String, AgentOverride>,
    pub steps: Vec<Step>,
}

/// The 6 step types.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Step {
    Agent(AgentStep),
    HumanGate(HumanGateStep),
    Supervised(SupervisedStep),
    Loop(LoopStep),
    Action(ActionStep),
    Orchestration(SubOrchestrationStep),
}

impl Step {
    pub fn id(&self) -> &str {
        match self {
            Self::Agent(s) => &s.id,
            Self::HumanGate(s) => &s.id,
            Self::Supervised(s) => &s.id,
            Self::Loop(s) => &s.id,
            Self::Action(s) => &s.id,
            Self::Orchestration(s) => &s.id,
        }
    }

    pub fn on_error(&self) -> &OnError {
        match self {
            Self::Agent(s) => &s.on_error,
            Self::HumanGate(s) => &s.on_error,
            Self::Supervised(s) => &s.on_error,
            Self::Loop(s) => &s.on_error,
            Self::Action(s) => &s.on_error,
            Self::Orchestration(s) => &s.on_error,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentStep {
    pub id: String,
    pub agent: String,
    #[serde(default, rename = "override")]
    pub override_: Option<Box<AgentOverride>>,
    #[serde(default)]
    pub input: OneOrMany,
    #[serde(default)]
    pub output: OneOrMany,
    /// Runs the agent directly in this repository (name declared in `project.yaml`).
    #[serde(default)]
    pub workdir: Option<String>,
    #[serde(default)]
    pub on_error: OnError,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct HumanGateStep {
    pub id: String,
    #[serde(default)]
    pub kind: GateKind,
    /// Artifacts shown to the user.
    #[serde(default)]
    pub show: OneOrMany,
    #[serde(default)]
    pub on_reject: OnReject,
    /// With `goto`: first go back to the checkpoint taken before the target step.
    #[serde(default)]
    pub rollback: bool,
    #[serde(default)]
    pub on_error: OnError,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GateKind {
    /// Review of a result → `To review` column.
    Review,
    /// Decision → `Waiting for your answer` column.
    #[default]
    Question,
}

/// `abort` ou `{ goto: <step_id> }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnReject {
    #[default]
    Abort,
    Goto(String),
}

/// `ask_human`, `{ retry: N }` ou `{ goto: <step_id> }`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum OnError {
    #[default]
    AskHuman,
    Retry(u32),
    Goto(String),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SupervisedStep {
    pub id: String,
    pub supervisor: String,
    #[serde(default)]
    pub allowed_agents: Vec<String>,
    #[serde(default)]
    pub max_agents: Option<u32>,
    #[serde(default)]
    pub input: OneOrMany,
    #[serde(default)]
    pub output: OneOrMany,
    #[serde(default)]
    pub on_error: OnError,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LoopStep {
    pub id: String,
    /// Required: a loop always has a limit.
    pub max_iterations: u32,
    #[serde(default)]
    pub exit: ExitMode,
    #[serde(default)]
    pub until: Vec<ExitCondition>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub on_error: OnError,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitMode {
    /// Exit as soon as one condition is met.
    #[default]
    Any,
    /// Exit when all conditions are met.
    All,
}

/// Loop exit condition, evaluated after each step of the loop.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ExitCondition {
    /// Verdict returned by `submit_verdict` (shorthand for `artifact`).
    Verdict { from: String, equals: String },
    /// A command succeeds (exit code 0).
    Command(String),
    /// A field of a structured artifact has a given value.
    Artifact {
        name: String,
        field: String,
        equals: serde_json::Value,
    },
    /// The user says "that's enough".
    Human,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ActionStep {
    pub id: String,
    pub action: ActionKind,
    /// Command for `run_command`.
    #[serde(default)]
    pub command: Option<String>,
    /// Target repository (name declared in `project.yaml`).
    #[serde(default)]
    pub repo: Option<String>,
    /// Names of the checks (`repos[].checks` of `project.yaml`) to run for `run_checks`;
    /// empty = every declared check.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<String>,
    #[serde(default)]
    pub input: OneOrMany,
    #[serde(default)]
    pub output: OneOrMany,
    #[serde(default)]
    pub on_error: OnError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ActionKind {
    GitPush,
    CreatePr,
    RunCommand,
    /// Runs the checks declared by the target repositories, one at a time per repository.
    RunChecks,
    Notify,
    /// Later.
    WaitCi,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SubOrchestrationStep {
    pub id: String,
    /// Name of the called orchestration.
    #[serde(rename = "use")]
    pub use_: String,
    /// Child inputs: `name in the child` → `parent artifact`.
    #[serde(default)]
    pub inputs: BTreeMap<String, String>,
    /// Overrides of the child's agents, by agent name.
    #[serde(default, rename = "override")]
    pub override_: BTreeMap<String, AgentOverride>,
    #[serde(default)]
    pub on_error: OnError,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_spec_example_orchestration() {
        let yaml = r#"
name: feature-standard
steps:
  - id: spec
    type: agent
    agent: analyst
    override: { harness: codex, model: gpt-5 }
    output: plan.md
  - id: validation-plan
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - id: implementation
    type: supervised
    supervisor: supervisor
    allowed_agents: [dev]
    max_agents: 4
    input: plan.md
    on_error: { retry: 2 }
  - id: review
    type: orchestration
    use: adversarial-review
    inputs: { plan: plan.md }
    override:
      reviewer: { model: opus }
  - id: retry-loop
    type: loop
    max_iterations: 3
    until:
      - verdict: { from: reviewer, equals: approved }
      - command: npm test
      - artifact: { name: ci_logs, field: status, equals: success }
      - human
    steps:
      - id: push
        type: action
        action: git_push
"#;
        let orch: Orchestration = serde_yaml_ng::from_str(yaml).unwrap();
        assert_eq!(orch.steps.len(), 5);
        let Step::HumanGate(gate) = &orch.steps[1] else {
            panic!("human_gate expected")
        };
        assert_eq!(gate.on_reject, OnReject::Goto("spec".into()));
        assert_eq!(orch.steps[2].on_error(), &OnError::Retry(2));
        let Step::Loop(l) = &orch.steps[4] else {
            panic!("loop expected")
        };
        assert_eq!(l.until.len(), 4);
        assert_eq!(l.until[3], ExitCondition::Human);
    }

    #[test]
    fn unknown_field_is_rejected() {
        let yaml = "id: a\ntype: agent\nagent: dev\nmodle: sonnet\n";
        let err = serde_yaml_ng::from_str::<Step>(yaml).unwrap_err();
        assert!(err.to_string().contains("modle"), "{err}");
    }

    #[test]
    fn parses_agent_definition() {
        let yaml = r#"
name: dev
harness: claude
model: sonnet
effort: medium
skills: [tdd]
permissions:
  edit_files: workspace
  run_commands: ["npm test", "cargo *"]
  git_push: deny
fallback: dev-codex
"#;
        let agent: AgentDef = serde_yaml_ng::from_str(yaml).unwrap();
        assert_eq!(agent.harness, HarnessKind::Claude);
        assert_eq!(
            agent.permissions.git_push,
            Some(PermissionRule::Mode(PermissionMode::Deny))
        );
        assert!(matches!(
            agent.permissions.run_commands,
            Some(PermissionRule::Patterns(_))
        ));
    }

    #[test]
    fn user_settings_defaults_to_true() {
        let agent: AgentDef = serde_yaml_ng::from_str("name: dev\nharness: claude\n").unwrap();
        assert!(agent.user_settings);
        let agent: AgentDef =
            serde_yaml_ng::from_str("name: dev\nharness: claude\nuser_settings: false\n").unwrap();
        assert!(!agent.user_settings);
    }

    #[test]
    fn learning_about_a_file_keeps_the_workspace_free() {
        let learned = PermissionPolicy {
            edit_files: Some(PermissionRule::Patterns(vec!["/tmp/*".into()])),
            ..Default::default()
        };
        let both = Some(PermissionRule::Patterns(vec![
            "/tmp/*".into(),
            WORKSPACE_PATTERN.into(),
        ]));
        let unset = PermissionPolicy::default();
        assert_eq!(unset.taught(&learned).edit_files, both);
        let set = PermissionPolicy {
            edit_files: Some(PermissionRule::Mode(PermissionMode::Workspace)),
            ..Default::default()
        };
        assert_eq!(set.taught(&learned).edit_files, both);
        // What is learned is written down as it is.
        assert_eq!(unset.with_learned(&learned), learned);
        assert!(unset.taught(&unset).is_empty());
    }

    #[test]
    fn permission_overlay_rightmost_wins() {
        let base = PermissionPolicy {
            network: Some(PermissionRule::Mode(PermissionMode::Ask)),
            git_push: Some(PermissionRule::Mode(PermissionMode::Deny)),
            ..Default::default()
        };
        let project = PermissionPolicy {
            network: Some(PermissionRule::Mode(PermissionMode::Allow)),
            ..Default::default()
        };
        let merged = base.overlay(&project);
        assert_eq!(
            merged.network,
            Some(PermissionRule::Mode(PermissionMode::Allow))
        );
        assert_eq!(
            merged.git_push,
            Some(PermissionRule::Mode(PermissionMode::Deny))
        );
    }
}
