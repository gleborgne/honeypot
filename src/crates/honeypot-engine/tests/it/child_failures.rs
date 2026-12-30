//! An agent hears at once of the failure of an agent it needs, and once only.

use crate::common::*;
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionStatus, PermissionDecision, RequestId,
};
use honeypot_engine::{EngineEvent, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// Blocks on a permission, then reports.
const SLOW: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Slow report." }
"#;

const BROKEN: &str = "turns:\n  - events:\n      - { type: error, message: boom }\n";

fn fixture(lead: &str) -> Fixture {
    let f = Fixture::no_repos(
        &[("dev", ""), ("slow", ""), ("broken", ""), ("quick", "")],
        &[("solo", SOLO)],
        None,
    );
    f.router.script("dev", lead);
    f.router.script("slow", SLOW);
    f.router.script("broken", BROKEN);
    f
}

async fn asked(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId) -> RequestId {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await
}

/// `dev-1` finished its turn number `n`.
async fn turns(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId, n: usize) {
    for _ in 0..n {
        next_journal(rx, id, |e| match e {
            ExecutionEvent::AgentTurnCompleted { agent, .. } if agent == "dev-1" => Some(()),
            _ => None,
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_agent_wakes_its_parent_while_the_others_work() {
    let f = fixture(
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: slow, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: broken, prompt: "part B" } }
  - events:
      - { type: message, text: "I do part B myself." }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    let (mut rx, mut done) = (f.engine.subscribe(), f.engine.subscribe());
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = asked(&mut rx, &id).await;
    // The second turn takes place while the slow agent still waits for its permission.
    turns(&mut done, &id, 2).await;
    assert_eq!(
        handle.state().agents["slow-2"].status,
        AgentRunStatus::Running
    );
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);

    let prompts = &f.router.sessions_of("dev")[0].prompts;
    assert_eq!(prompts.len(), 3);
    assert!(prompts[1].contains("broken-3 (failed)"), "{}", prompts[1]);
    assert!(prompts[1].contains("still work"), "{}", prompts[1]);
    assert!(prompts[1].contains("slow-2"), "{}", prompts[1]);
    // Not told twice, and the other one was not stopped.
    assert!(prompts[2].contains("Slow report."), "{}", prompts[2]);
    assert!(!prompts[2].contains("broken-3"), "{}", prompts[2]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_failure_of_an_optional_agent_waits_for_the_others() {
    let f = fixture(
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: slow, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: broken, prompt: "part B", optional: true } }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    let (mut rx, mut failed) = (f.engine.subscribe(), f.engine.subscribe());
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = asked(&mut rx, &id).await;
    next_journal(&mut failed, &id, |e| match e {
        ExecutionEvent::AgentStatusChanged { agent, status, .. }
            if agent == "broken-3" && *status == AgentRunStatus::Failed =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let prompts = &f.router.sessions_of("dev")[0].prompts;
    assert_eq!(prompts.len(), 2);
    assert!(prompts[1].contains("Slow report."), "{}", prompts[1]);
    assert!(prompts[1].contains("broken-3 (failed)"), "{}", prompts[1]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_result_wanted_early_wakes_the_parent_while_the_others_work() {
    let f = fixture(
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: slow, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: quick, prompt: "part B", early_result: true } }
  - events:
      - { type: message, text: "I use part B." }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    f.router.script(
        "quick",
        "turns:\n  - events:\n      - { type: message, text: Quick report. }\n",
    );
    let (mut rx, mut done) = (f.engine.subscribe(), f.engine.subscribe());
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let request = asked(&mut rx, &id).await;
    turns(&mut done, &id, 2).await;
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);

    let prompts = &f.router.sessions_of("dev")[0].prompts;
    assert_eq!(prompts.len(), 3);
    assert!(prompts[1].contains("Quick report."), "{}", prompts[1]);
    assert!(prompts[1].contains("still work"), "{}", prompts[1]);
    assert!(!prompts[1].contains("has failed"), "{}", prompts[1]);
    assert!(prompts[2].contains("Slow report."), "{}", prompts[2]);
    assert!(!prompts[2].contains("Quick report."), "{}", prompts[2]);
}
