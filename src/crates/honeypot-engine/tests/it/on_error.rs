//! `on_error`: retries, jumps and the human's answer to a failed step.

use crate::common::*;
use honeypot_core::{ExecutionStatus, HumanAnswer, HumanRequestKind, StepState};
use honeypot_engine::WorkspaceMode;

use crate::engine::DEV_OK;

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
    let f = Fixture::no_repos(&[("dev", "")], &[("flaky", orchestration)], None);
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
    let f = Fixture::no_repos(&[("dev", "")], &[("fixable", orchestration)], None);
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
    let f = Fixture::no_repos(&[("dev", "")], &[("checked", orchestration)], None);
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
    assert!(!feedback.contains("Message from the user"), "{feedback}");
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
    let f = Fixture::no_repos(&[], &[("jump", orchestration)], None);
    let handle = f.start("jump", WorkspaceMode::CurrentBranch);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let steps = step_states(&state);
    assert_eq!(steps["work"], StepState::Failed);
    assert!(!steps.contains_key("skipped"));
    assert_eq!(steps["rescue"], StepState::Succeeded);
}
