//! Agent lanes (the cockpit) are journaled: they can be rebuilt once the execution is over
//! or after a restart, with the fake harness.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use honeypot_core::projection::lanes;
use honeypot_core::{AgentRole, AgentRunStatus, ExecutionStatus};
use honeypot_engine::WorkspaceMode;

const TWO_AGENTS: &str = r#"
name: two
steps:
  - id: first
    type: agent
    agent: dev
  - id: second
    type: agent
    agent: reviewer
"#;

const SAYS_DONE: &str = r#"
turns:
  - events:
      - { type: message, text: "Done." }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn lanes_are_rebuilt_from_the_journal_after_the_execution_ended() {
    let f = Fixture::new(
        &[("dev", ""), ("reviewer", "")],
        &[("two", TWO_AGENTS)],
        None,
    );
    f.router.script("dev", SAYS_DONE);
    f.router.script("reviewer", SAYS_DONE);
    let handle = f.start("two", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // "Restart": nothing from memory, only the journal on disk.
    let rebuilt = lanes(&f.journal(&id));
    assert_eq!(rebuilt.len(), 2, "{rebuilt:?}");
    assert_eq!(rebuilt[0].name, "dev");
    assert_eq!(rebuilt[0].step.as_str(), "first");
    assert_eq!(rebuilt[0].role, AgentRole::StepAgent);
    assert_eq!(rebuilt[0].status, AgentRunStatus::Succeeded);
    assert_eq!(rebuilt[1].name, "reviewer");
    assert_eq!(rebuilt[1].step.as_str(), "second");
    assert_eq!(rebuilt[1].status, AgentRunStatus::Succeeded);
    assert!(rebuilt.iter().all(|l| l.parent.is_none()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replaying_twice_gives_the_same_lanes() {
    let f = Fixture::new(
        &[("dev", ""), ("reviewer", "")],
        &[("two", TWO_AGENTS)],
        None,
    );
    f.router.script("dev", SAYS_DONE);
    f.router.script("reviewer", SAYS_DONE);
    let handle = f.start("two", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    finish(handle).await;
    assert_eq!(lanes(&f.journal(&id)), lanes(&f.journal(&id)));
}
