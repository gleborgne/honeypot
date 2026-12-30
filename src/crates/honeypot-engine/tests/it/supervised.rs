//! The `supervised` step and its sub-agents.

use crate::common::*;
use honeypot_core::{ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind};
use honeypot_engine::WorkspaceMode;

use crate::engine::{DEV_OK, approve};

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
    let f = Fixture::no_repos(&[("lead", ""), ("dev", "")], &[("team", TEAM)], Some(1));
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
    let f = Fixture::no_repos(&[("lead", ""), ("dev", "")], &[("team", TEAM)], Some(2));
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

/// A supervisor works again on what the human refused: it must know what they said, like the
/// agent of an `agent` step.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejection_reaches_the_supervisor_it_goes_back_to() {
    let orchestration = r#"
name: rework
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [dev]
  - id: review
    type: human_gate
    kind: review
    show: report.md
    on_reject: { goto: build }
"#;
    let f = Fixture::no_repos(
        &[("lead", ""), ("dev", "")],
        &[("rework", orchestration)],
        None,
    );
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: r1, name: write_artifact, input: { name: report.md, content: "Done" } }
      - { type: tool_call, id: c1, name: complete_step, input: {} }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("rework", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let remarks = "The button must stay blue";
    let (request, _, _) = next_human(&mut rx, &id).await;
    let answer = HumanAnswer::Reject {
        feedback: remarks.into(),
    };
    f.engine.answer_human(&id, &request, answer).unwrap();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);

    let lead = f.router.sessions_of("lead");
    assert_eq!(lead.len(), 2);
    assert!(!lead[0].prompts[0].contains("human_feedback.md"));
    let prompt = &lead[1].prompts[0];
    assert!(prompt.contains("The user reviewed the previous attempt"));
    assert_eq!(prompt.matches(remarks).count(), 1, "{prompt}");
}
