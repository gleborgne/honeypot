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

/// Its first turn goes on until its permission is given.
const BUSY_LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
      - { type: permission_requested, request_id: p0, tool: Bash, input: { command: "npm ci" } }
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
    let f = Fixture::no_repos(&[("dev", ""), ("helper", "")], &[("solo", SOLO)], None);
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
        wait_seconds: None,
        reply_within: None,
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
        overdue: 0,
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
        overdue: 0,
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

fn question(to: &str, text: &str, seconds: u32) -> ToolRequest {
    ToolRequest::SendMessage {
        to: to.into(),
        text: text.into(),
        needs_reply: false,
        reply_to: None,
        wait_seconds: Some(seconds),
        reply_within: None,
    }
}

fn answer_of(response: ToolResponse) -> Option<String> {
    match response {
        ToolResponse::MessageSent { answer, .. } => answer.map(|a| a.mail.text),
        other => panic!("{other:?}"),
    }
}

/// The lead waits for its helper with `wait_agent`, and the helper needs an answer of the lead.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_waits_for_the_answer_of_the_one_that_waits_for_it() {
    let f = fixture(BUSY_LEAD);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let both = [asked(&mut rx, &id).await, asked(&mut rx, &id).await];

    let asks = call(&f, &id, "helper-2", question("dev-1", "Which port?", 60));
    let leads = async {
        let wait = ToolRequest::WaitAgent {
            agents: vec![AgentId::from("helper-2")],
            any: false,
        };
        let ToolResponse::Waited {
            results, requests, ..
        } = call(&f, &id, "dev-1", wait).await.unwrap()
        else {
            panic!("not a wait");
        };
        assert!(results.is_empty());
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].mail.text, "Which port?");
        // Each would wait for the other.
        let back = call(&f, &id, "dev-1", question("helper-2", "Why?", 60)).await;
        assert_eq!(back.unwrap_err().code, ToolErrorCode::InvalidInput);
        let answer = message("helper-2", "8080", false, Some(&requests[0].mail.id));
        call(&f, &id, "dev-1", answer).await.unwrap();
    };
    let (asked, ()) = tokio::join!(asks, leads);
    assert_eq!(answer_of(asked.unwrap()).as_deref(), Some("8080"));
    let state = handle.state();
    assert_eq!(outcomes(&state), [Some(MailOutcome::Answered)]);

    // Nobody answers: it is told so, and the question stays with its reader.
    let silent = call(&f, &id, "helper-2", question("dev-1", "And the host?", 1)).await;
    assert_eq!(answer_of(silent.unwrap()), None);
    assert_eq!(handle.state().requests_to("dev-1").waiting, 1);
    for request in &both {
        allow(&f, &id, request);
    }
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let prompts = f.router.sessions_of("dev")[0].prompts.join("\n");
    assert!(prompts.contains("And the host?"), "{prompts}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_question_to_an_agent_that_ends_does_not_wait_for_nothing() {
    let f = fixture(BUSY_LEAD);
    let mut rx = f.engine.subscribe();
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let both = [asked(&mut rx, &id).await, asked(&mut rx, &id).await];
    let asks = call(&f, &id, "dev-1", question("helper-2", "Which port?", 60));
    let stops = async {
        while handle.state().requests_to("helper-2").waiting == 0 {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        let stop = ToolRequest::StopAgent {
            agent: AgentId::from("helper-2"),
        };
        call(&f, &id, "dev-1", stop).await.unwrap();
    };
    let (asked, ()) = tokio::join!(asks, stops);
    let told = answer_of(asked.unwrap()).unwrap();
    assert!(told.contains("ended without having received"), "{told}");
    // The request of the helper went away with it.
    for request in &both {
        let _ = f
            .engine
            .answer_permission(&id, request, PermissionDecision::AllowOnce);
    }
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(state.requests_to("helper-2").lost, 1);
}
