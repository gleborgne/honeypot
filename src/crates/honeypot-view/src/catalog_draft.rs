//! Drafts of the agent and orchestration editors, without any UI.
//!
//! An editor shows one file in two views: a form and the raw YAML. Both edit the same draft:
//! - form → YAML renders the typed definition onto the current text with the root folder
//!   writer's targeted patch ([`render`]): unchanged top-level keys keep their text and comments;
//! - YAML → form parses the text into the typed model ([`parse_agent`], [`parse_orchestration`]);
//!   text that does not parse keeps the editor on the YAML view, with the reason.
//!
//! The model types are `honeypot-config`'s, so the form can only produce what the service
//! accepts, and every field the form does not show travels untouched in the typed value.

use std::path::Path;

use honeypot_config::model::{
    ActionKind, ActionStep, AgentDef, AgentStep, GateKind, HumanGateStep, LoopStep, OnError,
    OnReject, OneOrMany, Orchestration, PermissionMode, PermissionPolicy, PermissionRule, Step,
    SubOrchestrationStep, SupervisedStep,
};
use honeypot_config::writer;
use honeypot_core::HarnessKind;
use serde::Serialize;
use serde::de::DeserializeOwned;

use honeypot_client::config::AgentDraft;

/// A problem found in the text by the app itself (before the service sees it).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalProblem {
    /// Translated in the app's language.
    pub message: String,
    /// 1-based, when known.
    pub line: Option<u32>,
    pub column: Option<u32>,
}

fn parse<T: DeserializeOwned>(text: &str) -> Result<T, LocalProblem> {
    writer::parse_text::<T>(Path::new("draft.yaml"), text).map_err(|located| LocalProblem {
        message: located.diagnostic.message(),
        line: located.line.and_then(|l| u32::try_from(l).ok()),
        column: located.column.and_then(|c| u32::try_from(c).ok()),
    })
}

pub fn parse_agent(text: &str) -> Result<AgentDef, LocalProblem> {
    parse(text)
}

pub fn parse_orchestration(text: &str) -> Result<Orchestration, LocalProblem> {
    parse(text)
}

/// The YAML of `value` written onto `old`: only the top-level keys that changed are rewritten.
///
/// The value goes through its JSON shape first: serialized directly, an enum inside a tagged
/// step (`on_reject: {goto: x}`) comes out as a YAML tag (`!goto x`) that does not read back.
pub fn render<T>(old: &str, value: &T) -> String
where
    T: Serialize + DeserializeOwned + PartialEq,
{
    let reads_back = |text: &String| serde_yaml_ng::from_str::<T>(text).is_ok_and(|v| v == *value);
    let plain = serde_json::to_value(value)
        .ok()
        .and_then(|json| serde_yaml_ng::to_value(json).ok());
    plain
        .and_then(|plain| writer::render_document(Some(old), &plain).ok())
        .filter(reads_back)
        .or_else(|| {
            writer::render_document(Some(old), value)
                .ok()
                .filter(reads_back)
        })
        .unwrap_or_else(|| serde_yaml_ng::to_string(value).unwrap_or_else(|_| old.to_owned()))
}

/// The text has comments that a form save may rewrite (the schema header line aside: the
/// writer always keeps it).
pub fn has_comments(text: &str) -> bool {
    text.lines().any(|line| {
        let t = line.trim_start();
        t.starts_with('#') && !t.starts_with(writer::SCHEMA_HEADER)
    })
}

/// Whether `name` can be a file name of the root folder.
pub fn is_valid_name(name: &str) -> bool {
    writer::is_valid_name(name)
}

/// A list typed as text: separated by commas or new lines.
pub fn split_list(text: &str) -> Vec<String> {
    text.split([',', '\n'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

pub fn join_list<S: AsRef<str>>(items: &[S]) -> String {
    items
        .iter()
        .map(AsRef::as_ref)
        .collect::<Vec<_>>()
        .join(", ")
}

/// The typed definition as the client's draft (what `save_agent` sends).
pub fn agent_to_draft(def: &AgentDef) -> AgentDraft {
    serde_json::to_value(def)
        .and_then(serde_json::from_value)
        .unwrap_or_default()
}

// ---------------------------------------------------------------- agents

/// Harnesses offered by the form, in the order of the spec (`fake` only when already set).
pub const HARNESSES: [HarnessKind; 6] = [
    HarnessKind::Claude,
    HarnessKind::Codex,
    HarnessKind::Antigravity,
    HarnessKind::Opencode,
    HarnessKind::Pi,
    HarnessKind::Acp,
];

/// What a permission category says, as the form offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PermissionChoice {
    /// Not set: the project or HoneyPot's default decides.
    Unset,
    Ask,
    Allow,
    Deny,
    Workspace,
    /// Only the listed patterns.
    Patterns,
}

pub const PERMISSION_CHOICES: [PermissionChoice; 6] = [
    PermissionChoice::Unset,
    PermissionChoice::Ask,
    PermissionChoice::Allow,
    PermissionChoice::Workspace,
    PermissionChoice::Patterns,
    PermissionChoice::Deny,
];

impl PermissionChoice {
    pub fn of(rule: Option<&PermissionRule>) -> (Self, Vec<String>) {
        match rule {
            None => (Self::Unset, Vec::new()),
            Some(PermissionRule::Mode(PermissionMode::Ask)) => (Self::Ask, Vec::new()),
            Some(PermissionRule::Mode(PermissionMode::Allow)) => (Self::Allow, Vec::new()),
            Some(PermissionRule::Mode(PermissionMode::Deny)) => (Self::Deny, Vec::new()),
            Some(PermissionRule::Mode(PermissionMode::Workspace)) => (Self::Workspace, Vec::new()),
            Some(PermissionRule::Patterns(p)) => (Self::Patterns, p.clone()),
        }
    }

    pub fn rule(self, patterns: Vec<String>) -> Option<PermissionRule> {
        Some(match self {
            Self::Unset => return None,
            Self::Ask => PermissionRule::Mode(PermissionMode::Ask),
            Self::Allow => PermissionRule::Mode(PermissionMode::Allow),
            Self::Deny => PermissionRule::Mode(PermissionMode::Deny),
            Self::Workspace => PermissionRule::Mode(PermissionMode::Workspace),
            Self::Patterns => PermissionRule::Patterns(patterns),
        })
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Unset => "ui.catalog.perm.unset",
            Self::Ask => "ui.catalog.perm.ask",
            Self::Allow => "ui.catalog.perm.allow",
            Self::Deny => "ui.catalog.perm.deny",
            Self::Workspace => "ui.catalog.perm.workspace",
            Self::Patterns => "ui.catalog.perm.patterns",
        }
    }
}

/// The rule of one category (see [`honeypot_client::config::PERMISSION_CATEGORIES`]).
pub fn policy_rule<'a>(policy: &'a PermissionPolicy, category: &str) -> Option<&'a PermissionRule> {
    match category {
        "edit_files" => policy.edit_files.as_ref(),
        "run_commands" => policy.run_commands.as_ref(),
        "network" => policy.network.as_ref(),
        "delete_files" => policy.delete_files.as_ref(),
        "git_push" => policy.git_push.as_ref(),
        _ => None,
    }
}

pub fn set_policy_rule(
    policy: &mut PermissionPolicy,
    category: &str,
    rule: Option<PermissionRule>,
) {
    if let Some(field) = writer::policy_field_mut(policy, category) {
        *field = rule;
    }
}

/// One rule remembered by "Always allow".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LearnedRule {
    pub category: &'static str,
    pub choice: PermissionChoice,
    /// One pattern of a list; `None`: the rule is about the whole category.
    pub pattern: Option<String>,
}

/// The learned rules one by one: each of them can be revoked alone.
pub fn learned_rules(policy: &PermissionPolicy) -> Vec<LearnedRule> {
    let mut rules = Vec::new();
    for category in writer::PERMISSION_CATEGORIES {
        let Some(rule) = policy_rule(policy, category) else {
            continue;
        };
        let (choice, patterns) = PermissionChoice::of(Some(rule));
        let row = |pattern| LearnedRule {
            category,
            choice,
            pattern,
        };
        if choice == PermissionChoice::Patterns {
            rules.extend(patterns.into_iter().map(|p| row(Some(p))));
        } else {
            rules.push(row(None));
        }
    }
    rules
}

/// Human label of a permission category.
pub fn category_key(category: &str) -> &'static str {
    match category {
        "edit_files" => "ui.catalog.category.edit_files",
        "run_commands" => "ui.catalog.category.run_commands",
        "network" => "ui.catalog.category.network",
        "delete_files" => "ui.catalog.category.delete_files",
        _ => "ui.catalog.category.git_push",
    }
}

// ---------------------------------------------------------------- orchestrations

/// The six kinds of steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepType {
    Agent,
    HumanGate,
    Supervised,
    Loop,
    Action,
    Orchestration,
}

pub const STEP_TYPES: [StepType; 6] = [
    StepType::Agent,
    StepType::HumanGate,
    StepType::Supervised,
    StepType::Loop,
    StepType::Action,
    StepType::Orchestration,
];

impl StepType {
    pub fn of(step: &Step) -> Self {
        match step {
            Step::Agent(_) => Self::Agent,
            Step::HumanGate(_) => Self::HumanGate,
            Step::Supervised(_) => Self::Supervised,
            Step::Loop(_) => Self::Loop,
            Step::Action(_) => Self::Action,
            Step::Orchestration(_) => Self::Orchestration,
        }
    }

    pub fn key(self) -> &'static str {
        match self {
            Self::Agent => "ui.catalog.step.agent",
            Self::HumanGate => "ui.catalog.step.human_gate",
            Self::Supervised => "ui.catalog.step.supervised",
            Self::Loop => "ui.catalog.step.loop",
            Self::Action => "ui.catalog.step.action",
            Self::Orchestration => "ui.catalog.step.orchestration",
        }
    }
}

pub const ACTIONS: [ActionKind; 6] = [
    ActionKind::RunCommand,
    ActionKind::RunChecks,
    ActionKind::GitPush,
    ActionKind::CreatePr,
    ActionKind::Notify,
    ActionKind::WaitCi,
];

pub fn action_key(action: ActionKind) -> &'static str {
    match action {
        ActionKind::GitPush => "ui.catalog.action.git_push",
        ActionKind::CreatePr => "ui.catalog.action.create_pr",
        ActionKind::RunCommand => "ui.catalog.action.run_command",
        ActionKind::RunChecks => "ui.catalog.action.run_checks",
        ActionKind::Notify => "ui.catalog.action.notify",
        ActionKind::WaitCi => "ui.catalog.action.wait_ci",
    }
}

/// What happens when a step fails.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorChoice {
    AskHuman,
    Retry,
    Goto,
}

/// One step as the form edits it: text fields as typed, choices as values. Fields the form
/// does not show (overrides, `workdir`, loop conditions and inner steps…) stay in `original`.
#[derive(Debug, Clone, PartialEq)]
pub struct StepDraft {
    pub kind: StepType,
    pub id: String,
    /// Agent (agent step), supervisor (supervised) or orchestration called (`use`).
    pub target: String,
    /// Agents a supervisor may start.
    pub allowed: Vec<String>,
    /// `input`, or `show` for a human gate.
    pub input: String,
    pub output: String,
    pub gate: GateKind,
    /// `None`: stop the execution; `Some(step)`: go back to that step.
    pub on_reject: Option<String>,
    pub rollback: bool,
    /// `max_iterations` of a loop, `max_agents` of a supervised step.
    pub number: String,
    pub action: ActionKind,
    pub command: String,
    pub repo: String,
    pub on_error: ErrorChoice,
    /// Retry count or the step to go to.
    pub on_error_value: String,
    pub original: Option<Step>,
}

fn list(v: &OneOrMany) -> String {
    join_list(&v.0)
}

fn many(text: &str) -> OneOrMany {
    OneOrMany(split_list(text))
}

impl StepDraft {
    pub fn new(kind: StepType, id: String) -> Self {
        Self {
            kind,
            id,
            target: String::new(),
            allowed: Vec::new(),
            input: String::new(),
            output: String::new(),
            gate: GateKind::Review,
            on_reject: None,
            rollback: false,
            number: match kind {
                StepType::Loop => "3".into(),
                _ => String::new(),
            },
            action: ActionKind::RunCommand,
            command: String::new(),
            repo: String::new(),
            on_error: ErrorChoice::AskHuman,
            on_error_value: String::new(),
            original: None,
        }
    }

    pub fn from_step(step: &Step) -> Self {
        let mut d = Self::new(StepType::of(step), step.id().to_owned());
        d.number.clear();
        match step.on_error() {
            OnError::AskHuman => {}
            OnError::Retry(n) => {
                d.on_error = ErrorChoice::Retry;
                d.on_error_value = n.to_string();
            }
            OnError::Goto(to) => {
                d.on_error = ErrorChoice::Goto;
                d.on_error_value = to.clone();
            }
        }
        match step {
            Step::Agent(s) => {
                d.target = s.agent.clone();
                d.input = list(&s.input);
                d.output = list(&s.output);
            }
            Step::HumanGate(s) => {
                d.gate = s.kind;
                d.input = list(&s.show);
                d.on_reject = match &s.on_reject {
                    OnReject::Abort => None,
                    OnReject::Goto(to) => Some(to.clone()),
                };
                d.rollback = s.rollback;
            }
            Step::Supervised(s) => {
                d.target = s.supervisor.clone();
                d.allowed = s.allowed_agents.clone();
                d.number = s.max_agents.map(|n| n.to_string()).unwrap_or_default();
                d.input = list(&s.input);
                d.output = list(&s.output);
            }
            Step::Loop(s) => d.number = s.max_iterations.to_string(),
            Step::Action(s) => {
                d.action = s.action;
                d.command = s.command.clone().unwrap_or_default();
                d.repo = s.repo.clone().unwrap_or_default();
                d.input = list(&s.input);
                d.output = list(&s.output);
            }
            Step::Orchestration(s) => d.target = s.use_.clone(),
        }
        d.original = Some(step.clone());
        d
    }

    fn on_error_value(&self) -> OnError {
        match self.on_error {
            ErrorChoice::AskHuman => OnError::AskHuman,
            ErrorChoice::Retry => OnError::Retry(self.on_error_value.trim().parse().unwrap_or(1)),
            ErrorChoice::Goto => OnError::Goto(self.on_error_value.trim().to_owned()),
        }
    }

    fn opt(text: &str) -> Option<String> {
        let t = text.trim();
        (!t.is_empty()).then(|| t.to_owned())
    }

    /// The step the form describes. Number fields that do not parse keep the file's value.
    pub fn to_step(&self) -> Step {
        let id = self.id.trim().to_owned();
        let on_error = self.on_error_value();
        let original = self.original.as_ref();
        match self.kind {
            StepType::Agent => {
                let (override_, workdir) = match original {
                    Some(Step::Agent(s)) => (s.override_.clone(), s.workdir.clone()),
                    _ => (None, None),
                };
                Step::Agent(AgentStep {
                    id,
                    agent: self.target.trim().to_owned(),
                    override_,
                    input: many(&self.input),
                    output: many(&self.output),
                    workdir,
                    on_error,
                })
            }
            StepType::HumanGate => Step::HumanGate(HumanGateStep {
                id,
                kind: self.gate,
                show: many(&self.input),
                on_reject: match &self.on_reject {
                    Some(to) if !to.trim().is_empty() => OnReject::Goto(to.trim().to_owned()),
                    _ => OnReject::Abort,
                },
                rollback: self.rollback && self.on_reject.is_some(),
                on_error,
            }),
            StepType::Supervised => Step::Supervised(SupervisedStep {
                id,
                supervisor: self.target.trim().to_owned(),
                allowed_agents: self.allowed.clone(),
                max_agents: self.number.trim().parse().ok().or(match original {
                    Some(Step::Supervised(s)) if !self.number.trim().is_empty() => s.max_agents,
                    _ => None,
                }),
                input: many(&self.input),
                output: many(&self.output),
                on_error,
            }),
            StepType::Loop => {
                let (exit, until, steps, max) = match original {
                    Some(Step::Loop(s)) => {
                        (s.exit, s.until.clone(), s.steps.clone(), s.max_iterations)
                    }
                    _ => (Default::default(), Vec::new(), Vec::new(), 3),
                };
                Step::Loop(LoopStep {
                    id,
                    max_iterations: self.number.trim().parse().unwrap_or(max),
                    exit,
                    until,
                    steps,
                    on_error,
                })
            }
            StepType::Action => Step::Action(ActionStep {
                id,
                action: self.action,
                command: if self.action == ActionKind::RunCommand {
                    Self::opt(&self.command)
                } else {
                    None
                },
                repo: Self::opt(&self.repo),
                checks: match original {
                    Some(Step::Action(a)) if self.action == ActionKind::RunChecks => {
                        a.checks.clone()
                    }
                    _ => Vec::new(),
                },
                input: many(&self.input),
                output: many(&self.output),
                on_error,
            }),
            StepType::Orchestration => {
                let (inputs, override_) = match original {
                    Some(Step::Orchestration(s)) => (s.inputs.clone(), s.override_.clone()),
                    _ => Default::default(),
                };
                Step::Orchestration(SubOrchestrationStep {
                    id,
                    use_: self.target.trim().to_owned(),
                    inputs,
                    override_,
                    on_error,
                })
            }
        }
    }
}

/// A free step id: `step-2`, `step-3`…
pub fn next_step_id(taken: &[String]) -> String {
    (1..)
        .map(|n| format!("step-{n}"))
        .find(|id| !taken.iter().any(|t| t == id))
        .unwrap_or_default()
}

/// One step of the flow summary next to the editor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowStep {
    pub kind: StepType,
    pub id: String,
    /// Agent, gate kind, action, orchestration… (raw names from the file).
    pub detail: String,
    pub inner: Vec<FlowStep>,
}

pub fn flow(steps: &[Step]) -> Vec<FlowStep> {
    steps
        .iter()
        .map(|step| {
            let (detail, inner) = match step {
                Step::Agent(s) => (s.agent.clone(), Vec::new()),
                Step::HumanGate(_) => (String::new(), Vec::new()),
                Step::Supervised(s) => (s.supervisor.clone(), Vec::new()),
                Step::Loop(s) => (format!("× {}", s.max_iterations), flow(&s.steps)),
                Step::Action(s) => (s.command.clone().unwrap_or_default(), Vec::new()),
                Step::Orchestration(s) => (s.use_.clone(), Vec::new()),
            };
            FlowStep {
                kind: StepType::of(step),
                id: step.id().to_owned(),
                detail,
                inner,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORCH: &str = "# How we ship a feature.\nname: ship\ndescription: Ship it\nsteps:\n  - id: spec\n    type: agent\n    agent: analyst\n    output: plan.md\n  - id: check\n    type: human_gate\n    kind: review\n    show: [plan.md]\n    on_reject:\n      goto: spec\n  - id: tests\n    type: loop\n    max_iterations: 2\n    until:\n      - human\n    steps:\n      - id: fix\n        type: agent\n        agent: dev\n";

    #[test]
    fn steps_round_trip_through_the_form() {
        let orch = parse_orchestration(ORCH).unwrap();
        let drafts: Vec<StepDraft> = orch.steps.iter().map(StepDraft::from_step).collect();
        assert_eq!(drafts[0].target, "analyst");
        assert_eq!(drafts[1].on_reject.as_deref(), Some("spec"));
        let back: Vec<Step> = drafts.iter().map(StepDraft::to_step).collect();
        assert_eq!(
            back, orch.steps,
            "the loop keeps its inner steps and conditions"
        );
    }

    #[test]
    fn a_learned_rule_is_listed_and_revoked_alone() {
        let text = "name: dev\nharness: claude\nlearned_permissions:\n  run_commands: [\"npm test\", \"npm run lint\"]\n  network: allow\n";
        let mut def = parse_agent(text).unwrap();
        let shown = |def: &AgentDef| -> Vec<(&str, Option<String>)> {
            learned_rules(&def.learned_permissions)
                .into_iter()
                .map(|r| (r.category, r.pattern))
                .collect()
        };
        assert_eq!(
            shown(&def),
            [
                ("run_commands", Some("npm test".to_owned())),
                ("run_commands", Some("npm run lint".to_owned())),
                ("network", None),
            ]
        );
        writer::revoke_rule(
            &mut def.learned_permissions,
            "run_commands",
            Some("npm test"),
        );
        writer::revoke_rule(&mut def.learned_permissions, "network", None);
        let saved = parse_agent(&render(text, &def)).unwrap();
        assert_eq!(
            shown(&saved),
            [("run_commands", Some("npm run lint".to_owned()))]
        );
        writer::revoke_rule(&mut def.learned_permissions, "run_commands", None);
        assert!(!render(text, &def).contains("learned_permissions"));
    }

    #[test]
    fn a_form_edit_keeps_the_comments_of_other_keys() {
        let mut orch = parse_orchestration(ORCH).unwrap();
        orch.description = Some("Ship it fast".into());
        let text = render(ORCH, &orch);
        assert!(text.starts_with("# How we ship a feature.\n"));
        assert!(text.contains("description: Ship it fast"));
        assert_eq!(parse_orchestration(&text).unwrap(), orch);
        assert!(has_comments(ORCH));
        assert!(!has_comments(
            "# yaml-language-server: $schema=x\nname: a\n"
        ));
    }

    #[test]
    fn a_kind_change_keeps_what_fits() {
        let mut d = StepDraft::new(StepType::Agent, "a".into());
        d.target = "dev".into();
        d.input = "plan.md, task.md".into();
        d.kind = StepType::Supervised;
        let Step::Supervised(s) = d.to_step() else {
            panic!("supervised expected")
        };
        assert_eq!(s.supervisor, "dev");
        assert_eq!(s.input.0, vec!["plan.md", "task.md"]);
    }

    #[test]
    fn permissions_map_both_ways() {
        let rule = PermissionChoice::Patterns.rule(vec!["npm test".into()]);
        assert_eq!(
            PermissionChoice::of(rule.as_ref()),
            (PermissionChoice::Patterns, vec!["npm test".to_owned()])
        );
        assert_eq!(PermissionChoice::Unset.rule(vec![]), None);
    }

    #[test]
    fn parse_errors_carry_a_line() {
        let err = parse_agent("name: a\nharness: claude\nmodle: x\n").unwrap_err();
        assert_eq!(err.line, Some(3));
        let def = parse_agent("name: a\nharness: claude\n").unwrap();
        assert_eq!(agent_to_draft(&def).harness, "claude");
        assert_eq!(next_step_id(&["step-1".into()]), "step-2");
        assert_eq!(split_list("a, b\nc,,"), vec!["a", "b", "c"]);
    }
}
