//! `human_gate` rejections and `loop` exits.

use crate::common::*;
use honeypot_core::projection::PendingKind;
use honeypot_core::{ExecutionEvent, ExecutionStatus, HumanAnswer, HumanRequestKind, StepState};
use honeypot_engine::WorkspaceMode;

use crate::engine::{DEV_OK, DEV_SUMMARY, approve};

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
    let f = Fixture::no_repos(&[], &[("gate-only", orchestration)], None);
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loop_exits_on_verdict() {
    let f = Fixture::no_repos(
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
    let f = Fixture::no_repos(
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
    let f = Fixture::no_repos(&[], &[("until-human", orchestration)], None);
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

const DELIVER: &str = r#"
name: deliver
steps:
  - id: send
    type: action
    action: git_push
"#;

const PUBLISHING: &str = r#"
name: publishing
steps:
  - id: work
    type: agent
    agent: dev
  - id: deliver
    type: orchestration
    use: deliver
"#;

/// The push only sends the commits: the agents of a recipe that publishes are told to commit,
/// also when the push sits in a nested recipe.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_agents_of_a_recipe_that_publishes_are_told_to_commit() {
    let f = Fixture::new(
        &[("dev", ""), ("reviewer", "")],
        &[
            ("publishing", PUBLISHING),
            ("deliver", DELIVER),
            ("review-loop", REVIEW_LOOP),
        ],
        None,
    );
    f.router.script("dev", DEV_OK);
    f.router.script("reviewer", &verdict_script("approved"));
    finish(f.start("publishing", WorkspaceMode::Worktree)).await;
    finish(f.start("review-loop", WorkspaceMode::Worktree)).await;
    let told: Vec<bool> = f
        .router
        .sessions_of("dev")
        .iter()
        .map(|s| s.prompts[0].contains("commit your work"))
        .collect();
    assert_eq!(told, [true, false]);
}

/// Nothing is worse than a review that shows nothing without saying it: what the gate shows
/// and nobody wrote is named in the request.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_gate_names_the_reports_nobody_wrote() {
    let orchestration = r#"
name: gated
steps:
  - id: implement
    type: agent
    agent: dev
  - id: review
    type: human_gate
    kind: review
    show: [summary.md, checks.txt, notes.md]
"#;
    let f = Fixture::no_repos(&[("dev", "")], &[("gated", orchestration)], None);
    // `summary` is the report the gate shows, with its extension forgotten.
    f.router.script(
        "dev",
        r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: write_artifact, input: { name: summary, content: "All done." } }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("gated", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, prompt, missing) = next_journal(&mut rx, &id, |event| match event {
        ExecutionEvent::HumanRequested {
            request,
            prompt,
            missing,
            ..
        } => Some((request.clone(), prompt.clone(), missing.clone())),
        _ => None,
    })
    .await;
    assert_eq!(missing, ["checks.txt", "notes.md"]);
    assert!(prompt.contains("summary.md"), "{prompt}");
    assert!(!prompt.contains("checks.txt"), "{prompt}");
    let state = f.engine.state(&id).unwrap();
    assert!(matches!(
        &state.pending[&request].kind,
        PendingKind::Human { missing: m, .. } if *m == missing
    ));
    f.engine.answer_human(&id, &request, approve()).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}
