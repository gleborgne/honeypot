//! End-to-end tests of the engine with the fake harness, a temporary data folder
//! and temporary git repositories.

// The shared fixtures in `common` are not `#[test]` functions, so clippy's
// `allow-unwrap-in-tests` does not cover them.
#![allow(clippy::unwrap_used)]

mod common;

use common::*;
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

const ANALYST: &str = r#"
turns:
  - events:
      - { type: message_delta, text: "secret-delta-text" }
      - { type: message, text: "Plan written." }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

const DEV_SUMMARY: &str = r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: mcp__honeypot__write_artifact, input: { name: summary.md, content: "Hello is printed." } }
      - { type: message, text: "Done." }
"#;

fn approve() -> HumanAnswer {
    HumanAnswer::Approve { comment: None }
}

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
            EngineEvent::Delta { text, .. } if text == "secret-delta-text" => saw_delta = true,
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
async fn rejected_gate_goes_back_with_rollback_and_feedback() {
    let orchestration = r#"
name: rework
steps:
  - id: implement
    type: agent
    agent: dev
    output: summary.md
  - id: edit
    type: action
    action: run_command
    command: echo changed>> touched.txt
  - id: review
    type: human_gate
    kind: review
    show: summary.md
    on_reject: { goto: implement }
    rollback: true
"#;
    let f = Fixture::new(&[("dev", "")], &[("rework", orchestration)], None);
    f.router.script("dev", DEV_SUMMARY);
    let mut rx = f.engine.subscribe();
    let handle = f.start("rework", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let worktree = f.worktree(&id);

    let (request, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "review");
    assert!(worktree.join("touched.txt").is_file());
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reject {
                feedback: "Please add tests".into(),
            },
        )
        .unwrap();

    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.answer_human(&id, &request, approve()).unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // The rollback removed the first pass's edit: one line, not two.
    let touched = std::fs::read_to_string(worktree.join("touched.txt")).unwrap();
    assert_eq!(touched.lines().count(), 1, "{touched:?}");
    assert!(
        state
            .restores
            .iter()
            .any(|r| r.step.as_str() == "implement")
    );
    // The second attempt got the human feedback.
    let dev = f.router.sessions_of("dev");
    assert_eq!(dev.len(), 2);
    assert!(!dev[0].prompts[0].contains("human_feedback.md"));
    assert!(dev[1].prompts[0].contains("human_feedback.md"));
    let feedback = std::fs::read_to_string(f.artifacts_dir(&id).join("human_feedback.md")).unwrap();
    assert!(feedback.contains("Please add tests"));
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn rejected_gate_with_abort_cancels() {
    let orchestration = r#"
name: gate-only
steps:
  - id: ask
    type: human_gate
    kind: question
"#;
    let f = Fixture::new(&[], &[("gate-only", orchestration)], None);
    let mut rx = f.engine.subscribe();
    let handle = f.start("gate-only", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::Question);
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reject {
                feedback: "no".into(),
            },
        )
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Cancelled);
}

const REVIEW_LOOP: &str = r#"
name: review-loop
steps:
  - id: loop
    type: loop
    max_iterations: 2
    until:
      - verdict: { from: reviewer, equals: approved }
    steps:
      - id: fix
        type: agent
        agent: dev
      - id: check
        type: agent
        agent: reviewer
"#;

fn verdict_script(verdict: &str) -> String {
    format!(
        r#"
turns:
  - events:
      - {{ type: tool_call, id: v1, name: submit_verdict, input: {{ verdict: {verdict}, points: ["p"] }} }}
"#
    )
}

const DEV_OK: &str = r#"
turns:
  - events:
      - { type: message, text: "Fixed." }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loop_exits_on_verdict() {
    let f = Fixture::new(
        &[("dev", ""), ("reviewer", "")],
        &[("review-loop", REVIEW_LOOP)],
        None,
    );
    f.router.script("dev", DEV_OK);
    f.router
        .script("reviewer", &verdict_script("changes_requested"))
        .script("reviewer", &verdict_script("approved"));
    let handle = f.start("review-loop", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 2);
    assert_eq!(f.router.sessions_of("reviewer").len(), 2);
    let verdict = std::fs::read_to_string(f.artifacts_dir(&id).join("verdict")).unwrap();
    assert!(verdict.contains("approved"));
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loop_at_its_maximum_asks_the_human() {
    let f = Fixture::new(
        &[("dev", ""), ("reviewer", "")],
        &[("review-loop", REVIEW_LOOP)],
        None,
    );
    f.router.script("dev", DEV_OK);
    f.router
        .script("reviewer", &verdict_script("changes_requested"));
    let mut rx = f.engine.subscribe();
    let handle = f.start("review-loop", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();

    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!((kind, step.as_str()), (HumanRequestKind::LoopMax, "loop"));
    assert_eq!(f.router.sessions_of("reviewer").len(), 2);
    // One more round...
    f.engine
        .answer_human(&id, &request, HumanAnswer::Retry)
        .unwrap();
    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::LoopMax);
    assert_eq!(f.router.sessions_of("reviewer").len(), 3);
    // ...then accept as is.
    f.engine.answer_human(&id, &request, approve()).unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loop_exits_when_the_human_asks() {
    let orchestration = r#"
name: until-human
steps:
  - id: loop
    type: loop
    max_iterations: 50
    until: [human]
    steps:
      - id: ask
        type: human_gate
        kind: question
"#;
    let f = Fixture::new(&[], &[("until-human", orchestration)], None);
    let mut rx = f.engine.subscribe();
    let handle = f.start("until-human", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.answer_human(&id, &request, approve()).unwrap();
    let (request, _, step) = next_human(&mut rx, &id).await;
    f.engine
        .request_loop_exit(&id, &honeypot_core::StepId::from("loop"))
        .unwrap();
    assert_eq!(step, "ask");
    f.engine.answer_human(&id, &request, approve()).unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(
        state.steps[&honeypot_core::StepId::from("loop")].state,
        StepState::Succeeded
    );
}

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [dev]
    max_agents: 2
    output: report.md
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn supervised_step_with_sub_agents_under_one_slot() {
    let f = Fixture::new(&[("lead", ""), ("dev", "")], &[("team", TEAM)], Some(1));
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: dev, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: dev, prompt: "part B" } }
      - { type: tool_call, id: s3, name: spawn_agent, input: { agent: lead, prompt: "not allowed" } }
      - { type: tool_call, id: w1, name: wait_agent, input: {} }
      - { type: tool_call, id: r1, name: write_artifact, input: { name: report.md, content: "A and B done" } }
      - { type: tool_call, id: c1, name: complete_step, input: {} }
"#,
    );
    f.router.script("dev", DEV_OK);
    let handle = f.start("team", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let devs = f.router.sessions_of("dev");
    assert_eq!(devs.len(), 2);
    let prompts: Vec<&str> = devs.iter().map(|d| d.prompts[0].as_str()).collect();
    assert!(prompts.iter().any(|p| p.contains("part A")));
    assert!(prompts.iter().any(|p| p.contains("part B")));
    assert!(devs.iter().all(|d| d.env["HONEYPOT_ROLE"] == "sub_agent"));
    assert_eq!(f.router.sessions_of("lead").len(), 1);
    assert!(f.artifacts_dir(&id).join("report.md").is_file());
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn complete_step_is_refused_while_a_sub_agent_runs() {
    let f = Fixture::new(&[("lead", ""), ("dev", "")], &[("team", TEAM)], Some(2));
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: dev, prompt: "slow part" } }
      - { type: tool_call, id: c1, name: complete_step, input: {} }
  - events:
      - { type: message, text: "I forgot to complete the step." }
"#,
    );
    // The sub-agent blocks on a permission while the supervisor sleeps.
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "rm -rf /" } }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("team", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let permission = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    f.engine
        .answer_permission(
            &id,
            &permission,
            honeypot_core::PermissionDecision::AllowOnce,
        )
        .unwrap();
    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "build")
    );
    let failed = handle.state().steps[&honeypot_core::StepId::from("build")]
        .reason
        .clone()
        .unwrap();
    assert!(failed.contains("complete_step"), "{failed}");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Abort)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Cancelled);
    assert!(state.pending.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_error_retries_then_asks_the_human() {
    let orchestration = r#"
name: flaky
steps:
  - id: work
    type: agent
    agent: dev
    on_error: { retry: 1 }
  - id: after
    type: action
    action: notify
"#;
    let f = Fixture::new(&[("dev", "")], &[("flaky", orchestration)], None);
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: error, message: boom }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("flaky", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();

    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "work")
    );
    assert_eq!(f.router.sessions_of("dev").len(), 2, "one try + one retry");
    f.engine
        .answer_human(&id, &request, HumanAnswer::Retry)
        .unwrap();

    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::StepFailure);
    assert_eq!(f.router.sessions_of("dev").len(), 3);
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let steps = step_states(&state);
    assert_eq!(steps["work"], StepState::Skipped);
    assert_eq!(steps["after"], StepState::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reply_to_a_failed_agent_step_has_the_agent_fix_it() {
    let orchestration = r#"
name: fixable
steps:
  - id: work
    type: agent
    agent: dev
"#;
    let f = Fixture::new(&[("dev", "")], &[("fixable", orchestration)], None);
    f.router
        .script(
            "dev",
            r#"
turns:
  - events:
      - { type: error, message: "boom: 2 tests failed" }
"#,
        )
        .script("dev", DEV_OK);
    let mut rx = f.engine.subscribe();
    let handle = f.start("fixable", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();

    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "work")
    );
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reply {
                text: "Use the UTC helper.".into(),
            },
        )
        .unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let dev = f.router.sessions_of("dev");
    assert_eq!(dev.len(), 2);
    assert!(!dev[0].prompts[0].contains("human_feedback.md"));
    assert!(dev[1].prompts[0].contains("human_feedback.md"));
    let feedback = std::fs::read_to_string(f.artifacts_dir(&id).join("human_feedback.md")).unwrap();
    assert!(feedback.contains("boom: 2 tests failed"), "{feedback}");
    assert!(feedback.contains("Use the UTC helper."), "{feedback}");
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reply_to_a_failed_action_goes_back_to_the_agent_before_it() {
    let orchestration = r#"
name: checked
steps:
  - id: work
    type: agent
    agent: dev
  - id: check
    type: action
    action: run_command
    command: exit 3
"#;
    let f = Fixture::new(&[("dev", "")], &[("checked", orchestration)], None);
    f.router.script("dev", DEV_OK);
    let mut rx = f.engine.subscribe();
    let handle = f.start("checked", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();

    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "check")
    );
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reply {
                text: String::new(),
            },
        )
        .unwrap();

    // The agent ran again with the failure, then the check failed again.
    let (request, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "check")
    );
    let dev = f.router.sessions_of("dev");
    assert_eq!(dev.len(), 2);
    assert!(dev[1].prompts[0].contains("human_feedback.md"));
    f.engine
        .answer_human(&id, &request, HumanAnswer::Skip)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let feedback = std::fs::read_to_string(f.artifacts_dir(&id).join("human_feedback.md")).unwrap();
    assert!(feedback.contains("`check` failed"), "{feedback}");
    assert!(!feedback.contains("Message from the human"), "{feedback}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn on_error_goto_jumps() {
    let orchestration = r#"
name: jump
steps:
  - id: work
    type: action
    action: run_command
    command: exit 3
    on_error: { goto: rescue }
  - id: skipped
    type: action
    action: run_command
    command: exit 4
  - id: rescue
    type: action
    action: notify
"#;
    let f = Fixture::new(&[], &[("jump", orchestration)], None);
    let handle = f.start("jump", WorkspaceMode::CurrentBranch);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let steps = step_states(&state);
    assert_eq!(steps["work"], StepState::Failed);
    assert!(!steps.contains_key("skipped"));
    assert_eq!(steps["rescue"], StepState::Succeeded);
}

const SOLO: &str = r#"
name: solo
steps:
  - id: implement
    type: agent
    agent: dev
    output: summary.md
"#;

const QUOTA: &str = r#"
turns:
  - events:
      - { type: message, text: "Starting." }
      - { type: quota_exhausted }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quota_exhausted_switches_to_the_fallback_agent() {
    let f = Fixture::new(
        &[
            ("dev", "fallback: dev-codex"),
            ("dev-codex", "harness: codex"),
        ],
        &[("solo", SOLO)],
        None,
    );
    f.router.script("dev", QUOTA);
    f.router.script("dev-codex", DEV_SUMMARY);
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 1);
    assert_eq!(f.router.sessions_of("dev-codex").len(), 1);
    let journal = f.journal(&id);
    assert!(journal.iter().any(|e| matches!(
        &e.event,
        ExecutionEvent::StepStateChanged { reason: Some(r), .. } if r.contains("fallback to agent dev-codex")
    )));
    // Restarted from the step checkpoint.
    assert!(
        state
            .restores
            .iter()
            .any(|r| r.step.as_str() == "implement")
    );
    // The codex quota pause does not leak to the fake harness.
    f.engine.restore_quota(honeypot_core::HarnessKind::Fake);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn quota_exhausted_without_fallback_pauses_until_restored() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", QUOTA).script("dev", DEV_SUMMARY);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::StatusChanged {
            status: ExecutionStatus::PausedQuota,
            ..
        } => Some(()),
        _ => None,
    })
    .await;
    assert_eq!(handle.state().status(), ExecutionStatus::PausedQuota);
    f.engine.restore_quota(honeypot_core::HarnessKind::Fake);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 2);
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
async fn permissions_and_ask_human_round_trip() {
    let orchestration = r#"
name: perms
steps:
  - id: work
    type: agent
    agent: dev
"#;
    let f = Fixture::new(&[("dev", "")], &[("perms", orchestration)], Some(1));
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: tool_call, id: a1, name: ask_human, input: { question: "Which port?" } }
      - { type: tool_call, id: s1, name: write_note, input: { topic: api, text: "Port 8080." } }
      - { type: message, text: "OK" }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("perms", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, tool, .. } if tool == "Bash" => {
            Some(request.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(handle.state().status(), ExecutionStatus::WaitingAnswer);
    // A human answer to a permission is refused.
    assert!(f.engine.answer_human(&id, &request, approve()).is_err());
    f.engine
        .answer_permission(&id, &request, honeypot_core::PermissionDecision::AllowOnce)
        .unwrap();
    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::AskHuman);
    f.engine
        .answer_human(
            &id,
            &request,
            HumanAnswer::Reply {
                text: "8080".into(),
            },
        )
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // `runs/<id>` and `notes` are in the folder of the task.
    let task = f.execution_dir(&id).join("../..");
    let notes = std::fs::read_to_string(task.join("notes/api.md")).unwrap();
    assert!(notes.starts_with("**dev-1, ") && notes.contains("Port 8080."));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn read_only_requests_never_reach_the_human() {
    let orchestration = r#"
name: reads
steps:
  - id: work
    type: agent
    agent: dev
"#;
    let f = Fixture::new(
        &[(
            "dev",
            "permissions:\n  run_commands: ['cargo *', 'git status*']\n",
        )],
        &[("reads", orchestration)],
        Some(1),
    );
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "cd src && ls crates 2>/dev/null; ls; git ls-files | grep -i cli" } }
      - { type: permission_requested, request_id: p2, tool: PowerShell, input: { command: "Get-ChildItem -Recurse | Select-String TODO" } }
      - { type: permission_requested, request_id: p3, tool: Bash, input: { command: "cargo test 2>&1 | tail -n 20" } }
      - { type: permission_requested, request_id: p4, tool: Read, input: { file_path: "src/lib.rs" } }
      - { type: message, text: "OK" }
"#,
    );
    let handle = f.start("reads", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert!(
        !f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::PermissionRequested { .. }))
    );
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
