//! Resolution of an orchestration (spec §3 "Config frozen at launch", §5, §7).
//!
//! [`resolve`] turns a loaded [`Catalog`], a project key and an orchestration name into a
//! [`ResolvedOrchestration`]: a self-contained, serializable value. The engine copies it into the
//! first event of an execution journal, so editing a YAML file afterwards has no effect on a
//! running execution and rewinding stays exact.
//!
//! What resolution does:
//! - unfolds sub-orchestrations recursively into a tree (each child keeps its own scope);
//! - copies the full definition of every agent used by a step;
//! - applies the overrides with a single priority order, the rightmost wins:
//!   `agent` < `project rules` < `child orchestration` < `parent orchestration`
//!   (harness, model, effort, permission policy and tools, by agent name);
//! - merges the learned permissions into the policies;
//! - embeds the project settings needed at run time (repositories, checks, limits);
//! - records the folder of every skill an agent lists (the path only: the files are copied
//!   when a session starts, so editing a skill affects the next session of a running execution);
//! - stamps a content hash (sha256 of the canonical JSON), so two executions can tell they ran
//!   the same configuration.
//!
//! The output is deterministic: all maps are ordered, nothing depends on file system order.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::{self, Write as _};
use std::path::PathBuf;

use crate::loader::{Catalog, ConfigFile, Diagnostic, PROJECT_FILE, ProjectEntry, Skill};
use crate::model::{
    ActionStep, AgentDef, AgentOverride, AgentStep, Effort, GateKind, HumanGateStep, McpServer,
    OnError, OnReject, OneOrMany, Orchestration, PermissionPolicy, RepoConfig, Step, ToolSelection,
};
use crate::validate::DEFAULT_MAX_DEPTH;
use honeypot_core::{HarnessKind, RunsOn};

/// Version of the resolved format. Increment it when the shape of [`ResolvedOrchestration`] changes.
pub const RESOLVED_FORMAT: u32 = 1;

// ---------------------------------------------------------------------------
// Resolved types
// ---------------------------------------------------------------------------

/// The frozen configuration of one execution.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedOrchestration {
    pub format: u32,
    /// `sha256:<hex>` of the canonical JSON of `format`, `project` and `root`.
    pub hash: String,
    pub project: ResolvedProject,
    pub root: ResolvedScope,
    /// Every agent of the project, by name: the profiles an agent may create sub-agents
    /// from when its step does not restrict them. Not covered by `hash`: it describes what
    /// is available, not what the orchestration runs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agents: Vec<ResolvedAgent>,
    /// The run only reads the worktree of another one ([`crate::review_run`]).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
}

impl ResolvedOrchestration {
    /// Canonical JSON (compact, ordered) of everything the hash covers.
    pub fn canonical_json(&self) -> String {
        #[derive(Serialize)]
        struct Body<'a> {
            format: u32,
            project: &'a ResolvedProject,
            root: &'a ResolvedScope,
        }
        serde_json::to_string(&Body {
            format: self.format,
            project: &self.project,
            root: &self.root,
        })
        .unwrap_or_default()
    }

    /// Recomputes the hash from the content.
    pub fn compute_hash(&self) -> String {
        sha256(&self.canonical_json())
    }

    /// Changes with anything that decides what a run does: what the hash covers, and the
    /// profiles its agents may create others from.
    pub fn revision(&self) -> String {
        let agents = serde_json::to_string(&self.agents).unwrap_or_default();
        sha256(&format!("{}\n{agents}", self.canonical_json()))
    }

    /// Another model and effort for the agent of an `agent:<name>` launch, chosen for this run
    /// only; `None` is the default of the harness. `false`: a recipe, nothing changes.
    pub fn set_single_agent_engine(
        &mut self,
        model: Option<String>,
        effort: Option<Effort>,
    ) -> bool {
        if single_agent(&self.root.name).is_none() {
            return false;
        }
        for step in &mut self.root.steps {
            if let ResolvedStep::Agent(step) = step {
                step.agent.model.clone_from(&model);
                step.agent.effort.clone_from(&effort);
            }
        }
        self.hash = self.compute_hash();
        true
    }

    /// True when `hash` matches the content (detects a tampered or corrupted journal).
    pub fn verify_hash(&self) -> bool {
        self.hash == self.compute_hash()
    }
}

fn sha256(text: &str) -> String {
    let mut hex = String::from("sha256:");
    for byte in Sha256::digest(text.as_bytes()) {
        let _ = write!(hex, "{byte:02x}");
    }
    hex
}

/// Project settings needed at run time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedProject {
    /// Folder name of the project (its id).
    pub key: String,
    pub name: String,
    pub max_agents: Option<u32>,
    pub repos: Vec<RepoConfig>,
    /// Project-wide policy, learned rules included (informative: agents already carry it).
    pub permissions: PermissionPolicy,
}

/// An orchestration with its own scope: contract, limits and steps.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedScope {
    pub name: String,
    pub description: Option<String>,
    pub inputs: Vec<String>,
    pub outputs: Vec<String>,
    pub max_agents: Option<u32>,
    /// For a child: `name in the child` → `parent artifact`. Empty for the root.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub input_mapping: BTreeMap<String, String>,
    pub steps: Vec<ResolvedStep>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ResolvedStep {
    Agent(ResolvedAgentStep),
    HumanGate(HumanGateStep),
    Supervised(ResolvedSupervisedStep),
    Loop(ResolvedLoopStep),
    Action(ActionStep),
    Orchestration(ResolvedSubOrchestrationStep),
}

impl ResolvedStep {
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
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedAgentStep {
    pub id: String,
    pub agent: ResolvedAgent,
    pub input: OneOrMany,
    pub output: OneOrMany,
    pub workdir: Option<String>,
    pub on_error: OnError,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSupervisedStep {
    pub id: String,
    pub supervisor: ResolvedAgent,
    pub allowed_agents: Vec<ResolvedAgent>,
    pub max_agents: Option<u32>,
    pub input: OneOrMany,
    pub output: OneOrMany,
    pub on_error: OnError,
    /// The team the human started from a plan: HoneyPot creates these agents itself. Never
    /// written in a recipe.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub seats: Vec<ResolvedSeat>,
}

/// One agent of a team started from a plan, in its own copy of the code.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSeat {
    /// The same after a restart of the service: the agent is created once.
    pub key: String,
    /// What the human calls it.
    pub label: String,
    /// One of `allowed_agents`.
    pub profile: String,
    pub prompt: String,
    /// `<document>#<item>`.
    pub items: Vec<String>,
    /// Instead of what the profile says.
    #[serde(default, skip_serializing_if = "RunsOn::is_empty")]
    pub runs_on: RunsOn,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedLoopStep {
    pub id: String,
    pub max_iterations: u32,
    pub exit: crate::model::ExitMode,
    pub until: Vec<crate::model::ExitCondition>,
    pub steps: Vec<ResolvedStep>,
    pub on_error: OnError,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedSubOrchestrationStep {
    pub id: String,
    pub on_error: OnError,
    pub scope: ResolvedScope,
}

/// Full agent definition after overrides and learned permissions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ResolvedAgent {
    pub name: String,
    pub harness: HarnessKind,
    /// The command that starts an agent of the `acp` harness.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<String>,
    pub model: Option<String>,
    pub effort: Option<Effort>,
    pub instructions: Option<String>,
    pub skills: Vec<String>,
    /// Source folder of each skill of `skills` (the project's skill wins over the root's).
    /// The engine copies them into the agent's session directory when the session starts.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub skill_dirs: BTreeMap<String, PathBuf>,
    /// Available built-in tools, after overrides.
    #[serde(default, skip_serializing_if = "ToolSelection::is_empty")]
    pub tools: ToolSelection,
    pub permissions: PermissionPolicy,
    pub mcp_servers: Vec<McpServer>,
    /// Whether the harness loads the user's personal settings (see `AgentDef::user_settings`).
    #[serde(default = "default_true")]
    pub user_settings: bool,
    /// Replacement agent when the quota is exhausted (project rules and learned permissions
    /// applied, no step override).
    pub fallback: Option<Box<ResolvedAgent>>,
}

fn default_true() -> bool {
    true
}

// ---------------------------------------------------------------------------
// Errors and options
// ---------------------------------------------------------------------------

/// Why an orchestration could not be resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolveError {
    UnknownProject(String),
    UnknownOrchestration {
        project: String,
        name: String,
    },
    /// The part of the catalog that the orchestration touches is inconsistent.
    InvalidCatalog(Vec<Diagnostic>),
}

impl ResolveError {
    /// The error as structured diagnostics (message key + arguments), rendered at display time.
    pub fn diagnostics(&self, catalog: &Catalog) -> Vec<Diagnostic> {
        match self {
            Self::UnknownProject(project) => {
                vec![
                    Diagnostic::error(&catalog.root, "config.diag.resolve_unknown_project")
                        .arg("project", project),
                ]
            }
            Self::UnknownOrchestration { project, name } => vec![
                Diagnostic::error(&catalog.root, "config.diag.resolve_unknown_orchestration")
                    .arg("project", project)
                    .arg("name", name),
            ],
            Self::InvalidCatalog(diagnostics) => diagnostics.clone(),
        }
    }

    /// Message rendered in an explicit locale (`"en"`, `"fr"`).
    pub fn message_in(&self, locale: &str) -> String {
        let (key, args): (&'static str, Vec<(&'static str, String)>) = match self {
            Self::UnknownProject(project) => (
                "config.diag.resolve_unknown_project",
                vec![("project", project.clone())],
            ),
            Self::UnknownOrchestration { project, name } => (
                "config.diag.resolve_unknown_orchestration",
                vec![("project", project.clone()), ("name", name.clone())],
            ),
            Self::InvalidCatalog(diagnostics) => (
                "config.diag.resolve_invalid_catalog",
                vec![("count", diagnostics.len().to_string())],
            ),
        };
        let mut text = honeypot_i18n::translate_in(locale, key, &args);
        if let Self::InvalidCatalog(diagnostics) = self {
            for d in diagnostics {
                text.push_str("\n  ");
                text.push_str(&d.message_in(locale));
            }
        }
        text
    }
}

impl fmt::Display for ResolveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let locale = honeypot_i18n::current_locale();
        f.write_str(&self.message_in(&locale))
    }
}

impl std::error::Error for ResolveError {}

/// Tuning of the resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolveOptions {
    /// Maximum nesting depth of sub-orchestrations (the root counts for 1).
    pub max_depth: usize,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        Self {
            max_depth: DEFAULT_MAX_DEPTH,
        }
    }
}

// ---------------------------------------------------------------------------
// Resolution
// ---------------------------------------------------------------------------

/// Prefix of a launch without a recipe: `agent:<name>` runs that agent alone on the task.
pub const SINGLE_AGENT_PREFIX: &str = "agent:";

/// The agent named by `agent:<name>`; `None` for the name of an orchestration.
pub fn single_agent(orchestration: &str) -> Option<&str> {
    orchestration.strip_prefix(SINGLE_AGENT_PREFIX)
}

/// The orchestration behind `agent:<name>`: the agent works on the task, then the human
/// reviews. It may create other agents, like any agent.
fn single_agent_orchestration(agent: &str) -> Orchestration {
    Orchestration {
        name: format!("{SINGLE_AGENT_PREFIX}{agent}"),
        description: None,
        inputs: Vec::new(),
        outputs: Vec::new(),
        max_agents: None,
        overrides: BTreeMap::new(),
        steps: vec![
            Step::Agent(AgentStep {
                id: "work".to_owned(),
                agent: agent.to_owned(),
                override_: None,
                input: OneOrMany(vec!["task.md".to_owned()]),
                // Nothing required: a forgotten file must not fail a long piece of work.
                output: OneOrMany::default(),
                workdir: None,
                on_error: OnError::default(),
            }),
            Step::HumanGate(HumanGateStep {
                id: "review".to_owned(),
                kind: GateKind::Review,
                show: OneOrMany(vec!["execution.diff".to_owned()]),
                on_reject: OnReject::Goto("work".to_owned()),
                rollback: false,
                on_error: OnError::default(),
            }),
        ],
    }
}

/// Resolves `orchestration` for the project `project` (folder name) with default options.
/// `agent:<name>` stands for that agent alone (see [`SINGLE_AGENT_PREFIX`]).
pub fn resolve(
    catalog: &Catalog,
    project: &str,
    orchestration: &str,
) -> Result<ResolvedOrchestration, ResolveError> {
    resolve_with(catalog, project, orchestration, ResolveOptions::default())
}

/// Same as [`resolve`], with explicit options.
pub fn resolve_with(
    catalog: &Catalog,
    project: &str,
    orchestration: &str,
    options: ResolveOptions,
) -> Result<ResolvedOrchestration, ResolveError> {
    let entry = catalog
        .projects
        .get(project)
        .ok_or_else(|| ResolveError::UnknownProject(project.to_owned()))?;
    let agents = catalog.agents_for(Some(project));
    let orchestrations = catalog.orchestrations_for(Some(project));
    let single = single_agent(orchestration)
        .and_then(|name| agents.get(name))
        .map(|file| ConfigFile {
            path: file.path.clone(),
            value: single_agent_orchestration(&file.value.name),
        });
    let root_file = single
        .as_ref()
        .or_else(|| orchestrations.get(orchestration).copied())
        .ok_or_else(|| ResolveError::UnknownOrchestration {
            project: project.to_owned(),
            name: orchestration.to_owned(),
        })?;

    let mut resolver = Resolver {
        agents,
        skills: catalog.skills_for(Some(project)),
        orchestrations,
        project: entry,
        options,
        errors: Vec::new(),
    };
    let mut stack = vec![root_file.value.name.clone()];
    let root = resolver.scope(root_file, BTreeMap::new(), &[], &mut stack);
    if !resolver.errors.is_empty() {
        return Err(ResolveError::InvalidCatalog(resolver.errors));
    }

    let agents = resolver
        .agents
        .keys()
        .filter_map(|name| resolver.agent_inner(name, &root_file.value, None, &[], &mut Vec::new()))
        .collect();
    let config = &entry.config.value;
    let mut resolved = ResolvedOrchestration {
        format: RESOLVED_FORMAT,
        hash: String::new(),
        project: ResolvedProject {
            key: project.to_owned(),
            name: config.name.clone(),
            max_agents: config.max_agents,
            repos: config.repos.clone(),
            permissions: config.permissions.with_learned(&config.learned_permissions),
        },
        root,
        agents,
        read_only: false,
    };
    resolved.hash = resolved.compute_hash();
    Ok(resolved)
}

/// Resolves one agent outside any orchestration (the free chat, §9): its definition,
/// the project rules and the learned permissions. `Ok(None)` when no agent has that name.
pub fn resolve_agent(
    catalog: &Catalog,
    project: &str,
    name: &str,
) -> Result<Option<ResolvedAgent>, ResolveError> {
    let entry = catalog
        .projects
        .get(project)
        .ok_or_else(|| ResolveError::UnknownProject(project.to_owned()))?;
    let resolver = Resolver {
        agents: catalog.agents_for(Some(project)),
        skills: catalog.skills_for(Some(project)),
        orchestrations: BTreeMap::new(),
        project: entry,
        options: ResolveOptions::default(),
        errors: Vec::new(),
    };
    let none = Orchestration {
        name: String::new(),
        description: None,
        inputs: Vec::new(),
        outputs: Vec::new(),
        max_agents: None,
        overrides: BTreeMap::new(),
        steps: Vec::new(),
    };
    Ok(resolver.agent_inner(name, &none, None, &[], &mut Vec::new()))
}

/// Overrides inherited from the parents, lowest priority first.
type Inherited<'a> = [&'a BTreeMap<String, AgentOverride>];

struct Resolver<'a> {
    agents: BTreeMap<&'a str, &'a ConfigFile<AgentDef>>,
    skills: BTreeMap<&'a str, &'a Skill>,
    orchestrations: BTreeMap<&'a str, &'a ConfigFile<Orchestration>>,
    project: &'a ProjectEntry,
    options: ResolveOptions,
    errors: Vec<Diagnostic>,
}

impl<'a> Resolver<'a> {
    fn report(&mut self, diagnostic: Diagnostic) {
        if !self.errors.contains(&diagnostic) {
            self.errors.push(diagnostic);
        }
    }

    fn scope(
        &mut self,
        file: &'a ConfigFile<Orchestration>,
        input_mapping: BTreeMap<String, String>,
        inherited: &Inherited<'a>,
        stack: &mut Vec<String>,
    ) -> ResolvedScope {
        let orch = &file.value;
        ResolvedScope {
            name: orch.name.clone(),
            description: orch.description.clone(),
            inputs: orch.inputs.clone(),
            outputs: orch.outputs.clone(),
            max_agents: orch.max_agents,
            input_mapping,
            steps: self.steps(file, &orch.steps, inherited, stack),
        }
    }

    fn steps(
        &mut self,
        file: &'a ConfigFile<Orchestration>,
        steps: &'a [Step],
        inherited: &Inherited<'a>,
        stack: &mut Vec<String>,
    ) -> Vec<ResolvedStep> {
        let mut out = Vec::new();
        for step in steps {
            if let Some(resolved) = self.step(file, step, inherited, stack) {
                out.push(resolved);
            }
        }
        out
    }

    fn step(
        &mut self,
        file: &'a ConfigFile<Orchestration>,
        step: &'a Step,
        inherited: &Inherited<'a>,
        stack: &mut Vec<String>,
    ) -> Option<ResolvedStep> {
        let id = step.id();
        Some(match step {
            Step::Agent(s) => {
                self.check_repo(file, id, s.workdir.as_deref());
                let agent = self.agent(file, id, &s.agent, s.override_.as_deref(), inherited)?;
                ResolvedStep::Agent(ResolvedAgentStep {
                    id: s.id.clone(),
                    agent,
                    input: s.input.clone(),
                    output: s.output.clone(),
                    workdir: s.workdir.clone(),
                    on_error: s.on_error.clone(),
                })
            }
            Step::Supervised(s) => {
                let supervisor = self.agent(file, id, &s.supervisor, None, inherited);
                let allowed: Vec<_> = s
                    .allowed_agents
                    .iter()
                    .map(|name| self.agent(file, id, name, None, inherited))
                    .collect();
                ResolvedStep::Supervised(ResolvedSupervisedStep {
                    id: s.id.clone(),
                    supervisor: supervisor?,
                    allowed_agents: allowed.into_iter().collect::<Option<_>>()?,
                    max_agents: s.max_agents,
                    input: s.input.clone(),
                    output: s.output.clone(),
                    on_error: s.on_error.clone(),
                    seats: Vec::new(),
                })
            }
            Step::Loop(s) => ResolvedStep::Loop(ResolvedLoopStep {
                id: s.id.clone(),
                max_iterations: s.max_iterations,
                exit: s.exit,
                until: s.until.clone(),
                steps: self.steps(file, &s.steps, inherited, stack),
                on_error: s.on_error.clone(),
            }),
            Step::HumanGate(s) => ResolvedStep::HumanGate(s.clone()),
            Step::Action(s) => {
                self.check_repo(file, id, s.repo.as_deref());
                ResolvedStep::Action(s.clone())
            }
            Step::Orchestration(s) => {
                let child = self.orchestrations.get(s.use_.as_str()).copied();
                let Some(child) = child else {
                    self.report(
                        Diagnostic::error(&file.path, "config.diag.unknown_sub_orchestration")
                            .arg("id", id)
                            .arg("name", &s.use_),
                    );
                    return None;
                };
                if stack.contains(&s.use_) {
                    self.report(
                        Diagnostic::error(&file.path, "config.diag.recursion")
                            .arg("chain", format!("{} → {}", stack.join(" → "), s.use_)),
                    );
                    return None;
                }
                stack.push(s.use_.clone());
                if stack.len() > self.options.max_depth {
                    self.report(
                        Diagnostic::error(&file.path, "config.diag.depth_exceeded")
                            .arg("depth", stack.len())
                            .arg("max", self.options.max_depth)
                            .arg("chain", stack.join(" → ")),
                    );
                    stack.pop();
                    return None;
                }
                // This step's overrides come from the parent of `child`: they rank below those
                // inherited from further up, which are already in `inherited`.
                let mut chain: Vec<&BTreeMap<String, AgentOverride>> = vec![&s.override_];
                chain.extend_from_slice(inherited);
                let scope = self.scope(child, s.inputs.clone(), &chain, stack);
                stack.pop();
                ResolvedStep::Orchestration(ResolvedSubOrchestrationStep {
                    id: s.id.clone(),
                    on_error: s.on_error.clone(),
                    scope,
                })
            }
        })
    }

    fn check_repo(&mut self, file: &ConfigFile<Orchestration>, id: &str, repo: Option<&str>) {
        if let Some(repo) = repo
            && !self
                .project
                .config
                .value
                .repos
                .iter()
                .any(|r| r.name == repo)
        {
            self.report(
                Diagnostic::error(&file.path, "config.diag.repo_not_in_project")
                    .arg("id", id)
                    .arg("repo", repo)
                    .arg("file", PROJECT_FILE),
            );
        }
    }

    /// Resolves one agent used by a step of `file`.
    fn agent(
        &mut self,
        file: &ConfigFile<Orchestration>,
        step_id: &str,
        name: &str,
        step_override: Option<&AgentOverride>,
        inherited: &Inherited<'a>,
    ) -> Option<ResolvedAgent> {
        let mut visiting = Vec::new();
        let agent = self.agent_inner(name, &file.value, step_override, inherited, &mut visiting);
        if agent.is_none() {
            self.report(
                Diagnostic::error(&file.path, "config.diag.unknown_agent")
                    .arg("id", step_id)
                    .arg("name", name),
            );
        }
        // Skills that no `skills/` folder provides (the agent and its fallbacks).
        let mut next = agent.as_ref();
        while let Some(a) = next {
            for skill in a.skills.iter().filter(|s| !a.skill_dirs.contains_key(*s)) {
                let path = self
                    .agents
                    .get(a.name.as_str())
                    .map_or(file.path.clone(), |f| f.path.clone());
                self.report(
                    Diagnostic::error(path, "config.diag.unknown_skill").arg("name", skill),
                );
            }
            next = a.fallback.as_deref();
        }
        agent
    }

    fn agent_inner(
        &self,
        name: &str,
        orch: &Orchestration,
        step_override: Option<&AgentOverride>,
        inherited: &Inherited<'a>,
        visiting: &mut Vec<String>,
    ) -> Option<ResolvedAgent> {
        let def = &self.agents.get(name)?.value;
        visiting.push(name.to_owned());

        // 1. Agent definition, with the rules learned "for this agent".
        let mut agent = ResolvedAgent {
            name: def.name.clone(),
            harness: def.harness,
            command: def.command.clone(),
            model: def.model.clone(),
            effort: def.effort.clone(),
            instructions: def.instructions.clone(),
            skills: def.skills.clone(),
            skill_dirs: def
                .skills
                .iter()
                .filter_map(|s| Some((s.clone(), self.skills.get(s.as_str())?.dir.clone())))
                .collect(),
            tools: def.tools.clone(),
            permissions: def.permissions.taught(&def.learned_permissions),
            mcp_servers: def.mcp_servers.clone(),
            user_settings: def.user_settings,
            fallback: None,
        };

        // 2. Project rules: for all agents, then for this agent, then the learned ones.
        let project = &self.project.config.value;
        agent.permissions = agent.permissions.overlay(&project.permissions);
        if let Some(rule) = project.agents.get(name) {
            apply_override(&mut agent, rule);
        }
        agent.permissions = agent.permissions.taught(&project.learned_permissions);

        // 3. Child orchestration (its own overrides, then the step's), 4. parents, nearest first.
        if let Some(rule) = orch.overrides.get(name) {
            apply_override(&mut agent, rule);
        }
        if let Some(rule) = step_override {
            apply_override(&mut agent, rule);
        }
        for level in inherited {
            if let Some(rule) = level.get(name) {
                apply_override(&mut agent, rule);
            }
        }

        // Fallback: a different agent; a cycle (a → b → a) simply ends the chain.
        if let Some(fallback) = &def.fallback
            && !visiting.contains(fallback)
        {
            agent.fallback = self
                .agent_inner(fallback, orch, None, inherited, visiting)
                .map(Box::new);
        }
        visiting.pop();
        Some(agent)
    }
}

fn apply_override(agent: &mut ResolvedAgent, rule: &AgentOverride) {
    if let Some(harness) = rule.harness {
        agent.harness = harness;
    }
    if let Some(command) = &rule.command {
        agent.command = Some(command.clone());
    }
    if let Some(model) = &rule.model {
        agent.model = Some(model.clone());
    }
    if let Some(effort) = &rule.effort {
        agent.effort = Some(effort.clone());
    }
    if let Some(permissions) = &rule.permissions {
        agent.permissions = agent.permissions.overlay(permissions);
    }
    if let Some(tools) = &rule.tools {
        agent.tools = agent.tools.overlay(tools);
    }
}

#[cfg(test)]
mod tests;
