use super::*;
use crate::loader::load_root;
use crate::model::{PermissionMode, PermissionRule};
use std::fs;
use std::path::Path;

fn write(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn example() -> Catalog {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/root");
    load_root(root)
}

fn mode(m: PermissionMode) -> Option<PermissionRule> {
    Some(PermissionRule::Mode(m))
}

fn agent_step<'a>(steps: &'a [ResolvedStep], id: &str) -> &'a ResolvedAgentStep {
    steps
        .iter()
        .find_map(|s| match s {
            ResolvedStep::Agent(a) if a.id == id => Some(a),
            _ => None,
        })
        .unwrap_or_else(|| panic!("agent step {id}"))
}

/// A project with agent `a` (claude/sonnet, network ask) and a child orchestration `child`
/// inside `parent`; `extra` lets each test add its overrides.
fn layered(project_extra: &str, child_extra: &str, parent_extra: &str) -> Catalog {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(
        r,
        "agents/a.yaml",
        "name: a\nharness: claude\nmodel: sonnet\npermissions: { network: ask }\n",
    );
    write(
        r,
        "projects/p/project.yaml",
        &format!("name: P\n{project_extra}\n"),
    );
    write(
        r,
        "orchestrations/child.yaml",
        &format!("name: child\n{child_extra}\nsteps:\n  - {{ id: s, type: agent, agent: a }}\n"),
    );
    write(
        r,
        "orchestrations/parent.yaml",
        &format!(
            "name: parent\nsteps:\n  - {{ id: c, type: orchestration, use: child{parent_extra} }}\n"
        ),
    );
    let catalog = load_root(r);
    assert!(catalog.diagnostics.is_empty(), "{:#?}", catalog.diagnostics);
    // Keep the tempdir alive no longer: everything is loaded in memory.
    catalog
}

fn child_agent(resolved: &ResolvedOrchestration) -> &ResolvedAgent {
    let ResolvedStep::Orchestration(sub) = &resolved.root.steps[0] else {
        panic!("sub-orchestration expected")
    };
    &agent_step(&sub.scope.steps, "s").agent
}

#[test]
fn resolves_one_agent_with_the_project_rules() {
    let catalog = layered("permissions: { network: allow }", "", "");
    let agent = resolve_agent(&catalog, "p", "a").unwrap().unwrap();
    assert_eq!(agent.model.as_deref(), Some("sonnet"));
    assert_eq!(agent.permissions.network, mode(PermissionMode::Allow));
    assert_eq!(resolve_agent(&catalog, "p", "chat").unwrap(), None);
    assert!(matches!(
        resolve_agent(&catalog, "nope", "a"),
        Err(ResolveError::UnknownProject(_))
    ));
}

#[test]
fn lists_every_agent_of_the_project_outside_the_hash() {
    let catalog = layered("permissions: { network: allow }", "", "");
    let mut resolved = resolve(&catalog, "p", "parent").unwrap();
    assert_eq!(resolved.agents.len(), 1);
    assert_eq!(
        resolved.agents[0].permissions.network,
        mode(PermissionMode::Allow)
    );
    assert!(resolved.verify_hash());
    resolved.agents.clear();
    assert!(resolved.verify_hash());
    // Configurations frozen before the list existed still load.
    let json = serde_json::to_value(&resolved).unwrap();
    assert!(json.get("agents").is_none());
    serde_json::from_value::<ResolvedOrchestration>(json).unwrap();
}

#[test]
fn the_revision_follows_everything_a_run_is_made_of() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    let agent = |name: &str, network: &str| {
        let text =
            format!("name: {name}\nharness: claude\npermissions: {{ network: {network} }}\n");
        write(r, &format!("agents/{name}.yaml"), &text);
    };
    let child = |step: &str| {
        let text = format!("name: child\nsteps:\n  - {{ id: {step}, type: agent, agent: a }}\n");
        write(r, "orchestrations/child.yaml", &text);
    };
    agent("a", "ask");
    agent("other", "ask");
    child("s");
    write(r, "projects/p/project.yaml", "name: P\n");
    write(
        r,
        "orchestrations/parent.yaml",
        "name: parent\nsteps:\n  - { id: c, type: orchestration, use: child }\n",
    );
    let revision = || resolve(&load_root(r), "p", "parent").unwrap().revision();

    let mut seen = vec![revision()];
    assert_eq!(revision(), seen[0], "read twice, nothing changed");
    child("t");
    seen.push(revision());
    agent("a", "allow");
    seen.push(revision());
    // No step runs it, but an agent of the run may create it.
    agent("other", "allow");
    seen.push(revision());
    let different: std::collections::BTreeSet<_> = seen.iter().collect();
    assert_eq!(different.len(), seen.len(), "{seen:?}");
}

#[test]
fn resolves_feature_standard_for_demo() {
    let catalog = example();
    let r = resolve(&catalog, "demo", "feature-standard").unwrap();
    assert_eq!(r.format, RESOLVED_FORMAT);
    assert!(r.verify_hash());
    assert!(r.hash.starts_with("sha256:"));
    assert_eq!(r.project.key, "demo");
    assert_eq!(r.project.max_agents, Some(3));
    assert_eq!(r.project.repos[0].checks["test"], "npm test");
    assert_eq!(r.root.steps.len(), 8);

    // Step override beats the definition; project `network: allow` beats the agent's `ask`.
    let spec = agent_step(&r.root.steps, "spec");
    assert_eq!(spec.agent.name, "analyst");
    assert_eq!(spec.agent.harness, HarnessKind::Codex);
    assert_eq!(spec.agent.model.as_deref(), Some("gpt-5"));
    assert_eq!(spec.agent.permissions.network, mode(PermissionMode::Allow));
    assert!(spec.agent.instructions.is_some());

    let ResolvedStep::Supervised(sup) = &r.root.steps[2] else {
        panic!("supervised expected")
    };
    assert_eq!(sup.supervisor.name, "supervisor");
    assert_eq!(sup.allowed_agents[0].name, "dev");
    assert_eq!(sup.max_agents, Some(4));
    // The report the last gate shows.
    assert_eq!(sup.output.iter().collect::<Vec<_>>(), ["summary.md"]);
    // The fallback is resolved in full.
    let fallback = sup.allowed_agents[0].fallback.as_ref().unwrap();
    assert_eq!(fallback.name, "dev-codex");

    // The sub-orchestration is unfolded; the parent overrides `reviewer`'s model.
    let ResolvedStep::Orchestration(sub) = &r.root.steps[4] else {
        panic!("sub-orchestration expected")
    };
    assert_eq!(sub.scope.name, "adversarial-review");
    assert_eq!(sub.scope.input_mapping["plan"], "plan.md");
    let ResolvedStep::Loop(l) = &sub.scope.steps[0] else {
        panic!("loop expected")
    };
    assert_eq!(l.max_iterations, 3);
    let rel = agent_step(&l.steps, "reviewer");
    assert_eq!(rel.agent.model.as_deref(), Some("opus"));
}

#[test]
fn override_priority_project_beats_agent() {
    let c = layered("agents:\n  a: { model: project-model }", "", "");
    let r = resolve(&c, "p", "parent").unwrap();
    assert_eq!(child_agent(&r).model.as_deref(), Some("project-model"));
}

#[test]
fn override_priority_child_beats_project() {
    let c = layered(
        "agents:\n  a: { model: project-model }",
        "override:\n  a: { model: child-model }",
        "",
    );
    let r = resolve(&c, "p", "parent").unwrap();
    assert_eq!(child_agent(&r).model.as_deref(), Some("child-model"));
}

#[test]
fn override_priority_parent_beats_child() {
    let c = layered(
        "agents:\n  a: { model: project-model }",
        "override:\n  a: { model: child-model, harness: codex }",
        ", override: { a: { model: parent-model } }",
    );
    let r = resolve(&c, "p", "parent").unwrap();
    let a = child_agent(&r);
    assert_eq!(a.model.as_deref(), Some("parent-model"));
    // Fields the parent leaves unset still come from the child.
    assert_eq!(a.harness, HarnessKind::Codex);
}

#[test]
fn tools_override_field_by_field() {
    let c = layered(
        "agents:\n  a: { tools: { allow: [Read, Edit], deny: [WebFetch] } }",
        "",
        ", override: { a: { tools: { deny: [WebSearch] } } }",
    );
    let r = resolve(&c, "p", "parent").unwrap();
    let tools = &child_agent(&r).tools;
    assert_eq!(tools.allow, Some(vec!["Read".into(), "Edit".into()]));
    assert_eq!(tools.deny, Some(vec!["WebSearch".into()]));
}

#[test]
fn skills_and_mcp_servers_are_resolved() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "skills/tdd/SKILL.md", "root");
    write(r, "skills/shared/SKILL.md", "root");
    write(r, "projects/p/project.yaml", "name: P\n");
    write(r, "projects/p/skills/tdd/SKILL.md", "project");
    write(
        r,
        "agents/a.yaml",
        "name: a\nharness: claude\nskills: [tdd, shared]\n\
             mcp_servers: [{ name: web, type: http, url: 'http://h/mcp' }]\n",
    );
    write(
        r,
        "orchestrations/o.yaml",
        "name: o\nsteps:\n  - { id: s, type: agent, agent: a }\n",
    );
    let catalog = load_root(r);
    let resolved = resolve(&catalog, "p", "o").unwrap();
    let agent = &agent_step(&resolved.root.steps, "s").agent;
    // The project's skill wins over the root's.
    assert_eq!(agent.skill_dirs["tdd"], r.join("projects/p/skills/tdd"));
    assert_eq!(agent.skill_dirs["shared"], r.join("skills/shared"));
    assert_eq!(agent.mcp_servers[0].url.as_deref(), Some("http://h/mcp"));

    // An unknown skill makes the resolution fail.
    write(
        r,
        "agents/a.yaml",
        "name: a\nharness: claude\nskills: [ghost]\n",
    );
    let catalog = load_root(r);
    let Err(ResolveError::InvalidCatalog(diags)) = resolve(&catalog, "p", "o") else {
        panic!("unknown skill must fail")
    };
    assert_eq!(diags[0].key, "config.diag.unknown_skill");
}

#[test]
fn a_launch_can_choose_the_engine_of_a_single_agent() {
    let c = layered("", "", "");
    let high = || Some(Effort::new("high").unwrap());
    let mut alone = resolve(&c, "p", "agent:a").unwrap();
    let before = alone.hash.clone();
    assert!(!alone.set_single_agent_engine(Some(HarnessKind::Acp), None, None, None));
    assert_eq!(alone.hash, before);
    assert!(alone.set_single_agent_engine(
        Some(HarnessKind::Codex),
        Some("opus".into()),
        high(),
        None
    ));
    let agent = &agent_step(&alone.root.steps, "work").agent;
    assert_eq!(agent.harness, HarnessKind::Codex);
    assert_eq!(agent.model.as_deref(), Some("opus"));
    assert_eq!(agent.effort, high());
    assert_ne!(alone.hash, before);
    assert!(alone.verify_hash());
    let policy = PermissionPolicy {
        git_push: Some(crate::model::PermissionRule::Mode(
            crate::model::PermissionMode::Deny,
        )),
        ..Default::default()
    };
    assert!(alone.set_single_agent_engine(None, None, None, Some(policy.clone())));
    assert_eq!(
        agent_step(&alone.root.steps, "work").agent.permissions,
        policy
    );
    assert!(alone.verify_hash());

    // The agents of a recipe keep their own.
    let mut recipe = resolve(&c, "p", "parent").unwrap();
    let before = recipe.clone();
    assert!(!recipe.set_single_agent_engine(None, Some("opus".into()), high(), None));
    assert_eq!(recipe, before);
}

#[test]
fn override_priority_agent_is_lowest() {
    let c = layered("", "", "");
    let r = resolve(&c, "p", "parent").unwrap();
    let a = child_agent(&r);
    assert_eq!(a.model.as_deref(), Some("sonnet"));
    assert_eq!(a.harness, HarnessKind::Claude);
}

#[test]
fn override_priority_applies_to_permissions_too() {
    let c = layered(
        "permissions: { network: allow }",
        "override:\n  a: { permissions: { network: deny } }",
        ", override: { a: { permissions: { network: ask } } }",
    );
    let r = resolve(&c, "p", "parent").unwrap();
    assert_eq!(
        child_agent(&r).permissions.network,
        mode(PermissionMode::Ask)
    );
}

#[test]
fn grandparent_beats_parent() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "agents/a.yaml", "name: a\nharness: claude\nmodel: m0\n");
    write(r, "projects/p/project.yaml", "name: P\n");
    write(
        r,
        "orchestrations/leaf.yaml",
        "name: leaf\nsteps:\n  - { id: s, type: agent, agent: a }\n",
    );
    write(
        r,
        "orchestrations/mid.yaml",
        "name: mid\nsteps:\n  - { id: l, type: orchestration, use: leaf, override: { a: { model: from-mid } } }\n",
    );
    write(
        r,
        "orchestrations/top.yaml",
        "name: top\nsteps:\n  - { id: m, type: orchestration, use: mid, override: { a: { model: from-top } } }\n",
    );
    let catalog = load_root(r);
    let resolved = resolve(&catalog, "p", "top").unwrap();
    let ResolvedStep::Orchestration(mid) = &resolved.root.steps[0] else {
        panic!()
    };
    let ResolvedStep::Orchestration(leaf) = &mid.scope.steps[0] else {
        panic!()
    };
    assert_eq!(
        agent_step(&leaf.scope.steps, "s").agent.model.as_deref(),
        Some("from-top")
    );
}

#[test]
fn nested_sub_orchestration_keeps_its_own_limits() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "agents/a.yaml", "name: a\nharness: fake\n");
    write(r, "projects/p/project.yaml", "name: P\n");
    write(
        r,
        "orchestrations/inner.yaml",
        r#"
name: inner
inputs: [x]
outputs: [y]
max_agents: 2
steps:
  - id: lp
    type: loop
    max_iterations: 5
    steps:
      - { id: w, type: supervised, supervisor: a, max_agents: 7 }
"#,
    );
    write(
        r,
        "orchestrations/outer.yaml",
        r#"
name: outer
max_agents: 9
steps:
  - { id: i, type: orchestration, use: inner, inputs: { x: task.md } }
  - id: lp
    type: loop
    max_iterations: 2
    steps:
      - { id: w, type: supervised, supervisor: a, max_agents: 1 }
"#,
    );
    let catalog = load_root(r);
    let resolved = resolve(&catalog, "p", "outer").unwrap();
    assert_eq!(resolved.root.max_agents, Some(9));
    let ResolvedStep::Orchestration(inner) = &resolved.root.steps[0] else {
        panic!()
    };
    assert_eq!(inner.scope.max_agents, Some(2));
    assert_eq!(inner.scope.inputs, ["x"]);
    assert_eq!(inner.scope.outputs, ["y"]);
    assert_eq!(inner.scope.input_mapping["x"], "task.md");
    let ResolvedStep::Loop(l) = &inner.scope.steps[0] else {
        panic!()
    };
    assert_eq!(l.max_iterations, 5);
    let ResolvedStep::Supervised(s) = &l.steps[0] else {
        panic!()
    };
    assert_eq!(s.max_agents, Some(7));
    let ResolvedStep::Loop(outer_loop) = &resolved.root.steps[1] else {
        panic!()
    };
    assert_eq!(outer_loop.max_iterations, 2);
}

#[test]
fn learned_permissions_are_merged() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(
        r,
        "agents/a.yaml",
        r#"
name: a
harness: claude
permissions:
  run_commands: ["npm test"]
  network: ask
  git_push: deny
learned_permissions:
  run_commands: ["cargo build"]
  network: allow
  git_push: allow
"#,
    );
    write(
        r,
        "projects/p/project.yaml",
        "name: P\nlearned_permissions:\n  run_commands: [\"cargo test\", \"npm test\"]\n  delete_files: allow\n",
    );
    write(
        r,
        "orchestrations/o.yaml",
        "name: o\nsteps:\n  - { id: s, type: agent, agent: a }\n",
    );
    let catalog = load_root(r);
    assert!(catalog.diagnostics.is_empty(), "{:#?}", catalog.diagnostics);
    let resolved = resolve(&catalog, "p", "o").unwrap();
    let p = &agent_step(&resolved.root.steps, "s").agent.permissions;
    assert_eq!(
        p.run_commands,
        Some(PermissionRule::Patterns(vec![
            "cargo build".into(),
            "cargo test".into(),
            "npm test".into()
        ]))
    );
    // A learned `allow` replaces `ask`, but never loosens an explicit `deny`.
    assert_eq!(p.network, mode(PermissionMode::Allow));
    assert_eq!(p.git_push, mode(PermissionMode::Deny));
    assert_eq!(p.delete_files, mode(PermissionMode::Allow));
    assert_eq!(
        resolved.project.permissions.delete_files,
        mode(PermissionMode::Allow)
    );
}

#[test]
fn resolution_is_deterministic() {
    let catalog = example();
    let a = resolve(&catalog, "demo", "feature-standard").unwrap();
    let b = resolve(&example(), "demo", "feature-standard").unwrap();
    assert_eq!(a.canonical_json(), b.canonical_json());
    assert_eq!(
        serde_json::to_string_pretty(&a).unwrap(),
        serde_json::to_string_pretty(&b).unwrap()
    );
    assert_eq!(a.hash, b.hash);
    // Round trip through the journal.
    let back: ResolvedOrchestration =
        serde_json::from_str(&serde_json::to_string(&a).unwrap()).unwrap();
    assert_eq!(back, a);
    assert!(back.verify_hash());
}

#[test]
fn hash_changes_with_content() {
    let catalog = example();
    let a = resolve(&catalog, "demo", "feature-standard").unwrap();
    let other = resolve(&catalog, "demo", "adversarial-review").unwrap();
    assert_ne!(a.hash, other.hash);
    let mut tampered = a.clone();
    tampered.root.max_agents = Some(99);
    assert!(!tampered.verify_hash());
}

#[test]
fn yaml_edit_after_resolution_has_no_effect() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(
        r,
        "agents/a.yaml",
        "name: a\nharness: claude\nmodel: sonnet\n",
    );
    write(r, "projects/p/project.yaml", "name: P\n");
    write(
        r,
        "orchestrations/o.yaml",
        "name: o\nsteps:\n  - { id: s, type: agent, agent: a }\n",
    );
    let frozen = resolve(&load_root(r), "p", "o").unwrap();
    let frozen_json = serde_json::to_string(&frozen).unwrap();

    write(
        r,
        "agents/a.yaml",
        "name: a\nharness: codex\nmodel: changed\n",
    );
    // The frozen value is owned data: it did not move...
    assert_eq!(serde_json::to_string(&frozen).unwrap(), frozen_json);
    assert_eq!(
        agent_step(&frozen.root.steps, "s").agent.model.as_deref(),
        Some("sonnet")
    );
    // ...and a new resolution sees the edit, with another hash.
    let again = resolve(&load_root(r), "p", "o").unwrap();
    assert_eq!(
        agent_step(&again.root.steps, "s").agent.model.as_deref(),
        Some("changed")
    );
    assert_ne!(again.hash, frozen.hash);
}

#[test]
fn unknown_project_and_orchestration() {
    let catalog = example();
    let err = resolve(&catalog, "nope", "feature-standard").unwrap_err();
    assert_eq!(err, ResolveError::UnknownProject("nope".into()));
    assert!(err.message_in("en").contains("nope"));
    assert!(err.message_in("fr").contains("introuvable"));
    assert_eq!(
        err.diagnostics(&catalog)[0].key,
        "config.diag.resolve_unknown_project"
    );

    let err = resolve(&catalog, "demo", "nope").unwrap_err();
    assert!(matches!(err, ResolveError::UnknownOrchestration { .. }));
    assert!(err.message_in("en").contains("nope"));
}

#[test]
fn one_agent_runs_without_a_recipe() {
    let catalog = layered("permissions: { network: allow }", "", "");
    let resolved = resolve(&catalog, "p", "agent:a").unwrap();
    assert_eq!(resolved.root.name, "agent:a");
    assert_eq!(resolved.root.steps.len(), 2);
    let agent = &agent_step(&resolved.root.steps, "work").agent;
    assert_eq!(agent.name, "a");
    // The rules of the project apply as in a recipe.
    assert_eq!(agent.permissions.network, mode(PermissionMode::Allow));
    let ResolvedStep::HumanGate(gate) = &resolved.root.steps[1] else {
        panic!("a review expected")
    };
    assert_eq!(gate.on_reject, OnReject::Goto("work".into()));
    assert!(resolved.verify_hash());

    assert!(matches!(
        resolve(&catalog, "p", "agent:nope").unwrap_err(),
        ResolveError::UnknownOrchestration { .. }
    ));
}

#[test]
fn inconsistent_catalog_gives_diagnostics() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "projects/p/project.yaml", "name: P\n");
    write(
        r,
        "orchestrations/a.yaml",
        r#"
name: a
steps:
  - { id: x, type: agent, agent: ghost }
  - { id: y, type: orchestration, use: b }
  - { id: z, type: orchestration, use: missing }
  - { id: w, type: action, action: git_push, repo: nowhere }
"#,
    );
    write(
        r,
        "orchestrations/b.yaml",
        "name: b\nsteps:\n  - { id: back, type: orchestration, use: a }\n",
    );
    let catalog = load_root(r);
    let err = resolve(&catalog, "p", "a").unwrap_err();
    let ResolveError::InvalidCatalog(diags) = &err else {
        panic!("{err:?}")
    };
    let keys: Vec<&str> = diags.iter().map(|d| d.key).collect();
    for key in [
        "config.diag.unknown_agent",
        "config.diag.recursion",
        "config.diag.unknown_sub_orchestration",
        "config.diag.repo_not_in_project",
    ] {
        assert!(keys.contains(&key), "{key} in {keys:?}");
    }
    assert!(err.message_in("fr").contains("problème"));
}

#[test]
fn depth_limit_is_enforced() {
    let dir = tempfile::tempdir().unwrap();
    let r = dir.path();
    write(r, "projects/p/project.yaml", "name: P\n");
    for (name, next) in [
        ("l1", Some("l2")),
        ("l2", Some("l3")),
        ("l3", Some("l4")),
        ("l4", None),
    ] {
        let body = match next {
            Some(n) => format!("  - {{ id: c, type: orchestration, use: {n} }}\n"),
            None => "  - { id: h, type: human_gate }\n".into(),
        };
        write(
            r,
            &format!("orchestrations/{name}.yaml"),
            &format!("name: {name}\nsteps:\n{body}"),
        );
    }
    let catalog = load_root(r);
    let err = resolve(&catalog, "p", "l1").unwrap_err();
    let ResolveError::InvalidCatalog(diags) = err else {
        panic!()
    };
    assert_eq!(diags[0].key, "config.diag.depth_exceeded");
    // A larger limit accepts it.
    assert!(resolve_with(&catalog, "p", "l1", ResolveOptions { max_depth: 4 }).is_ok());
}
