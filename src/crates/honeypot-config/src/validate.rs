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
    "workstreams.md",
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
mod tests {
    use super::*;
    use crate::loader::{Severity, load_root};
    use std::fs;

    fn write(root: &Path, rel: &str, content: &str) {
        let path = root.join(rel);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn errors(root: &Path) -> Vec<String> {
        let mut catalog = load_root(root);
        validate(&mut catalog);
        catalog
            .diagnostics
            .into_iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.message_in("en"))
            .collect()
    }

    #[test]
    fn example_root_is_valid() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root");
        let mut catalog = load_root(&root);
        validate(&mut catalog);
        assert!(catalog.diagnostics.is_empty(), "{:#?}", catalog.diagnostics);
        assert!(catalog.projects.contains_key("demo"));
    }

    #[test]
    fn detects_recursion() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "orchestrations/a.yaml",
            "name: a\nsteps:\n  - { id: x, type: orchestration, use: b }\n",
        );
        write(
            dir.path(),
            "orchestrations/b.yaml",
            "name: b\nsteps:\n  - { id: y, type: orchestration, use: a }\n",
        );
        let errs = errors(dir.path());
        assert!(errs.iter().any(|e| e.contains("recursion")), "{errs:#?}");
    }

    #[test]
    fn diagnostic_renders_in_both_languages() {
        let d = Diagnostic::error("agents/dev.yaml", "config.diag.unknown_fallback_agent")
            .arg("name", "ghost");
        assert_eq!(d.key, "config.diag.unknown_fallback_agent");
        assert_eq!(d.message_in("en"), "fallback agent \"ghost\" not found");
        assert_eq!(d.message_in("fr"), "agent remplaçant « ghost » introuvable");
    }

    #[test]
    fn detects_bad_goto_and_missing_artifact() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "agents/dev.yaml", "name: dev\nharness: fake\n");
        write(
            dir.path(),
            "orchestrations/o.yaml",
            r#"
name: o
steps:
  - { id: code, type: agent, agent: dev, input: plan.md }
  - { id: ok, type: human_gate, on_reject: { goto: nowhere } }
"#,
        );
        let errs = errors(dir.path());
        assert!(errs.iter().any(|e| e.contains("nowhere")), "{errs:#?}");
        assert!(errs.iter().any(|e| e.contains("plan.md")), "{errs:#?}");
    }

    fn diagnostics(root: &Path) -> Vec<(Severity, &'static str, String)> {
        let mut catalog = load_root(root);
        validate(&mut catalog);
        catalog
            .diagnostics
            .into_iter()
            .map(|d| (d.severity, d.key, d.message_in("en")))
            .collect()
    }

    fn has(diags: &[(Severity, &'static str, String)], severity: Severity, key: &str) -> bool {
        diags.iter().any(|(s, k, _)| *s == severity && *k == key)
    }

    #[test]
    fn skills_are_loaded_and_checked() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "skills/tdd/SKILL.md", "---\nname: tdd\n---\n");
        write(dir.path(), "skills/not-a-skill/readme.txt", "x");
        write(dir.path(), "projects/p/project.yaml", "name: P\n");
        write(dir.path(), "projects/p/skills/local/SKILL.md", "x");
        write(
            dir.path(),
            "agents/dev.yaml",
            "name: dev\nharness: claude\nskills: [tdd, ghost]\n",
        );
        write(
            dir.path(),
            "projects/p/agents/pdev.yaml",
            "name: pdev\nharness: claude\nskills: [tdd, local]\n",
        );
        let catalog = load_root(dir.path());
        assert_eq!(catalog.skills.keys().collect::<Vec<_>>(), ["tdd"]);
        assert!(catalog.skills_for(Some("p")).contains_key("local"));
        let diags = diagnostics(dir.path());
        assert!(has(
            &diags,
            Severity::Warning,
            "config.diag.skill_file_missing"
        ));
        let unknown: Vec<_> = diags
            .iter()
            .filter(|(_, k, _)| *k == "config.diag.unknown_skill")
            .collect();
        assert_eq!(unknown.len(), 1, "{diags:#?}");
        assert!(unknown[0].2.contains("ghost"));
        let fr = Diagnostic::error("a", "config.diag.unknown_skill").arg("name", "ghost");
        assert!(fr.message_in("fr").contains("introuvable"));
    }

    #[test]
    fn mcp_servers_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "agents/dev.yaml",
            r#"
name: dev
harness: claude
mcp_servers:
  - { name: honeypot, command: x }
  - { name: files, command: npx, args: [server] }
  - { name: files, command: npx }
  - { name: web, type: http }
  - { name: mixed, type: sse, url: "http://h/sse", command: x }
  - { name: local, url: "http://h" }
"#,
        );
        let diags = diagnostics(dir.path());
        for key in [
            "config.diag.mcp_reserved_name",
            "config.diag.mcp_duplicate_name",
            "config.diag.mcp_missing_url",
            "config.diag.mcp_field_mismatch",
            "config.diag.mcp_missing_command",
        ] {
            assert!(has(&diags, Severity::Error, key), "{key}: {diags:#?}");
        }
    }

    #[test]
    fn bad_mcp_entry_is_a_read_error() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "agents/dev.yaml",
            "name: dev\nharness: claude\nmcp_servers:\n  - { name: x, type: websocket }\n",
        );
        let diags = diagnostics(dir.path());
        assert!(has(&diags, Severity::Error, "config.diag.read_error"));
    }

    #[test]
    fn the_concierge_gets_no_tools_and_no_mcp_servers() {
        let key = "config.diag.concierge_capabilities";
        let dir = tempfile::tempdir().unwrap();
        let template = crate::templates::concierge_agent(HarnessKind::Claude, None, None);
        write(dir.path(), "agents/concierge.yaml", &template);
        assert!(!has(&diagnostics(dir.path()), Severity::Error, key));

        let with_tools = "name: concierge\nharness: claude\ntools:\n  allow: [Read]\n";
        write(dir.path(), "agents/concierge.yaml", with_tools);
        assert!(has(&diagnostics(dir.path()), Severity::Error, key));

        let with_mcp = "name: concierge\nharness: claude\nmcp_servers:\n  - name: gh\n    \
                        command: gh-mcp\n";
        write(dir.path(), "agents/concierge.yaml", with_mcp);
        assert!(has(&diagnostics(dir.path()), Severity::Error, key));

        // Another agent may have both.
        write(dir.path(), "agents/concierge.yaml", &template);
        write(
            dir.path(),
            "agents/dev.yaml",
            "name: dev\nharness: claude\ntools:\n  allow: [Read]\n",
        );
        assert!(!has(&diagnostics(dir.path()), Severity::Error, key));
    }

    #[test]
    fn tools_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "skills/tdd/SKILL.md", "x");
        write(
            dir.path(),
            "agents/dev.yaml",
            r#"
name: dev
harness: claude
skills: [tdd]
tools:
  allow: [Read, Edit, mcp__github__search]
  deny: [WebFetch, "mcp__*"]
"#,
        );
        let diags = diagnostics(dir.path());
        assert!(has(
            &diags,
            Severity::Error,
            "config.diag.tools_deny_honeypot"
        ));
        assert!(has(
            &diags,
            Severity::Warning,
            "config.diag.tools_allow_mcp"
        ));
        assert!(has(
            &diags,
            Severity::Warning,
            "config.diag.skills_need_skill_tool"
        ));
    }

    #[test]
    fn unsupported_options_warn_per_harness() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "skills/tdd/SKILL.md", "x");
        let body = "skills: [tdd]\nmcp_servers: [{ name: f, command: x }]\n\
                    tools: { allow: [Read], deny: [WebSearch, WebFetch] }\nuser_settings: false\n";
        write(
            dir.path(),
            "agents/codex.yaml",
            &format!("name: codex\nharness: codex\n{body}"),
        );
        write(
            dir.path(),
            "agents/pi.yaml",
            &format!("name: pi\nharness: pi\n{body}"),
        );
        write(
            dir.path(),
            "agents/claude.yaml",
            &format!("name: claude\nharness: claude\n{body}"),
        );
        let mut catalog = load_root(dir.path());
        validate(&mut catalog);
        let fields = |file: &str| -> Vec<String> {
            catalog
                .diagnostics
                .iter()
                .filter(|d| d.path.ends_with(file))
                .filter(|d| {
                    matches!(
                        d.key,
                        "config.diag.harness_option_unsupported"
                            | "config.diag.harness_tool_unsupported"
                    )
                })
                .map(|d| {
                    d.args
                        .iter()
                        .map(|(_, v)| v.clone())
                        .collect::<Vec<_>>()
                        .join(" ")
                })
                .collect()
        };
        assert!(fields("claude.yaml").is_empty());
        assert_eq!(
            fields("codex.yaml"),
            [
                "codex skills",
                "codex tools.allow",
                "codex user_settings",
                "codex WebFetch"
            ]
        );
        assert_eq!(fields("pi.yaml").len(), 5);
        assert!(
            catalog
                .diagnostics
                .iter()
                .all(|d| d.severity == Severity::Warning),
            "{:#?}",
            catalog.diagnostics
        );
    }

    #[test]
    fn project_redefinition_replaces_root_agent() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "agents/dev.yaml",
            "name: dev\nharness: claude\n",
        );
        write(dir.path(), "projects/p/project.yaml", "name: P\n");
        write(
            dir.path(),
            "projects/p/agents/dev.yaml",
            "name: dev\nharness: codex\n",
        );
        let catalog = load_root(dir.path());
        let agents = catalog.agents_for(Some("p"));
        assert_eq!(
            agents["dev"].value.harness,
            honeypot_core::HarnessKind::Codex
        );
    }
}
