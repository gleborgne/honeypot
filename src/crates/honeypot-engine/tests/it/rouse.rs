//! An agent that has finished works again for the agent that created it, and does not end
//! without a word.

use crate::common::*;
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionStatus, MailOutcome, PermissionDecision,
    RequestId,
};
use honeypot_engine::tools::{AgentId, ToolError, ToolResponse};
use honeypot_engine::{Caller, EngineEvent, ToolRequest, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// Creates the helper, then works on until its permission is given.
const LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "audit" } }
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm ci" } }
      - { type: message, text: "I wait." }
  - events:
      - { type: message, text: "All done." }
"#;

const HELPER: &str = r#"
turns:
  - events: [{ type: message, text: "The audit is done." }]
resumed:
  - events: [{ type: message, text: "Here is the full report." }]
"#;

fn fixture(lead: &str, helper: &str) -> Fixture {
    let agents = [("dev", ""), ("helper", ""), ("busy", "")];
    let f = Fixture::no_repos(&agents, &[("solo", SOLO)], None);
    f.router.script("dev", lead);
    f.router.script("helper", helper);
    f
}

async fn asked(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId) -> RequestId {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await
}

async fn succeeded(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId, who: &str) {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::AgentStatusChanged { agent, status, .. }
            if agent == who && *status == AgentRunStatus::Succeeded =>
        {
            Some(())
        }
        _ => None,
    })
    .await;
}

async fn send(
    f: &Fixture,
    id: &ExecutionId,
    from: &str,
    to: &str,
    needs_reply: bool,
) -> Result<ToolResponse, ToolError> {
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from(from),
    };
    let request = ToolRequest::SendMessage {
        to: to.into(),
        text: "Write the full report.".into(),
        needs_reply,
        reply_to: None,
        wait_seconds: None,
        reply_within: None,
    };
    f.engine.tools().call(&caller, request).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_works_again_for_its_creator() {
    let f = fixture(LEAD, HELPER);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let permission = asked(&mut rx, &id).await;

    // Mere news would be read by nobody.
    let refused = send(&f, &id, "dev-1", "helper-2", false).await.unwrap_err();
    assert!(refused.message.contains("needs_reply"), "{refused:?}");

    let sent = send(&f, &id, "dev-1", "helper-2", true).await.unwrap();
    let ToolResponse::MessageSent {
        recipients, note, ..
    } = sent
    else {
        panic!("{sent:?}");
    };
    assert_eq!(recipients, [AgentId::from("helper-2")]);
    assert!(note.unwrap().contains("works again"));
    succeeded(&mut rx, &id, "helper-2").await;
    f.engine
        .answer_permission(&id, &permission, PermissionDecision::AllowOnce)
        .unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // The same agent, in the same conversation: no other one was created.
    let helpers = f.router.sessions_of("helper");
    assert_eq!(helpers.len(), 2);
    assert!(helpers[1].spec.resume.is_some());
    assert!(helpers[1].prompts[0].contains("Write the full report."));
    assert_eq!(state.agents.len(), 2);
    let lead = &f.router.sessions_of("dev")[0].prompts;
    assert!(lead[1].contains("The audit is done."), "{lead:?}");
    assert!(lead[2].contains("Here is the full report."), "{lead:?}");
    assert!(!lead[2].contains("The audit is done."), "{lead:?}");
    // Its result was the answer.
    assert_eq!(state.mail[0].outcome, Some(MailOutcome::Answered));
    assert_eq!(f.replay(&id).mail, state.mail);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn only_its_creator_gives_more_work_to_a_finished_agent() {
    let lead = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "audit" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: busy, prompt: "fix" } }
  - events:
      - { type: message, text: "All done." }
"#;
    let f = fixture(lead, HELPER);
    f.router.script(
        "busy",
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm ci" } }
      - { type: message, text: "Fixed." }
"#,
    );
    let mut rx = f.engine.subscribe();
    let mut ends = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let permission = asked(&mut rx, &id).await;
    succeeded(&mut ends, &id, "helper-2").await;

    let refused = send(&f, &id, "busy-3", "helper-2", true).await.unwrap_err();
    assert!(refused.message.contains("only dev-1"), "{refused:?}");
    let unknown = send(&f, &id, "busy-3", "nobody", true).await.unwrap_err();
    assert!(unknown.message.contains("list_agents"), "{unknown:?}");

    f.engine
        .answer_permission(&id, &permission, PermissionDecision::AllowOnce)
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("helper").len(), 1);
}

const PLAIN_LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "audit" } }
  - events:
      - { type: message, text: "All done." }
"#;

/// What the creator reads of a helper that plays `script`, and what the helper was told.
async fn told(script: &str) -> (String, Vec<String>) {
    let f = fixture(PLAIN_LEAD, script);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let lead = f.router.sessions_of("dev")[0].prompts[1].clone();
    (lead, f.router.sessions_of("helper")[0].prompts.clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_ends_without_a_word_is_reminded_once() {
    let (lead, helper) = told(
        r#"
turns:
  - events: []
  - events: [{ type: message, text: "Three faults found." }]
"#,
    )
    .await;
    assert_eq!(helper.len(), 2);
    assert!(helper[1].contains("you said nothing"), "{helper:?}");
    assert!(lead.contains("Three faults found."), "{lead}");

    // Still nothing: its creator is told how to get a report.
    let (lead, helper) = told("turns: [{ events: [] }, { events: [] }]").await;
    assert_eq!(helper.len(), 2);
    assert!(lead.contains("It ended without a report"), "{lead}");
}
