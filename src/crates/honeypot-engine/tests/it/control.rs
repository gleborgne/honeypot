//! Human control of a running execution (§8): pause / resume, cancel the current step,
//! go back to a checkpoint. Fake harness only.

use std::time::Duration;

use crate::common::*;
use honeypot_core::{
    ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind, StepId, StepState,
};
use honeypot_engine::{EngineError, WorkspaceMode};

const ASK_THEN_DEV: &str = r#"
name: ask-then-dev
steps:
  - id: ask
    type: human_gate
    kind: question
  - id: implement
    type: agent
    agent: dev
    output: summary.md
"#;

const DEV_SUMMARY: &str = r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: mcp__honeypot__write_artifact, input: { name: summary.md, content: "Done." } }
      - { type: message, text: "Done." }
"#;

const DEV_ASKS_PERMISSION: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Tests OK." }
"#;

const SINGLE_DEV: &str = r#"
name: single-dev
steps:
  - id: implement
    type: agent
    agent: dev
"#;

const REWIND: &str = r#"
name: rewind
steps:
  - id: implement
    type: agent
    agent: dev
    output: summary.md
  - id: review
    type: human_gate
    kind: review
    show: summary.md
"#;

fn approve() -> HumanAnswer {
    HumanAnswer::Approve { comment: None }
}

fn statuses(f: &Fixture, id: &honeypot_core::ExecutionId) -> Vec<ExecutionStatus> {
    f.journal(id)
        .into_iter()
        .filter_map(|e| match e.event {
            ExecutionEvent::StatusChanged { status, .. } => Some(status),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_paused_execution_starts_nothing_until_resumed() {
    let f = Fixture::no_repos(&[("dev", "")], &[("ask-then-dev", ASK_THEN_DEV)], None);
    f.router.script("dev", DEV_SUMMARY);
    let mut rx = f.engine.subscribe();
    let handle = f.start("ask-then-dev", WorkspaceMode::Worktree);
    let id = handle.id().clone();

    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::Question);
    f.engine.pause(&id).unwrap();
    f.engine.pause(&id).unwrap(); // idempotent
    assert!(f.engine.is_paused(&id));
    assert_eq!(handle.state().status(), ExecutionStatus::Paused);

    // The answer is taken, but the next step does not start.
    f.engine
        .answer_human(&id, &request, HumanAnswer::Reply { text: "go".into() })
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(f.router.sessions_of("dev").is_empty());
    assert!(
        !handle
            .state()
            .steps
            .contains_key(&StepId::from("implement"))
    );
    assert_eq!(handle.state().status(), ExecutionStatus::Paused);

    f.engine.resume(&id).unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 1);
    assert_eq!(
        statuses(&f, &id),
        vec![
            ExecutionStatus::Running,
            ExecutionStatus::Paused,
            ExecutionStatus::Running,
            ExecutionStatus::Succeeded
        ]
    );
    // Not live any more.
    assert!(matches!(
        f.engine.pause(&id),
        Err(EngineError::UnknownExecution(_))
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancelling_the_step_withdraws_its_requests_and_follows_on_error() {
    let f = Fixture::no_repos(&[("dev", "")], &[("single-dev", SINGLE_DEV)], Some(1));
    f.router.script("dev", DEV_ASKS_PERMISSION);
    let mut rx = f.engine.subscribe();
    let handle = f.start("single-dev", WorkspaceMode::Worktree);
    let id = handle.id().clone();

    let permission = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    assert_eq!(f.engine.running_steps(&id), vec![StepId::from("implement")]);
    // Unknown step: refused.
    assert!(matches!(
        f.engine.cancel_step(&id, Some(&StepId::from("nope"))),
        Err(EngineError::StepNotRunning(_))
    ));
    let cancelled = f.engine.cancel_step(&id, None).unwrap();
    assert_eq!(cancelled, StepId::from("implement"));

    // The permission request is withdrawn, then the step fails (on_error: ask_human).
    let withdrawn = next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::RequestsWithdrawn { requests, .. } => Some(requests.clone()),
        _ => None,
    })
    .await;
    assert_eq!(withdrawn, vec![permission.clone()]);
    let (failure, kind, step) = next_human(&mut rx, &id).await;
    assert_eq!(
        (kind, step.as_str()),
        (HumanRequestKind::StepFailure, "implement")
    );
    let state = handle.state();
    assert!(!state.pending.contains_key(&permission));
    assert_eq!(
        state.steps[&StepId::from("implement")].state,
        StepState::WaitingHuman
    );
    // The agent gave its slot back.
    assert_eq!(f.engine.scheduler().inspect(|s| s.running_total()), 0);
    // A step that waits on its failure question is not running: nothing to cancel.
    assert!(matches!(
        f.engine.cancel_step(&id, None),
        Err(EngineError::StepNotRunning(None))
    ));

    f.engine
        .answer_human(&id, &failure, HumanAnswer::Skip)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(
        state.steps[&StepId::from("implement")].state,
        StepState::Skipped
    );
    assert_eq!(f.replay(&id), state);
}

/// A second click, or a phone: whoever is told that the run is cancelled finds it so.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_cancelled_several_times_at_once_ends_once() {
    let f = Fixture::no_repos(&[("dev", "")], &[("single-dev", SINGLE_DEV)], None);
    f.router.script("dev", DEV_ASKS_PERMISSION);
    let mut rx = f.engine.subscribe();
    let handle = f.start("single-dev", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    next_journal(&mut rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { .. } => Some(()),
        _ => None,
    })
    .await;
    let clicks: Vec<_> = (0..4)
        .map(|_| {
            let (engine, id) = (f.engine.clone(), id.clone());
            tokio::spawn(async move {
                let done = engine.cancel(&id).await;
                (done, engine.open_executions())
            })
        })
        .collect();
    for click in clicks {
        let (done, open) = click.await.unwrap();
        assert!(
            matches!(done, Ok(()) | Err(EngineError::UnknownExecution(_))),
            "{done:?}"
        );
        assert!(open.is_empty(), "still stopping");
    }
    drop(handle);
    assert_eq!(
        statuses(&f, &id),
        [ExecutionStatus::Running, ExecutionStatus::Cancelled]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn going_back_restores_the_checkpoint_and_runs_again() {
    let f = Fixture::new(&[("dev", "")], &[("rewind", REWIND)], None);
    f.router.script("dev", DEV_SUMMARY);
    let mut rx = f.engine.subscribe();
    let handle = f.start("rewind", WorkspaceMode::Worktree);
    let id = handle.id().clone();

    let (first_review, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::Review);
    // What the agent wrote in the worktree during `implement`.
    let worktree = f.worktree(&id);
    std::fs::write(worktree.join("hello.txt"), "hello\n").unwrap();

    // A human gate has no checkpoint; an unknown step neither.
    assert!(matches!(
        f.engine.rewind(&id, &StepId::from("review"), false),
        Err(EngineError::NoCheckpoint(_))
    ));
    f.engine
        .rewind(&id, &StepId::from("implement"), false)
        .unwrap();

    let (second_review, _, step) = next_human(&mut rx, &id).await;
    assert_eq!(step, "review");
    assert_ne!(second_review, first_review);
    // The code went back to the checkpoint taken before `implement`.
    assert!(!worktree.join("hello.txt").exists());
    // The first review request is gone; the dev ran twice.
    let state = handle.state();
    assert_eq!(state.pending.len(), 1);
    assert!(state.pending.contains_key(&second_review));
    assert_eq!(f.router.sessions_of("dev").len(), 2);
    assert_eq!(state.rewinds.len(), 1);
    assert_eq!(state.rewinds[0].to, StepId::from("implement"));
    assert!(!state.rewinds[0].forced);
    assert!(
        state
            .restores
            .iter()
            .any(|r| r.step == StepId::from("implement") && r.safety_ref.is_some())
    );

    f.engine
        .answer_human(&id, &second_review, approve())
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // The journal only grew: the first run's events are still there.
    let events = f.journal(&id);
    let asked = events
        .iter()
        .filter(|e| matches!(e.event, ExecutionEvent::HumanRequested { .. }))
        .count();
    assert_eq!(asked, 2);
    assert!(events.iter().any(|e| matches!(
        &e.event,
        ExecutionEvent::RequestsWithdrawn { requests, .. } if requests == &vec![first_review.clone()]
    )));
    assert_eq!(f.replay(&id), state);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_workspace_is_journaled() {
    let f = Fixture::new(&[("dev", "")], &[("single-dev", SINGLE_DEV)], None);
    f.router.script("dev", DEV_SUMMARY);
    let handle = f.start("single-dev", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    let workspace = state.workspace.expect("workspace journaled");
    assert_eq!(workspace.mode, honeypot_core::WorkMode::CurrentBranch);
    assert_eq!(workspace.repos.len(), 1);
    assert_eq!(workspace.repos[0].name, "app");
    assert_eq!(workspace.repos[0].branch.as_deref(), Some("main"));
    assert_eq!(workspace.repos[0].workdir, f.repo);
    assert_eq!(f.replay(&id).workspace, Some(workspace));
}
