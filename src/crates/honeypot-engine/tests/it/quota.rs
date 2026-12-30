//! An exhausted quota: fallback agent, or pause.

use crate::common::*;
use honeypot_core::{ExecutionEvent, ExecutionStatus};
use honeypot_engine::WorkspaceMode;

use crate::engine::{DEV_SUMMARY, SOLO};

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
    let f = Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], None);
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
    // The pause does not stop the human from writing.
    f.engine
        .send_message(&id, "dev-1", "Mind the tests.".into(), false)
        .unwrap();
    f.engine.restore_quota(honeypot_core::HarnessKind::Fake);
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 2);
    assert!(format!("{:?}", sessions[1].prompts).contains("Mind the tests."));
}
