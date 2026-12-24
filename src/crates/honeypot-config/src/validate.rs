//! Consistency rules of `honeypot validate` (spec §7).
//!
//! Checks:
//! - unique step ids, and `goto` targets that are steps of the same orchestration;
//! - that agents, supervisors, fallbacks (`fallback`) and sub-orchestrations exist;
//! - no recursion between orchestrations, and the maximum depth;
//! - that every expected artifact is produced by a previous step (or provided by the engine);
//! - the repositories named by `workdir` / `repo` (inside a project).
//!
//! Problems are reported as structured [`Diagnostic`]s (message key + arguments), rendered in the
//! user's language at display time.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use honeypot_core::capabilities::{
    antigravity_deny_unsupported, codex_tool_switch, hides_honeypot_tools,
};
use honeypot_core::command_line::split_command;
use honeypot_core::concierge::CONCIERGE_AGENT;
use honeypot_core::{AgentOption, HONEYPOT_MCP_SERVER, HarnessKind};

use crate::loader::{Catalog, ConfigFile, Diagnostic, PROJECT_FILE, Skill};
use crate::model::{
    ActionKind, ActionStep, AgentDef, ExitCondition, McpServer, McpTransport, OnError, OnReject,
    Orchestration, ProjectConfig, Step,
};

/// Default maximum nesting depth of sub-orchestrations.
pub const DEFAULT_MAX_DEPTH: usize = 3;

/// Virtual artifacts provided by the engine (§7). `summary.md` comes from the reporter agent.
pub const VIRTUAL_ARTIFACTS: &[&str] = &[
    "task.md",
    "execution.diff",
    "human_feedback.md",
    "summary.md",
];

/// Runs all checks and appends the problems to `catalog.diagnostics`.
pub fn validate(catalog: &mut Catalog) {
    let mut out = Vec::new();

    // Root view: shared agents and orchestrations.
    let root_view = View {
        agents: catalog.agents_for(None),
        skills: catalog.skills_for(None),
        orchestrations: catalog.orchestrations_for(None),
        project: None,
    };
    for agent in catalog.agents.values() {
        root_view.check_agent(agent, &mut out);
    }
    for orch in catalog.orchestrations.values() {
        root_view.check_orchestration(orch, &mut out);
    }

    // View of each project: only what the project redefines.
    for (key, project) in &catalog.projects {
        let view = View {
            agents: catalog.agents_for(Some(key)),
            skills: catalog.skills_for(Some(key)),
            orchestrations: catalog.orchestrations_for(Some(key)),
            project: Some(&project.config.value),
        };
        for agent in project.agents.values() {
            view.check_agent(agent, &mut out);
        }
        for orch in project.orchestrations.values() {
            view.check_orchestration(orch, &mut out);
        }
    }

    catalog.diagnostics.extend(out);
}

struct View<'a> {
    agents: BTreeMap<&'a str, &'a ConfigFile<AgentDef>>,
    skills: BTreeMap<&'a str, &'a Skill>,
    orchestrations: BTreeMap<&'a str, &'a ConfigFile<Orchestration>>,
    project: Option<&'a ProjectConfig>,
}

impl View<'_> {
    fn check_agent(&self, agent: &ConfigFile<AgentDef>, out: &mut Vec<Diagnostic>) {
        let path = agent.path.as_path();
        let def = &agent.value;
        if let Some(fallback) = &def.fallback
            && !self.agents.contains_key(fallback.as_str())
        {
            out.push(
                Diagnostic::error(path, "config.diag.unknown_fallback_agent").arg("name", fallback),
            );
        }
        for skill in &def.skills {
            if !self.skills.contains_key(skill.as_str()) {
                out.push(Diagnostic::error(path, "config.diag.unknown_skill").arg("name", skill));
            }
        }
        check_mcp_servers(path, &def.mcp_servers, out);
        check_concierge(path, def, out);
        check_tools(path, def, out);
        check_harness_support(path, def, out);
        check_command(path, def, out);
    }

    fn check_orchestration(&self, orch: &ConfigFile<Orchestration>, out: &mut Vec<Diagnostic>) {
        let path = orch.path.as_path();
        let o = &orch.value;

        // 1. Unique ids (across all levels of the same orchestration).
        let mut ids = BTreeSet::new();
        walk(&o.steps, &mut |step| {
            if !ids.insert(step.id().to_owned()) {
                out.push(
                    Diagnostic::error(path, "config.diag.duplicate_step_id").arg("id", step.id()),
                );
            }
        });

        // 2. References of each step.
        walk(&o.steps, &mut |step| self.check_step(path, step, &ids, out));

        // 3. Recursion and depth.
        let mut stack = vec![o.name.clone()];
        self.check_calls(path, o, &mut stack, out);

        // 4. Artifacts.
        let mut available: BTreeSet<String> = o.inputs.iter().cloned().collect();
        available.extend(VIRTUAL_ARTIFACTS.iter().map(|s| (*s).to_owned()));
        self.check_artifacts(path, &o.steps, &mut available, out);
        for output in &o.outputs {
            if !available.contains(output) {
                out.push(
                    Diagnostic::warning(path, "config.diag.output_not_produced")
                        .arg("name", output),
                );
            }
        }
    }

    fn check_step(
        &self,
        path: &Path,
        step: &Step,
        ids: &BTreeSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        let id = step.id();
        // Every step problem is an error that carries the step id.
        let err = |key: &'static str| Diagnostic::error(path, key).arg("id", id);
        let mut need_agent = |name: &str, key: &'static str| {
            if !self.agents.contains_key(name) {
                out.push(err(key).arg("name", name));
            }
        };

        match step {
            Step::Agent(s) => need_agent(&s.agent, "config.diag.unknown_agent"),
            Step::Supervised(s) => {
                need_agent(&s.supervisor, "config.diag.unknown_supervisor");
                for a in &s.allowed_agents {
                    need_agent(a, "config.diag.unknown_allowed_agent");
                }
            }
            _ => {}
        }

        let mut problems = Vec::new();
        if let OnError::Goto(target) = step.on_error()
            && !ids.contains(target)
        {
            problems.push(err("config.diag.on_error_goto_unknown").arg("target", target));
        }
        match step {
            Step::HumanGate(s) => {
                if let OnReject::Goto(target) = &s.on_reject
                    && !ids.contains(target)
                {
                    problems.push(err("config.diag.on_reject_goto_unknown").arg("target", target));
                }
                if s.rollback && s.on_reject == OnReject::Abort {
                    problems.push(err("config.diag.rollback_needs_goto"));
                }
            }
            Step::Loop(s) => {
                if s.max_iterations == 0 {
                    problems.push(err("config.diag.max_iterations_zero"));
                }
                if s.steps.is_empty() {
                    problems.push(err("config.diag.empty_loop"));
                }
                let inner: BTreeSet<&str> = s.steps.iter().map(Step::id).collect();
                for cond in &s.until {
                    if let ExitCondition::Verdict { from, .. } = cond
                        && !inner.contains(from.as_str())
                    {
                        problems.push(err("config.diag.verdict_not_in_loop").arg("from", from));
                    }
                }
            }
            Step::Action(s) => {
                if s.action == ActionKind::RunCommand && s.command.is_none() {
                    problems.push(err("config.diag.run_command_missing_command"));
                }
                if s.action == ActionKind::RunChecks && s.command.is_some() {
                    problems.push(err("config.diag.run_checks_with_command"));
                }
                if s.action != ActionKind::RunChecks && !s.checks.is_empty() {
                    problems.push(err("config.diag.checks_need_run_checks"));
                }
                if let Some(repo) = &s.repo
                    && self.repo_missing(repo)
                {
                    problems.push(self.repo_problem(&err, repo));
                }
                if s.action == ActionKind::RunChecks {
                    self.check_names(&err, s, &mut problems);
                }
            }
            Step::Agent(s) => {
                if let Some(repo) = &s.workdir
                    && self.repo_missing(repo)
                {
                    problems.push(self.repo_problem(&err, repo));
                }
            }
            Step::Orchestration(s) => {
                if !self.orchestrations.contains_key(s.use_.as_str()) {
                    problems
                        .push(err("config.diag.unknown_sub_orchestration").arg("name", &s.use_));
                }
                for agent in s.override_.keys() {
                    if !self.agents.contains_key(agent.as_str()) {
                        problems.push(err("config.diag.override_unknown_agent").arg("name", agent));
                    }
                }
            }
            Step::Supervised(_) => {}
        }
        out.extend(problems);
    }

    /// Names listed in `checks:` must be declared by a target repository (known project only).
    fn check_names(
        &self,
        err: &dyn Fn(&'static str) -> Diagnostic,
        step: &ActionStep,
        problems: &mut Vec<Diagnostic>,
    ) {
        let Some(project) = self.project else { return };
        let targets: Vec<_> = project
            .repos
            .iter()
            .filter(|r| step.repo.as_deref().is_none_or(|name| r.name == name))
            .collect();
        for name in &step.checks {
            if !targets.iter().any(|r| r.checks.contains_key(name)) {
                problems.push(err("config.diag.unknown_check").arg("check", name));
            }
        }
    }

    /// Outside a project (shared orchestration) the repositories are not known yet.
    fn repo_missing(&self, repo: &str) -> bool {
        self.project
            .is_some_and(|project| !project.repos.iter().any(|r| r.name == repo))
    }

    fn repo_problem(&self, err: &dyn Fn(&'static str) -> Diagnostic, repo: &str) -> Diagnostic {
        err("config.diag.repo_not_in_project")
            .arg("repo", repo)
            .arg("file", PROJECT_FILE)
    }

    /// Walks sub-orchestration calls: rejects cycles and excessive depth.
    fn check_calls(
        &self,
        path: &Path,
        orch: &Orchestration,
        stack: &mut Vec<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        let mut children = Vec::new();
        walk(&orch.steps, &mut |step| {
            if let Step::Orchestration(s) = step {
                children.push(s.use_.clone());
            }
        });
        for child in children {
            if stack.contains(&child) {
                out.push(
                    Diagnostic::error(path, "config.diag.recursion")
                        .arg("chain", format!("{} → {child}", stack.join(" → "))),
                );
                continue;
            }
            let Some(child_orch) = self.orchestrations.get(child.as_str()) else {
                continue; // Already reported by check_step.
            };
            stack.push(child);
            if stack.len() > DEFAULT_MAX_DEPTH {
                out.push(
                    Diagnostic::error(path, "config.diag.depth_exceeded")
                        .arg("depth", stack.len())
                        .arg("max", DEFAULT_MAX_DEPTH)
                        .arg("chain", stack.join(" → ")),
                );
            } else {
                self.check_calls(path, &child_orch.value, stack, out);
            }
            stack.pop();
        }
    }

    /// Simulates the first pass: each input must exist before the step that uses it.
    fn check_artifacts(
        &self,
        path: &Path,
        steps: &[Step],
        available: &mut BTreeSet<String>,
        out: &mut Vec<Diagnostic>,
    ) {
        for step in steps {
            let (needed, produced): (Vec<&str>, Vec<String>) = match step {
                Step::Agent(s) => (s.input.iter().collect(), s.output.0.clone()),
                Step::Supervised(s) => (s.input.iter().collect(), s.output.0.clone()),
                Step::Action(s) => (s.input.iter().collect(), s.output.0.clone()),
                Step::HumanGate(s) => (s.show.iter().collect(), Vec::new()),
                Step::Orchestration(s) => {
                    let produced = self
                        .orchestrations
                        .get(s.use_.as_str())
                        .map(|c| c.value.outputs.clone())
                        .unwrap_or_default();
                    (s.inputs.values().map(String::as_str).collect(), produced)
                }
                Step::Loop(s) => {
                    self.check_artifacts(path, &s.steps, available, out);
                    continue;
                }
            };
            for name in needed {
                if !available.contains(name) {
                    out.push(
                        Diagnostic::error(path, "config.diag.artifact_not_produced")
                            .arg("id", step.id())
                            .arg("name", name),
                    );
                }
            }
            available.extend(produced);
        }
    }
}

/// `mcp_servers`: unique names, `honeypot` reserved, the fields of each transport.
fn check_mcp_servers(path: &Path, servers: &[McpServer], out: &mut Vec<Diagnostic>) {
    let mut names = BTreeSet::new();
    for server in servers {
        let name = server.name.as_str();
        let err = |key: &'static str| Diagnostic::error(path, key).arg("name", name);
        if name.trim().is_empty() {
            out.push(err("config.diag.mcp_empty_name"));
            continue;
        }
        if name == HONEYPOT_MCP_SERVER {
            out.push(err("config.diag.mcp_reserved_name"));
        }
        if !names.insert(name) {
            out.push(err("config.diag.mcp_duplicate_name"));
        }
        let kind = server.transport.as_str();
        let mismatch = |field: &str| {
            err("config.diag.mcp_field_mismatch")
                .arg("field", field)
                .arg("type", kind)
        };
        match server.transport {
            McpTransport::Stdio => {
                if server
                    .command
                    .as_deref()
                    .is_none_or(|c| c.trim().is_empty())
                {
                    out.push(err("config.diag.mcp_missing_command"));
                }
                if server.url.is_some() {
                    out.push(mismatch("url"));
                }
                if !server.headers.is_empty() {
                    out.push(mismatch("headers"));
                }
            }
            McpTransport::Http | McpTransport::Sse => {
                if server.url.as_deref().is_none_or(|u| u.trim().is_empty()) {
                    out.push(err("config.diag.mcp_missing_url").arg("type", kind));
                }
                if server.command.is_some() {
                    out.push(mismatch("command"));
                }
                if !server.args.is_empty() {
                    out.push(mismatch("args"));
                }
                if !server.env.is_empty() {
                    out.push(mismatch("env"));
                }
            }
        }
    }
}

/// The concierge (spec §17) reads untrusted text (task titles, logs): it never gets a
/// built-in tool or an extra MCP server. The engine starts it with none anyway; a file
/// asking for some is refused so the user is not misled.
fn check_concierge(path: &Path, def: &AgentDef, out: &mut Vec<Diagnostic>) {
    if def.name != CONCIERGE_AGENT {
        return;
    }
    let tools = def.tools.allow.as_ref().is_some_and(|a| !a.is_empty());
    if def.harness == HarnessKind::Acp {
        // HoneyPot cannot take its tools away from such an agent.
        out.push(Diagnostic::error(path, "config.diag.concierge_acp"));
    } else if !def.harness.runs_concierge() {
        out.push(
            Diagnostic::error(path, "config.diag.concierge_harness")
                .arg("harness", def.harness.to_string()),
        );
    }
    if tools || !def.mcp_servers.is_empty() {
        out.push(Diagnostic::error(
            path,
            "config.diag.concierge_capabilities",
        ));
    }
}

/// `tools`: the agent needs HoneyPot's tools; `allow` only covers built-in tools; a skill
/// needs Claude Code's `Skill` tool.
fn check_tools(path: &Path, def: &AgentDef, out: &mut Vec<Diagnostic>) {
    for entry in def.tools.denied() {
        if hides_honeypot_tools(entry) {
            out.push(Diagnostic::error(path, "config.diag.tools_deny_honeypot").arg("name", entry));
        }
    }
    let Some(allow) = &def.tools.allow else {
        return;
    };
    for entry in allow.iter().filter(|e| e.starts_with("mcp__")) {
        out.push(Diagnostic::warning(path, "config.diag.tools_allow_mcp").arg("name", entry));
    }
    if def.harness == HarnessKind::Claude
        && !def.skills.is_empty()
        && !allow.iter().any(|t| t == CLAUDE_SKILL_TOOL)
    {
        out.push(
            Diagnostic::warning(path, "config.diag.skills_need_skill_tool")
                .arg("tool", CLAUDE_SKILL_TOOL),
        );
    }
}

/// Claude Code's tool that loads a skill.
const CLAUDE_SKILL_TOOL: &str = "Skill";

/// `command` starts the agents of the `acp` harness, and only them.
fn check_command(path: &Path, def: &AgentDef, out: &mut Vec<Diagnostic>) {
    let runs = def.command.as_deref().map(|c| split_command(c).is_some());
    match (def.harness, runs) {
        (HarnessKind::Acp, None | Some(false)) => {
            out.push(Diagnostic::error(path, "config.diag.acp_needs_command"));
        }
        (HarnessKind::Acp, Some(true)) | (_, None) => {}
        (harness, Some(_)) => out.push(
            Diagnostic::warning(path, "config.diag.harness_option_unsupported")
                .arg("harness", harness)
                .arg("field", "command"),
        ),
    }
}

/// Options the agent's harness cannot honour (see `HarnessKind::supports`).
fn check_harness_support(path: &Path, def: &AgentDef, out: &mut Vec<Diagnostic>) {
    let used = [
        (AgentOption::McpServers, !def.mcp_servers.is_empty()),
        (AgentOption::Skills, !def.skills.is_empty()),
        (AgentOption::ToolsAllow, def.tools.allow.is_some()),
        (AgentOption::ToolsDeny, !def.tools.denied().is_empty()),
        (AgentOption::NoUserSettings, !def.user_settings),
    ];
    for (option, _) in used
        .iter()
        .filter(|(o, used)| *used && !def.harness.supports(*o))
    {
        out.push(
            Diagnostic::warning(path, "config.diag.harness_option_unsupported")
                .arg("harness", def.harness)
                .arg("field", option.field()),
        );
    }
    // Some denied tools stay available.
    for tool in def.tools.denied() {
        let kept = match def.harness {
            // Codex can only turn off a few built-in tools.
            HarnessKind::Codex => codex_tool_switch(tool).is_none() && !hides_honeypot_tools(tool),
            HarnessKind::Antigravity => antigravity_deny_unsupported(tool),
            // A tool as a whole, not some of its uses (`Bash(rm:*)`).
            HarnessKind::Opencode | HarnessKind::Pi => tool.contains('('),
            _ => false,
        };
        if kept {
            out.push(
                Diagnostic::warning(path, "config.diag.harness_tool_unsupported")
                    .arg("harness", def.harness)
                    .arg("name", tool),
            );
        }
    }
}

/// Visits every step, loops included.
fn walk<'a>(steps: &'a [Step], f: &mut impl FnMut(&'a Step)) {
    for step in steps {
        f(step);
        if let Step::Loop(l) = step {
            walk(&l.steps, f);
        }
    }
}

#[cfg(test)]
mod tests;
