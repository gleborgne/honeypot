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

use crate::loader::{Catalog, ConfigFile, Diagnostic, PROJECT_FILE};
use crate::model::{
    ActionKind, AgentDef, ExitCondition, OnError, OnReject, Orchestration, ProjectConfig, Step,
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
    orchestrations: BTreeMap<&'a str, &'a ConfigFile<Orchestration>>,
    project: Option<&'a ProjectConfig>,
}

impl View<'_> {
    fn check_agent(&self, agent: &ConfigFile<AgentDef>, out: &mut Vec<Diagnostic>) {
        if let Some(fallback) = &agent.value.fallback
            && !self.agents.contains_key(fallback.as_str())
        {
            out.push(
                Diagnostic::error(&agent.path, "config.diag.unknown_fallback_agent")
                    .arg("name", fallback),
            );
        }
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
                if let Some(repo) = &s.repo
                    && self.repo_missing(repo)
                {
                    problems.push(self.repo_problem(&err, repo));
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

    #[test]
    fn project_redefinition_replaces_root_agent() {
        let dir = tempfile::tempdir().unwrap();
        write(
            dir.path(),
            "agents/dev.yaml",
            "name: dev\nharness: claude\n",
        );
        write(dir.path(), "projets/p/projet.yaml", "name: P\n");
        write(
            dir.path(),
            "projets/p/agents/dev.yaml",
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
