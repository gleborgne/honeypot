//! Mail given with the answer of a tool, and requests whose answer is late.

use std::time::Duration;

use crate::common::*;
use honeypot_core::ExecutionId;
use honeypot_engine::tools::{AgentId, AgentMail, ToolError, ToolErrorCode, ToolResponse};
use honeypot_engine::{Caller, ExecutionHandle, McpBackend, ToolRequest, WorkspaceMode};
use honeypot_mcp::{CallerIdentity, Role, ToolBackend, WaitAgentRequest};

const LEAD_BY: &str = "
name: solo
steps:
  - id: work
    type: supervised
    supervisor: dev
    allowed_agents: [helper]
";

const LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
    hang: true
"#;

/// Works until its permission is given, then reports.
const HELPER: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
"#;

struct Run {
    f: Fixture,
    h: ExecutionHandle,
}

impl Run {
    /// `dev-1` and `helper-2` are at work.
    async fn new() -> Self {
        let agents = [("dev", ""), ("helper", "")];
        let f = Fixture::no_repos(&agents, &[("solo", LEAD_BY)], None);
        f.router.script("dev", LEAD);
        f.router.script("helper", HELPER);
        let h = f.start("solo", WorkspaceMode::CurrentBranch);
        let run = Self { f, h };
        run.soon("the helper asks", || !run.h.state().pending.is_empty())
            .await;
        // The request is journaled just before its author waits, and gives its slot back.
        run.soon("only dev-1 holds a slot", || {
            run.f.engine.scheduler().inspect(|s| s.running_total()) == 1
        })
        .await;
        run
    }

    async fn soon(&self, what: &str, f: impl Fn() -> bool) {
        for _ in 0..6000 {
            if f() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("never: {what}");
    }

    fn id(&self) -> &ExecutionId {
        self.h.id()
    }

    async fn call(&self, agent: &str, request: ToolRequest) -> Result<ToolResponse, ToolError> {
        let caller = Caller {
            execution: self.id().clone(),
            agent: AgentId::from(agent),
        };
        self.f.engine.tools().call(&caller, request).await
    }

    fn mcp(&self, agent: &str) -> (McpBackend, CallerIdentity) {
        let caller = CallerIdentity {
            project: "p".into(),
            execution: self.id().to_string(),
            task: None,
            step: None,
            agent: agent.into(),
            role: Role::Agent,
            hidden: Vec::new(),
        };
        (McpBackend::new(self.f.engine.tools()), caller)
    }

    /// What comes with the answer of the next tool `agent` calls.
    fn attached(&self, agent: &str) -> Option<String> {
        let (backend, caller) = self.mcp(agent);
        backend.mail_for(&caller)
    }

    async fn unread(&self, agent: &str) -> Vec<AgentMail> {
        match self.call(agent, ToolRequest::ReadMessages).await {
            Ok(ToolResponse::Messages { messages }) => messages,
            other => panic!("{other:?}"),
        }
    }
}

fn news(to: &str, text: &str) -> ToolRequest {
    ToolRequest::SendMessage {
        to: to.into(),
        text: text.into(),
        needs_reply: false,
        reply_to: None,
        wait_seconds: None,
        reply_within: None,
    }
}

/// A question; how long its author waits, and after how long it wants to know.
fn question(wait: Option<u32>, within: Option<u32>) -> ToolRequest {
    ToolRequest::SendMessage {
        to: "helper-2".into(),
        text: "Which port?".into(),
        needs_reply: false,
        reply_to: None,
        wait_seconds: wait,
        reply_within: within,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn mail_comes_with_the_answer_of_a_tool_whole_and_in_order() {
    let run = Run::new().await;
    assert_eq!(run.attached("dev-1"), None);
    for n in 1..=6 {
        let text = format!("News {n}.");
        run.call("helper-2", news("dev-1", &text)).await.unwrap();
    }
    let long = "x".repeat(3_000);
    run.call("helper-2", news("dev-1", &long)).await.unwrap();

    let first = run.attached("dev-1").unwrap();
    assert!(first.contains("News 1.") && first.contains("News 5."));
    assert!(!first.contains("News 6."));
    assert!(first.contains("2 message(s)") && first.contains("read_messages"));
    let second = run.attached("dev-1").unwrap();
    assert!(second.contains("News 6.") && !second.contains("xxx"));
    // Too long to come along, and it was said.
    assert!(!second.contains("read_messages"));
    assert_eq!(run.attached("dev-1"), None);
    let left = run.unread("dev-1").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].mail.text, long);
    run.f.engine.cancel(run.id()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_comes_along_while_the_agent_waits_in_another_call() {
    let run = Run::new().await;
    // The helper waits for a permission.
    run.call("dev-1", news("helper-2", "Hurry.")).await.unwrap();
    assert_eq!(run.attached("helper-2"), None);
    assert_eq!(run.unread("helper-2").await.len(), 1);
    run.f.engine.cancel(run.id()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_author_of_a_request_hears_once_that_the_answer_is_late() {
    let run = Run::new().await;
    run.call("dev-1", question(None, Some(1))).await.unwrap();
    let asked = run.h.state().mail[0].mail.clone();
    assert!(asked.needs_reply && asked.deadline.is_some());
    assert_eq!(run.h.state().requests_to("helper-2").overdue, 0);
    run.soon("the answer is late", || run.h.state().mail.len() == 2)
        .await;
    assert_eq!(run.h.state().requests_to("helper-2").overdue, 1);
    let told = run.unread("dev-1").await;
    assert_eq!(told.len(), 1);
    assert!(told[0].mail.text.contains("has not answered"));
    assert_eq!(told[0].mail.reply_to.as_ref(), Some(&asked.id));

    // It still comes, and nothing is late any more.
    let mut answer = news("dev-1", "8080");
    if let ToolRequest::SendMessage { reply_to, .. } = &mut answer {
        *reply_to = Some(asked.id.clone());
    }
    run.call("helper-2", answer).await.unwrap();
    assert_eq!(run.unread("dev-1").await[0].mail.text, "8080");
    assert_eq!(run.h.state().requests_to("helper-2").overdue, 0);
    assert_eq!(run.f.replay(run.id()).mail, run.h.state().mail);
    run.f.engine.cancel(run.id()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_wait_without_an_answer_leaves_a_late_request_and_no_message() {
    let run = Run::new().await;
    let sent = run.call("dev-1", question(Some(1), None)).await.unwrap();
    assert!(matches!(
        sent,
        ToolResponse::MessageSent { answer: None, .. }
    ));
    assert!(run.h.state().mail[0].overdue);
    assert_eq!(run.h.state().requests_to("helper-2").overdue, 1);
    // The tool said it.
    assert!(run.unread("dev-1").await.is_empty());
    run.f.engine.cancel(run.id()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_supervisor_reads_what_is_expected_of_it_before_the_end_of_the_step() {
    let run = Run::new().await;
    let mut ask = news("dev-1", "May I drop the table?");
    if let ToolRequest::SendMessage { needs_reply, .. } = &mut ask {
        *needs_reply = true;
    }
    run.call("helper-2", ask).await.unwrap();
    let stop = ToolRequest::StopAgent {
        agent: AgentId::from("helper-2"),
    };
    run.call("dev-1", stop).await.unwrap();
    let complete = || run.call("dev-1", ToolRequest::CompleteStep { summary: None });
    let refused = complete().await.unwrap_err();
    assert_eq!(refused.code, ToolErrorCode::Refused);
    assert!(refused.message.contains("read_messages"), "{refused}");
    run.unread("dev-1").await;
    complete().await.unwrap();
    run.f.engine.cancel(run.id()).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waiting_for_the_first_of_several_agents_says_which_one_ended() {
    let run = Run::new().await;
    let wait = |agent_id: Option<&str>, any: &[&str]| {
        let (backend, caller) = run.mcp("dev-1");
        let request = WaitAgentRequest {
            agent_id: agent_id.map(str::to_owned),
            any: any.iter().map(|id| (*id).to_owned()).collect(),
        };
        async move { backend.wait_agent(&caller, request).await }
    };
    assert!(wait(None, &[]).await.is_err());
    assert!(wait(Some("helper-2"), &["helper-2"]).await.is_err());
    let request = run.h.state().pending.keys().next().cloned().unwrap();
    let decision = honeypot_core::PermissionDecision::AllowOnce;
    let answer = run.f.engine.answer_permission(run.id(), &request, decision);
    answer.unwrap();
    let waited = wait(None, &["helper-2"]).await.unwrap();
    assert_eq!(waited.status, "done");
    assert_eq!(waited.agent_id.as_deref(), Some("helper-2"));
    assert_eq!(waited.result.as_deref(), Some("Report."));
    assert!(waited.remaining.is_empty());
    // It has it.
    assert!(wait(None, &["helper-2"]).await.is_err());
    run.f.engine.cancel(run.id()).await.unwrap();
}
