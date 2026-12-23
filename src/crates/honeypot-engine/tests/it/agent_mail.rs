//! Messages between agents: a request reaches its reader before it ends, news holds nobody
//! back, and the author of a lost request hears of it.

use crate::common::*;
use honeypot_core::projection::{ExecutionState, RequestCount};
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, MailOutcome, PermissionDecision, RequestId,
};
use honeypot_engine::tools::{AgentId, ToolError, ToolErrorCode, ToolResponse};
use honeypot_engine::{Caller, EngineEvent, ToolRequest, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

const LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
  - events:
      - { type: message, text: "Understood." }
  - events:
      - { type: message, text: "All done." }
"#;

/// Blocks on a permission in each of its two turns.
const HELPER: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
  - events:
      - { type: permission_requested, request_id: p2, tool: Bash, input: { command: "npm run lint" } }
      - { type: message, text: "Second report." }
"#;

fn fixture(lead: &str) -> Fixture {
    let f = Fixture::new(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
    f.router.script("dev", lead);
    f.router.script("helper", HELPER);
    f
}

async fn asked(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId) -> RequestId {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await
}

fn allow(f: &Fixture, id: &ExecutionId, request: &RequestId) {
    f.engine
        .answer_permission(id, request, PermissionDecision::AllowOnce)
        .unwrap();
}

async fn call(
    f: &Fixture,
    id: &ExecutionId,
    agent: &str,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from(agent),
    };
    f.engine.tools().call(&caller, request).await
}

fn message(to: &str, text: &str, needs_reply: bool, reply_to: Option<&str>) -> ToolRequest {
    ToolRequest::SendMessage {
        to: to.into(),
        text: text.into(),
        needs_reply,
        reply_to: reply_to.map(str::to_owned),
    }
}

fn outcomes(state: &ExecutionState) -> Vec<Option<MailOutcome>> {
    state.mail.iter().map(|m| m.outcome).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_is_received_before_the_end_and_its_answer_comes_back() {
    let f = fixture(LEAD);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let first = asked(&mut rx, &id).await;

    let request = message("helper", "Which port do you use?", true, None);
    call(&f, &id, "dev-1", request).await.unwrap();
    let waiting = RequestCount {
        waiting: 1,
        lost: 0,
    };
    assert_eq!(handle.state().requests_to("helper-2"), waiting);
    let mail = handle.state().mail[0].mail.id.clone();

    // Its only turn ends: it gets another one for the request.
    allow(&f, &id, &first);
    let second = asked(&mut rx, &id).await;
    let prompt = f.router.sessions_of("helper")[0].prompts[1].clone();
    assert!(prompt.contains("Which port do you use?"), "{prompt}");
    assert!(prompt.contains(&mail), "{prompt}");
    assert_eq!(outcomes(&handle.state()), [Some(MailOutcome::Submitted)]);

    // An answer to a request it never received is refused, and sends nothing.
    let wrong = message("dev-1", "8080", false, Some("nothing"));
    let refused = call(&f, &id, "helper-2", wrong).await.unwrap_err();
    assert_eq!(refused.code, ToolErrorCode::InvalidInput);
    let answer = message("dev-1", "8080", false, Some(&mail));
    call(&f, &id, "helper-2", answer).await.unwrap();
    allow(&f, &id, &second);

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(outcomes(&state), [Some(MailOutcome::Answered)]);
    let prompts = f.router.sessions_of("dev")[0].prompts.join("\n");
    assert!(prompts.contains("8080"), "{prompts}");
    // The journal alone tells the same.
    assert_eq!(f.replay(&id).mail, state.mail);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn news_holds_nobody_back() {
    let f = fixture(LEAD);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let first = asked(&mut rx, &id).await;
    let news = message("helper-2", "The port is free.", false, None);
    call(&f, &id, "dev-1", news).await.unwrap();
    allow(&f, &id, &first);

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.router.sessions_of("helper")[0].prompts.len(), 1);
    assert!(state.mail.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_author_of_a_lost_request_hears_of_it() {
    let f = fixture(LEAD);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    asked(&mut rx, &id).await;
    let request = message("helper-2", "Which port do you use?", true, None);
    call(&f, &id, "dev-1", request).await.unwrap();
    let stop = ToolRequest::StopAgent {
        agent: AgentId::from("helper-2"),
    };
    call(&f, &id, "dev-1", stop).await.unwrap();

    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let lost = RequestCount {
        waiting: 0,
        lost: 1,
    };
    assert_eq!(state.requests_to("helper-2"), lost);
    let prompts = f.router.sessions_of("dev")[0].prompts.join("\n");
    assert!(
        prompts.contains("without having received your message: \"Which port do you use?\""),
        "{prompts}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_name_held_by_two_agents_is_refused() {
    let f = fixture(
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: helper, prompt: "part B" } }
  - events:
      - { type: message, text: "All done." }
"#,
    );
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let requests = [asked(&mut rx, &id).await, asked(&mut rx, &id).await];
    let refused = call(&f, &id, "dev-1", message("helper", "Hello.", true, None))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ToolErrorCode::InvalidInput);
    assert!(refused.message.contains("helper-2"), "{}", refused.message);
    assert!(refused.message.contains("helper-3"), "{}", refused.message);
    assert!(handle.state().mail.is_empty());
    for request in &requests {
        allow(&f, &id, request);
    }
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}
