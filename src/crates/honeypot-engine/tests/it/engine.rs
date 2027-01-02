//! End-to-end tests of the engine with the fake harness, a temporary data folder
//! and temporary git repositories.

// The shared fixtures in `common` are not `#[test]` functions, so clippy's
// `allow-unwrap-in-tests` does not cover them.

use crate::common::*;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, HumanRequestKind, StepState,
};
use honeypot_engine::tools::{AgentId, ToolErrorCode};
use honeypot_engine::{Caller, EngineEvent, GitHostCall, ToolRequest, WorkspaceMode};

const FEATURE: &str = r#"
name: feature
steps:
  - id: spec
    type: agent
    agent: analyst
    input: task.md
    output: plan.md
  - id: plan-review
    type: human_gate
    kind: review
    show: plan.md
    on_reject: { goto: spec }
  - id: implement
    type: agent
    agent: dev
    input: plan.md
    output: summary.md
  - id: checks
    type: action
    action: run_command
    command: git status --short
    output: status.txt
  - id: final-review
    type: human_gate
    kind: review
    show: [summary.md, execution.diff]
  - id: push
    type: action
    action: git_push
  - id: pr
    type: action
    action: create_pr
  - id: tell
    type: action
    action: notify
"#;

pub(crate) const ANALYST: &str = r#"
turns:
  - events:
      - { type: message_delta, text: "secret-delta-text\n\n" }
      - { type: message, text: "Plan written." }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

pub(crate) const DEV_SUMMARY: &str = r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: mcp__honeypot__write_artifact, input: { name: summary.md, content: "Hello is printed." } }
      - { type: message, text: "Done." }
"#;

pub(crate) fn approve() -> HumanAnswer {
    HumanAnswer::Approve { comment: None }
}

pub(crate) const DEV_OK: &str = r#"
turns:
  - events:
      - { type: message, text: "Fixed." }
"#;

pub(crate) const SOLO: &str = r#"
name: solo
steps:
  - id: implement
    type: agent
    agent: dev
    output: summary.md
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn happy_path_of_a_feature_orchestration() {
    let f = Fixture::new(
        &[("analyst", ""), ("dev", "")],
        &[("feature", FEATURE)],
        None,
    );
    f.router.script("analyst", ANALYST);
    f.router.script("dev", DEV_SUMMARY);
    let mut rx = f.engine.subscribe();
    let mut deltas = f.engine.subscribe();
    let handle = f.start("feature", WorkspaceMode::Worktree);
    let id = handle.id().clone();

    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::Review, "plan-review")
    );
    assert_eq!(
        std::fs::read_to_string(f.artifacts_dir(&id).join("plan.md")).unwrap(),
        "1. Print hello"
    );

    // Tools API while the execution waits: role and name checks.
    let tools = f.engine.tools();
    let analyst = Caller {
        execution: id.clone(),
        agent: AgentId::from("analyst-1"),
    };
    let err = tools
        .call(
            &analyst,
            ToolRequest::WriteArtifact {
                name: "task.md".into(),
                content: Some("x".into()),
                path: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::InvalidInput);
    // Its turn is over: an agent that ended creates nothing any more.
    let err = tools
        .spawn_agent(&analyst, "dev", "help", None)
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::Refused);
    let agents = tools.list_agents(&analyst).await.unwrap();
    assert_eq!(agents.len(), 1);
    assert_eq!(agents[0].name, "analyst");

    f.engine.answer_human(&id, &request, approve()).unwrap();

    let (request, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "final-review");
    assert!(f.artifacts_dir(&id).join("execution.diff").is_file());
    f.engine.answer_human(&id, &request, approve()).unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    for (step, s) in step_states(&state) {
        assert_eq!(s, StepState::Succeeded, "step {step}");
    }

    // The journal replays to the engine's final state.
    assert_eq!(f.replay(&id), state);
    // Streaming deltas were broadcast, never journaled.
    let journal_text = std::fs::read_to_string(f.journal_path(&id)).unwrap();
    assert!(!journal_text.contains("secret-delta-text"));
    let mut saw_delta = false;
    let mut saw_notification = false;
    while let Ok(event) = deltas.try_recv() {
        match event {
            EngineEvent::Delta { text, .. } if text == "secret-delta-text\n\n" => saw_delta = true,
            EngineEvent::Notification { .. } => saw_notification = true,
            _ => {}
        }
    }
    assert!(saw_delta && saw_notification);
    // `Started` comes first and carries the frozen configuration.
    let events = f.journal(&id);
    assert!(matches!(
        &events[0].event,
        ExecutionEvent::Started { resolved_config, .. } if resolved_config["root"]["name"] == "feature"
    ));

    // Worktree mode: the agents worked in a worktree on branch hp/<task>/<run>.
    let worktree = f.worktree(&id);
    assert!(worktree.join("README.md").is_file());
    let calls = f.git_host.calls();
    assert_eq!(calls.len(), 2);
    match (&calls[0], &calls[1]) {
        (GitHostCall::Push(push), GitHostCall::CreatePr(pr)) => {
            assert_eq!(push.workdir, worktree);
            let branch = format!(
                "hp/{}/{}",
                f.folder_of(&id).name(),
                honeypot_store::TaskLayout::run_worktree_name(&id)
            );
            assert_eq!(push.branch.as_deref(), Some(branch.as_str()));
            assert_eq!(pr.body, "Hello is printed.");
            assert_eq!(pr.title, "Add a greeting");
        }
        other => panic!("unexpected calls {other:?}"),
    }
    // The agent got the task and its inputs.
    let dev = f.router.sessions_of("dev");
    assert!(dev[0].prompts[0].contains("Add a greeting"));
    assert!(dev[0].prompts[0].contains("plan.md"));
    assert_eq!(dev[0].env["HONEYPOT_ROLE"], "step_agent");
    // The artifacts folder is readable without a prompt (`--add-dir`).
    assert!(dev[0].additional_dirs.contains(&f.artifacts_dir(&id)));
    // The agent's own git gets `core.longpaths` on Windows.
    if cfg!(windows) {
        let last = dev[0].env["GIT_CONFIG_COUNT"].parse::<usize>().unwrap() - 1;
        assert_eq!(
            dev[0].env[&format!("GIT_CONFIG_KEY_{last}")],
            "core.longpaths"
        );
        assert_eq!(dev[0].env[&format!("GIT_CONFIG_VALUE_{last}")], "true");
    }
    assert!(
        std::fs::read_to_string(f.artifacts_dir(&id).join("task.md"))
            .unwrap()
            .contains("The greeting is printed")
    );
    // Checkpoints before the steps that may write.
    let checkpointed: Vec<String> = state
        .checkpoints
        .iter()
        .map(|c| c.step.to_string())
        .collect();
    assert_eq!(checkpointed, ["spec", "implement", "checks"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sub_orchestration_honours_its_contract() {
    let child = r#"
name: child-review
inputs: [plan]
outputs: [findings]
steps:
  - id: read
    type: agent
    agent: reviewer
    input: plan
    output: findings
"#;
    let parent = r#"
name: parent
steps:
  - id: spec
    type: agent
    agent: analyst
    output: plan.md
  - id: review
    type: orchestration
    use: child-review
    inputs: { plan: plan.md }
"#;
    let f = Fixture::new(
        &[("analyst", ""), ("reviewer", "")],
        &[("child-review", child), ("parent", parent)],
        None,
    );
    f.router.script("analyst", ANALYST);
    f.router.script(
        "reviewer",
        r#"
turns:
  - events:
      - { type: tool_call, id: f1, name: write_artifact, input: { name: findings, content: "No finding." } }
"#,
    );
    let handle = f.start("parent", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let artifacts = f.artifacts_dir(&id);
    // Input copied into the child's namespace, under the child's name.
    assert_eq!(
        std::fs::read_to_string(artifacts.join("review").join("plan")).unwrap(),
        "1. Print hello"
    );
    // Output copied back to the parent.
    assert_eq!(
        std::fs::read_to_string(artifacts.join("findings")).unwrap(),
        "No finding."
    );
    let steps = step_states(&state);
    assert_eq!(steps["review.read"], StepState::Succeeded);
    assert_eq!(steps["review"], StepState::Succeeded);
    let reviewer = f.router.sessions_of("reviewer");
    let expected = artifacts.join("review").join("plan").display().to_string();
    assert!(
        reviewer[0].prompts[0].contains(&expected),
        "expected {expected} in {}",
        reviewer[0].prompts[0]
    );
    let names: Vec<&str> = state.artifacts.iter().map(|a| a.name.as_str()).collect();
    assert!(names.contains(&"review/findings"));
    assert!(names.contains(&"findings"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancel_stops_a_waiting_execution() {
    let orchestration = r#"
name: gate-only
steps:
  - id: ask
    type: human_gate
"#;
    let f = Fixture::new(&[], &[("gate-only", orchestration)], None);
    let mut rx = f.engine.subscribe();
    let handle = f.start("gate-only", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    next_human(&mut rx, &id).await;
    f.engine.cancel(&id).await.unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Cancelled);
    assert!(f.engine.live_executions().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unfinished_executions_become_interrupted_on_recovery() {
    let f = Fixture::new(&[], &[], None);
    let folder = f
        .layout
        .new_task(&honeypot_core::TaskId::new(), "Cut short");
    let unfinished = ExecutionId::new();
    let finished = ExecutionId::new();
    for (id, done) in [(&unfinished, false), (&finished, true)] {
        let path = folder.run_events(id);
        let (mut log, _) = honeypot_store::EventLog::<ExecutionEvent>::open(&path).unwrap();
        log.append(ExecutionEvent::Started {
            task: honeypot_core::TaskId::new(),
            resolved_config: serde_json::Value::Null,
        })
        .unwrap();
        log.append(ExecutionEvent::StatusChanged {
            status: if done {
                ExecutionStatus::Succeeded
            } else {
                ExecutionStatus::Running
            },
            reason: None,
        })
        .unwrap();
    }
    let marked = f.engine.recover_interrupted(&folder).unwrap();
    assert_eq!(marked, vec![unfinished.clone()]);
    assert_eq!(
        f.replay(&unfinished).lifecycle,
        ExecutionStatus::Interrupted
    );
    assert_eq!(f.replay(&finished).lifecycle, ExecutionStatus::Succeeded);
    // Idempotent.
    assert!(f.engine.recover_interrupted(&folder).unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn output_written_without_extension_is_adopted() {
    // A real Claude run wrote `result` for the expected `result.md`.
    let orchestration = r#"
name: bare
steps:
  - id: write
    type: agent
    agent: dev
    input: task.md
    output: result.md
"#;
    let script = r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: mcp__honeypot__write_artifact, input: { name: result, content: "Done." } }
      - { type: message, text: "Done." }
"#;
    let f = Fixture::new(&[("dev", "")], &[("bare", orchestration)], None);
    f.router.script("dev", script);
    let handle = f.start("bare", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(
        std::fs::read_to_string(f.artifacts_dir(&id).join("result.md")).unwrap(),
        "Done."
    );
    // The prompt names the exact artifact name.
    let dev = f.router.sessions_of("dev");
    assert!(dev[0].prompts[0].contains("`result.md`"));
    assert_eq!(f.replay(&id), state);
}

const DEV_CAPABILITIES: &str = "skills: [tdd]
mcp_servers:
  - name: github
    type: http
    url: https://example.invalid/mcp
    headers: { Authorization: Bearer t }
  - name: files
    command: npx
    args: [-y, fs-server]
tools:
  allow: [Read, Skill]
  deny: [WebFetch]";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn session_spec_carries_skills_mcp_servers_and_tools() {
    let f = Fixture::new(&[("dev", DEV_CAPABILITIES)], &[("solo", SOLO)], None);
    let skill = f.config_root.join("skills").join("tdd");
    std::fs::create_dir_all(skill.join("scripts")).unwrap();
    std::fs::write(skill.join("SKILL.md"), "---\nname: tdd\n---\nRed, green.").unwrap();
    std::fs::write(skill.join("scripts").join("run.sh"), "echo ok").unwrap();
    f.router.script("dev", DEV_SUMMARY);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    let spec = &f.router.sessions_of("dev")[0].spec;
    let session_dir = spec.session_dir.clone().expect("session dir");
    assert!(session_dir.starts_with(f.folder_of(&id).run_sessions(&id)));
    assert_eq!(spec.skills.len(), 1);
    assert_eq!(spec.skills[0].name, "tdd");
    assert!(spec.skills[0].dir.join("SKILL.md").is_file());
    assert!(spec.skills[0].dir.starts_with(&f.config_root));
    let names: Vec<&str> = spec.mcp_servers.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["github", "files"]);
    assert_eq!(
        spec.tools.allow.as_deref(),
        Some(&["Read".to_owned(), "Skill".to_owned()][..])
    );
    assert_eq!(spec.tools.denied(), ["WebFetch".to_owned()]);
    // Nothing is written in the repository, and the session folder is cleaned up.
    assert!(!f.repo.join(".claude").exists());
    assert!(!session_dir.exists());
}
