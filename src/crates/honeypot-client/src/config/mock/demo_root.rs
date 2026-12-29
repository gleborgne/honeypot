//! What the demo root folder holds at first: projects, agents, orchestrations.

use super::*;
use honeypot_core::ProjectId;
use serde_json::{Map, Value, json};

impl Default for MockConfig {
    fn default() -> Self {
        let repo = |name: &str, setup: &str| RepoDraft {
            name: name.into(),
            path: format!("~/code/{name}"),
            setup: Some(setup.into()),
            checks: [("test".to_owned(), "cargo test".to_owned())].into(),
        };
        let project = |name: &str, repos: Vec<RepoDraft>, prompt: &str| {
            (
                ProjectConfigDraft {
                    name: name.into(),
                    description: (name == "HoneyPot").then(|| {
                        "Application de bureau qui fait travailler des agents de code sur tes \
                         projets. Tu suis des tâches, pas des agents."
                            .to_owned()
                    }),
                    repos,
                    max_agents: Some(4),
                    other: Map::new(),
                },
                prompt.to_owned(),
            )
        };
        let agent = |name: &str, harness: &str, model: &str, instructions: &str| AgentDraft {
            name: name.into(),
            harness: harness.into(),
            model: Some(model.into()),
            effort: None,
            instructions: Some(instructions.into()),
            fallback: None,
            other: Map::new(),
        };
        let with = |mut def: AgentDraft, other: Value| {
            if let Value::Object(map) = other {
                def.other = map;
            }
            def
        };
        let mut analyst = with(
            agent(
                "analyst",
                "claude",
                "opus",
                "You read the code and write a short spec.\nYou never change a file.",
            ),
            json!({
                "skills": ["spec-writing"],
                "tools": {"allow": ["Read", "Grep", "Glob"]},
                "permissions": {"edit_files": "deny", "run_commands": ["git status*", "git diff*"]},
            }),
        );
        analyst.effort = Some("high".into());
        let mut reviewer = agent(
            "reviewer",
            "codex",
            "gpt-5",
            "You review the diff against the plan.",
        );
        reviewer.fallback = Some("analyst".into());
        let honeypot = ProjectId::from("honeypot");
        Self {
            projects: [
                (
                    honeypot.clone(),
                    project(
                        "HoneyPot",
                        vec![
                            repo("honeypot-core", "cargo fetch"),
                            repo("honeypot-ui", "cargo fetch"),
                        ],
                        "- Rust stable, no unsafe.\n- Run cargo fmt and cargo clippy before finishing a step.\n",
                    ),
                ),
                (
                    ProjectId::from("inwink-front"),
                    project(
                        "Inwink Front",
                        vec![repo("front", "npm ci"), repo("design-system", "npm ci")],
                        "",
                    ),
                ),
                (
                    ProjectId::from("api-events"),
                    project(
                        "API Événements",
                        vec![repo("api", "dotnet restore"), repo("workers", "dotnet restore")],
                        "",
                    ),
                ),
                (
                    ProjectId::from("api"),
                    project("API", vec![repo("api", "dotnet restore")], ""),
                ),
                (
                    ProjectId::from("site-web"),
                    project("Site web", vec![repo("site", "npm ci")], ""),
                ),
            ]
            .into(),
            agents: vec![
                (None, analyst),
                (None, agent("supervisor", "claude", "opus", "You split the plan and delegate.")),
                (None, reviewer),
                (
                    None,
                    with(
                        agent("dev", "claude", "sonnet", "You implement the plan."),
                        // The same rules as `agent_learned` below.
                        json!({"learned_permissions": {
                            "run_commands": [
                                "npm run lint",
                                "cargo clippy --workspace --all-targets -- -D warnings",
                            ],
                            "network": "allow",
                        }}),
                    ),
                ),
                (
                    None,
                    with(
                        agent(
                            "security-reviewer-for-mobile-apps-and-public-apis",
                            "claude",
                            "opus",
                            "You look for security flaws in the mobile apps and the public API.",
                        ),
                        json!({"permissions": {"network": "ask", "git_push": "deny"}}),
                    ),
                ),
                (
                    Some(honeypot.clone()),
                    with(
                        agent("dev", "codex", "gpt-5", "You implement the plan."),
                        json!({
                            "skills": ["rust"],
                            "tools": {"deny": ["WebSearch"]},
                            "permissions": {"edit_files": "workspace", "run_commands": ["cargo *"]},
                            "user_settings": false,
                        }),
                    ),
                ),
            ],
            orchestrations: vec![
                (None, "feature-standard".into(), r#"# Feature workflow of the team.
# Spec, plan review, build with a supervisor, adversarial review, human review, then a PR.
name: feature-standard
description: For a new feature. A spec is written, you approve the plan, several agents code, a reviewer looks for flaws, you review, then a PR.
steps:
  - id: spec
    type: agent
    agent: analyst
    input: task.md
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
    max_agents: 3
    input: plan.md
  - id: review
    type: orchestration
    use: adversarial-review
  - id: relecture-humaine
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
    on_reject: { goto: implementation }
    rollback: true
  - id: push
    type: action
    action: git_push
  - id: pr
    type: action
    action: create_pr
"#.into()),
                (None, "adversarial-review".into(), r#"name: adversarial-review
description: A reviewer looks for flaws, a supervisor has them fixed, until the reviewer approves.
inputs: [plan]
outputs: [verdict, findings]
steps:
  - id: review-loop
    type: loop
    max_iterations: 3
    exit: any
    until:
      - verdict: { from: reviewer, equals: approved }
    steps:
      - id: reviewer
        type: agent
        agent: reviewer
        input: [plan, execution.diff]
        output: [findings, verdict]
      - id: correctif
        type: supervised
        supervisor: supervisor
        allowed_agents: [dev]
        input: findings
"#.into()),
                (None, "bugfix".into(), r#"name: bugfix
description: For a bug. An agent reproduces it with a test, fixes it, then you review.
steps:
  - id: reproduire
    type: agent
    agent: dev
    input: task.md
    output: repro.md
  - id: corriger
    type: agent
    agent: dev
    input: repro.md
  - id: tests
    type: action
    action: run_command
    command: cargo test
    on_error: { retry: 2 }
  - id: relecture-humaine
    type: human_gate
    kind: review
  - id: pr
    type: action
    action: create_pr
"#.into()),
                (
                    None,
                    "migration-progressive-des-services-historiques-vers-la-nouvelle-plateforme"
                        .into(),
                    r#"name: migration-progressive-des-services-historiques-vers-la-nouvelle-plateforme
description: Moves one legacy service at a time to the new platform, with a user checkpoint after every service and a rollback path when the contract tests fail.
steps:
  - id: inventaire-des-dependances-du-service
    type: agent
    agent: security-reviewer-for-mobile-apps-and-public-apis
    input: task.md
    output: inventaire.md
  - id: validation
    type: human_gate
    kind: review
    show: inventaire.md
"#.into(),
                ),
                (Some(honeypot.clone()), "exploration".into(), r#"name: exploration
description: For a question. An agent searches, then writes a report. The code does not change.
steps:
  - id: recherche
    type: agent
    agent: analyst
    input: task.md
    output: notes.md
  - id: rapport
    type: agent
    agent: reviewer
    input: notes.md
    output: summary.md
  - id: lecture
    type: human_gate
    kind: question
    show: summary.md
"#.into()),
                (Some(honeypot.clone()), "watch-ci".into(), r#"name: watch-ci
description: After a PR. HoneyPot waits for the CI and starts an agent to fix it when it fails.
steps:
  - id: attendre-ci
    type: action
    action: wait_ci
    output: ci_logs
  - id: corriger-ci
    type: loop
    max_iterations: 3
    until:
      - command: cargo test
    steps:
      - id: correctif
        type: agent
        agent: dev
        input: ci_logs
  - id: prevenir
    type: action
    action: notify
"#.into()),
            ],
            learned: [(
                honeypot,
                [(
                    "run_commands".to_owned(),
                    RuleValue::Patterns(vec!["cargo test".into()]),
                )]
                .into(),
            )]
            .into(),
            agent_learned: vec![(
                "dev".to_owned(),
                [
                    (
                        "run_commands".to_owned(),
                        RuleValue::Patterns(vec![
                            "npm run lint".into(),
                            "cargo clippy --workspace --all-targets -- -D warnings".into(),
                        ]),
                    ),
                    ("network".to_owned(), RuleValue::Mode("allow".into())),
                ]
                .into(),
            )],
        }
    }
}
