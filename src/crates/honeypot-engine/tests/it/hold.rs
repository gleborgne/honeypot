//! The service is about to restart for an update: the agents end their turn, nothing new
//! starts, and what they asked waits for the human across the restart.

use std::time::Duration;

use crate::common::*;
use crate::planned_team::restarted;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, HumanRequestKind, RequestId,
};
use honeypot_engine::{Engine, HeldAgentState, HeldRun, WorkspaceMode};

const TWO_STEPS: &str = r#"
name: two-steps
steps:
  - id: first
    type: agent
    agent: dev
  - id: second
    type: agent
    agent: writer
"#;

const SOLO: &str = r#"
name: solo
steps:
  - id: first
    type: agent
    agent: dev
"#;

const LOOP: &str = r#"
name: twice
steps:
  - id: again
    type: loop
    max_iterations: 2
    steps:
      - id: work
        type: agent
        agent: dev
  - id: after
    type: agent
    agent: writer
"#;

const SLOW: &str = r#"
turns:
  - events:
      - { type: message, text: "Working." }
      - { type: message, text: "Done.", delay_ms: 600 }
"#;

const SAYS_DONE: &str = r#"
turns:
  - events: [{ type: message, text: "Done." }]
"#;

const ASKS: &str = r#"
turns:
  - events:
      - { type: tool_call, id: q1, name: mcp__honeypot__ask_human, input: { question: "Keep the old format?" } }
      - { type: message, text: "I heard." }
resumed:
  - events: [{ type: message, text: "I read the answer." }]
"#;

fn held(engine: &Engine, id: &ExecutionId) -> HeldRun {
    let mut runs = engine.held_runs();
    runs.retain(|r| r.execution == *id);
    runs.pop().expect("the run is live")
}

async fn at_rest(engine: &Engine, id: &ExecutionId) -> HeldRun {
    let rest = async {
        loop {
            let run = held(engine, id);
            if run.at_rest {
                return run;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(TIMEOUT, rest).await.expect("at rest")
}

fn requests(f: &Fixture, id: &ExecutionId) -> Vec<RequestId> {
    (f.journal(id).into_iter())
        .filter_map(|e| match e.event {
            ExecutionEvent::HumanRequested { request, .. } => Some(request),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_ends_its_turn_and_the_next_step_waits_for_the_restart() {
    let f = Fixture::new(
        &[("dev", ""), ("writer", "")],
        &[("two-steps", TWO_STEPS)],
        None,
    );
    f.router.script("dev", SLOW);
    f.router.script("writer", SAYS_DONE);
    let mut rx = f.engine.subscribe();
    let h = f.start("two-steps", WorkspaceMode::Worktree);
    let id = h.id().clone();
    next_journal(&mut rx, &id, |e| {
        matches!(e, ExecutionEvent::AgentMessage { .. }).then_some(())
    })
    .await;
    f.engine.hold_work(true);
    let run = held(&f.engine, &id);
    assert!(!run.at_rest);
    assert_eq!(run.agents[0].state, HeldAgentState::Working);

    let run = at_rest(&f.engine, &id).await;
    assert!(run.goes_on && run.agents.is_empty(), "{run:?}");
    assert!(f.router.sessions_of("writer").is_empty());
    assert_eq!(h.state().status(), ExecutionStatus::Running, "not a pause");

    let (_engine, h) = restarted(&f, h).await;
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 1, "it had finished");
    assert_eq!(f.router.sessions_of("writer").len(), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn work_goes_on_when_the_update_is_given_up() {
    let f = Fixture::new(
        &[("dev", ""), ("writer", "")],
        &[("two-steps", TWO_STEPS)],
        None,
    );
    f.router.script("dev", SAYS_DONE);
    f.router.script("writer", SAYS_DONE);
    f.engine.hold_work(true);
    let h = f.start("two-steps", WorkspaceMode::Worktree);
    at_rest(&f.engine, h.id()).await;
    assert!(f.router.sessions().is_empty());
    f.engine.hold_work(false);
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_the_human_paused_does_not_go_on_by_itself() {
    let f = Fixture::new(
        &[("dev", ""), ("writer", "")],
        &[("two-steps", TWO_STEPS)],
        None,
    );
    f.router.script("dev", SAYS_DONE);
    f.engine.hold_work(true);
    let h = f.start("two-steps", WorkspaceMode::Worktree);
    f.engine.pause(h.id()).unwrap();
    assert!(!at_rest(&f.engine, h.id()).await.goes_on);
    f.engine.hold_work(false);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(f.router.sessions().is_empty(), "still paused");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_waits_for_the_human_across_the_restart() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let h = f.start("solo", WorkspaceMode::Worktree);
    let id = h.id().clone();
    let (request, kind, _) = next_human(&mut rx, &id).await;
    assert_eq!(kind, HumanRequestKind::AskHuman);
    f.engine.hold_work(true);
    let run = at_rest(&f.engine, &id).await;
    assert_eq!(run.agents[0].state, HeldAgentState::WaitsForHuman);

    let (engine, h) = restarted(&f, h).await;
    assert!(
        h.state().pending.contains_key(&request),
        "the same question"
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(f.router.sessions_of("dev").len(), 1, "nothing is spent");
    let yes = HumanAnswer::Reply {
        text: "Yes, keep it.".into(),
    };
    engine.answer_human(&id, &request, yes).unwrap();
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert!(sessions[1].spec.resume.is_some());
    assert!(
        sessions[1].prompts[0].contains("Yes, keep it."),
        "{sessions:?}"
    );
    assert_eq!(requests(&f, &id), vec![request]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_given_during_the_wait_is_read_after_the_restart() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let h = f.start("solo", WorkspaceMode::Worktree);
    let id = h.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    f.engine.hold_work(true);
    let yes = HumanAnswer::Reply {
        text: "Yes, keep it.".into(),
    };
    f.engine.answer_human(&id, &request, yes).unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(at_rest(&f.engine, &id).await.goes_on);

    let (_engine, h) = restarted(&f, h).await;
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert!(
        sessions[1].prompts[0].contains("Yes, keep it."),
        "{sessions:?}"
    );
    assert_eq!(requests(&f, &id).len(), 1, "never asked twice");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_loop_goes_to_its_end_before_the_restart() {
    let f = Fixture::new(&[("dev", ""), ("writer", "")], &[("twice", LOOP)], None);
    f.router.script("dev", SLOW);
    f.router.script("writer", SAYS_DONE);
    let mut rx = f.engine.subscribe();
    let h = f.start("twice", WorkspaceMode::Worktree);
    let id = h.id().clone();
    next_journal(&mut rx, &id, |e| {
        matches!(e, ExecutionEvent::AgentMessage { .. }).then_some(())
    })
    .await;
    f.engine.hold_work(true);
    assert!(held(&f.engine, &id).starts_step_again);
    let run = at_rest(&f.engine, &id).await;
    assert!(!run.starts_step_again);
    assert_eq!(
        f.router.sessions_of("dev").len(),
        2,
        "both turns of the loop"
    );
    assert!(f.router.sessions_of("writer").is_empty());
    let (_engine, h) = restarted(&f, h).await;
    assert_finished(&finish(h).await, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("dev").len(), 2);
}
