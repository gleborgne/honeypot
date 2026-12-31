//! Mail between agents when things go wrong: calls cut on the way, calls made together, circles,
//! a restart of the service. Nothing may be lost, and nothing may wait for ever.

use std::sync::Arc;
use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::WaitReason;
use honeypot_core::{AgentRunStatus, ExecutionId, HarnessKind, MailOutcome};
use honeypot_engine::scheduler::{SchedulerHandle, SchedulerLimits};
use honeypot_engine::tools::{AgentId, AgentMail, ToolError, ToolErrorCode, ToolResponse};
use honeypot_engine::{
    Caller, Engine, EngineConfig, ExecutionHandle, HarnessRegistry, TaskSpec, ToolRequest,
    WorkspaceMode,
};

const SOLO: &str = "
name: solo
steps:
  - id: work
    type: agent
    agent: dev
";

/// Creates two agents, then stays in its turn.
const LEAD: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: hog, prompt: "part B" } }
    hang: true
"#;

/// The same with the first agent only.
const ONE: &str = r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: helper, prompt: "part A" } }
    hang: true
"#;

/// Waits for a permission: it holds no place.
const HELPER: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
"#;

/// Never ends its turn: it keeps its place.
const HOG: &str = "
turns:
  - { events: [{ type: message, text: Hog. }], hang: true }
resumed:
  - { events: [{ type: message, text: Again. }], hang: true }
";

fn fixture(lead: &str, slots: Option<usize>) -> Fixture {
    let agents = [("dev", ""), ("helper", ""), ("hog", "")];
    let f = Fixture::no_repos(&agents, &[("solo", SOLO)], slots);
    f.router.script("dev", lead);
    f.router.script("helper", HELPER);
    f.router.script("hog", HOG);
    f
}

async fn soon(what: &str, f: impl Fn() -> bool) {
    for _ in 0..6000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}

fn is(h: &ExecutionHandle, agent: &str, status: AgentRunStatus) -> bool {
    let state = h.state();
    state.agents.get(agent).is_some_and(|a| a.status == status)
}

/// The run, once its three agents work.
async fn three_at_work(f: &Fixture) -> ExecutionHandle {
    let h = f.start("solo", WorkspaceMode::CurrentBranch);
    soon("three agents at work", || {
        is(&h, "helper-2", AgentRunStatus::Running) && is(&h, "hog-3", AgentRunStatus::Running)
    })
    .await;
    created(f, &h, "helper-2").await;
    created(f, &h, "hog-3").await;
    h
}

/// `agent` belongs to `dev-1`: the journal knows it a little earlier.
async fn created(f: &Fixture, h: &ExecutionHandle, agent: &str) {
    let read = ToolRequest::ReadResult {
        agent: AgentId::from(agent),
    };
    for _ in 0..6000 {
        let known = call(&f.engine, h.id(), "dev-1", read.clone()).await;
        if known.is_ok() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {agent} is created");
}

async fn one_created(f: &Fixture) -> ExecutionHandle {
    let h = f.start("solo", WorkspaceMode::CurrentBranch);
    created(f, &h, "helper-2").await;
    h
}

async fn call(
    engine: &Engine,
    id: &ExecutionId,
    agent: &str,
    request: ToolRequest,
) -> Result<ToolResponse, ToolError> {
    let caller = Caller {
        execution: id.clone(),
        agent: AgentId::from(agent),
    };
    engine.tools().call(&caller, request).await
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

fn question(to: &str) -> ToolRequest {
    ToolRequest::SendMessage {
        to: to.into(),
        text: "Which port?".into(),
        needs_reply: false,
        reply_to: None,
        wait_seconds: Some(60),
        reply_within: None,
    }
}

fn wait(agent: &str) -> ToolRequest {
    ToolRequest::WaitAgent {
        agents: vec![AgentId::from(agent)],
        any: false,
    }
}

async fn unread(engine: &Engine, id: &ExecutionId, agent: &str) -> Vec<AgentMail> {
    match call(engine, id, agent, ToolRequest::ReadMessages).await {
        Ok(ToolResponse::Messages { messages }) => messages,
        other => panic!("{other:?}"),
    }
}

/// Once `agent` has received a question, the id of this question.
async fn asked(h: &ExecutionHandle, agent: &str) -> String {
    let find = || {
        let state = h.state();
        let mail = state.mail.iter().find(|m| m.mail.to == agent);
        mail.map(|m| m.mail.id.clone())
    };
    soon("a question", || find().is_some()).await;
    find().unwrap()
}

/// `hog-3` takes the only place while `dev-1` waits.
async fn no_place_left(f: &Fixture, h: &ExecutionHandle) {
    soon("the helper asks", || !h.state().pending.is_empty()).await;
    let hog = ToolRequest::SpawnAgent {
        agent: "hog".into(),
        prompt: "part B".into(),
        repo: None,
        key: None,
        label: None,
        worktree: Default::default(),
        items: Vec::new(),
        optional: false,
        early_result: false,
        worker: false,
        runs_on: Default::default(),
    };
    call(&f.engine, h.id(), "dev-1", hog).await.unwrap();
    soon("hog", || is(h, "hog-3", AgentRunStatus::Running)).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_goes_to_the_one_that_asked_and_to_nobody_else() {
    let f = fixture(LEAD, None);
    let h = three_at_work(&f).await;
    let id = h.id().clone();
    let ask = message("helper-2", "Which port?", true, None);
    call(&f.engine, &id, "dev-1", ask).await.unwrap();
    let mail = h.state().mail[0].mail.id.clone();

    let wrong = message("hog-3", "8080", false, Some(&mail));
    let refused = call(&f.engine, &id, "helper-2", wrong).await.unwrap_err();
    assert_eq!(refused.code, ToolErrorCode::InvalidInput);
    assert!(refused.message.contains("dev-1"), "{}", refused.message);
    assert_eq!(h.state().mail[0].outcome, None);
    assert!(unread(&f.engine, &id, "hog-3").await.is_empty());

    // By its name as well.
    let right = message("dev", "8080", false, Some(&mail));
    call(&f.engine, &id, "helper-2", right).await.unwrap();
    assert_eq!(h.state().mail[0].outcome, Some(MailOutcome::Answered));
    assert_eq!(unread(&f.engine, &id, "dev-1").await[0].mail.text, "8080");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_seen_by_a_wait_cut_before_its_place_came_back_is_not_lost() {
    let f = fixture(ONE, Some(1));
    let h = one_created(&f).await;
    let id = h.id().clone();
    let asks = async {
        no_place_left(&f, &h).await;
        let ask = message("dev-1", "Which port?", true, None);
        call(&f.engine, &id, "helper-2", ask).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    tokio::select! {
        waited = call(&f.engine, &id, "dev-1", wait("helper-2")) => panic!("{waited:?}"),
        () = asks => {}
    }
    assert_eq!(h.state().requests_to("dev-1").waiting, 1);
    let left = unread(&f.engine, &id, "dev-1").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].mail.text, "Which port?");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_seen_by_a_question_cut_before_its_place_came_back_is_not_lost() {
    let f = fixture(ONE, Some(1));
    let h = one_created(&f).await;
    let id = h.id().clone();
    let answers = async {
        let mail = asked(&h, "helper-2").await;
        no_place_left(&f, &h).await;
        let answer = message("dev-1", "8080", false, Some(&mail));
        call(&f.engine, &id, "helper-2", answer).await.unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;
    };
    tokio::select! {
        answer = call(&f.engine, &id, "dev-1", question("helper-2")) => panic!("{answer:?}"),
        () = answers => {}
    }
    let left = unread(&f.engine, &id, "dev-1").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].mail.text, "8080");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_ends_all_the_waits_made_together() {
    let f = fixture(LEAD, None);
    let h = three_at_work(&f).await;
    let id = h.id().clone();
    let ask = async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let ask = message("dev-1", "Which port?", true, None);
        call(&f.engine, &id, "helper-2", ask).await.unwrap();
    };
    let waits = async {
        tokio::join!(
            call(&f.engine, &id, "dev-1", wait("helper-2")),
            call(&f.engine, &id, "dev-1", wait("hog-3")),
            ask
        )
    };
    let (one, two, ()) = tokio::time::timeout(Duration::from_secs(10), waits)
        .await
        .expect("both waits end");
    let given: usize = [one, two]
        .into_iter()
        .map(|waited| match waited.unwrap() {
            ToolResponse::Waited {
                requests, results, ..
            } => {
                assert!(results.is_empty());
                requests.len()
            }
            other => panic!("{other:?}"),
        })
        .sum();
    assert_eq!(given, 1, "told once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_circle_of_three_questions_is_refused() {
    let f = fixture(LEAD, None);
    let h = three_at_work(&f).await;
    let id = h.id().clone();
    let first = call(&f.engine, &id, "dev-1", question("helper-2"));
    let second = call(&f.engine, &id, "helper-2", question("hog-3"));
    let closes = async {
        let to_helper = asked(&h, "helper-2").await;
        let to_hog = asked(&h, "hog-3").await;
        let refused = call(&f.engine, &id, "hog-3", question("dev-1"))
            .await
            .unwrap_err();
        assert_eq!(refused.code, ToolErrorCode::InvalidInput);
        // Nothing left: nobody received it.
        assert_eq!(h.state().requests_to("dev-1").waiting, 0);
        let answer = message("helper-2", "8080", false, Some(&to_hog));
        call(&f.engine, &id, "hog-3", answer).await.unwrap();
        let answer = message("dev-1", "8080", false, Some(&to_helper));
        call(&f.engine, &id, "helper-2", answer).await.unwrap();
        // Everyone has its answer: there is no circle any more, even before they go on.
        let ask = call(&f.engine, &id, "hog-3", question("dev-1"));
        let asked = tokio::time::timeout(Duration::from_millis(300), ask).await;
        assert!(asked.is_err(), "it waits: {asked:?}");
    };
    let (first, second, ()) = tokio::join!(first, second, closes);
    for answer in [first, second] {
        let ToolResponse::MessageSent { answer, .. } = answer.unwrap() else {
            panic!("not a message");
        };
        assert_eq!(answer.unwrap().mail.text, "8080");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_agents_that_ask_each_other_at_once_do_not_both_wait() {
    let f = fixture(LEAD, None);
    let h = three_at_work(&f).await;
    let id = h.id().clone();
    for _ in 0..20 {
        let ask = |from: &'static str, to: &'static str| {
            let (engine, id) = (f.engine.clone(), id.clone());
            tokio::spawn(async move { call(&engine, &id, from, question(to)).await })
        };
        let mut one = ask("helper-2", "hog-3");
        let mut two = ask("hog-3", "helper-2");
        let refused = tokio::time::timeout(Duration::from_secs(5), async {
            tokio::select! {
                r = &mut one => r,
                r = &mut two => r,
            }
        })
        .await
        .expect("one of them is refused");
        assert_eq!(
            refused.unwrap().unwrap_err().code,
            ToolErrorCode::InvalidInput
        );
        for task in [&one, &two] {
            task.abort();
        }
        soon("both are over", || one.is_finished() && two.is_finished()).await;
    }
}

/// Stops the service and starts another one, where the run goes on.
async fn restarted(f: &Fixture, h: ExecutionHandle) -> (Engine, ExecutionHandle) {
    let id = h.id().clone();
    f.engine.shut_down().await;
    drop(h);
    let mut harnesses = HarnessRegistry::new();
    harnesses.register_bridged(HarnessKind::Fake, Arc::new(f.router.clone()));
    let one_place = SchedulerLimits::default().with_total(1);
    let config = EngineConfig::new(f.layout.clone(), harnesses)
        .with_scheduler(SchedulerHandle::new(one_place));
    let engine = Engine::new(config);
    let folder = f.folder_of(&id);
    engine.recover_interrupted(&folder).unwrap();
    let task = TaskSpec::new("Add a greeting");
    let h = engine
        .resume_interrupted(&f.project(), &id, &folder, task)
        .unwrap();
    (engine, h)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_the_journal_tells_who_lives_and_unread_mail_is_still_there() {
    let f = fixture(
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: hog, prompt: "part A" } }
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: hog, prompt: "part B" } }
resumed:
  - events: [{ type: message, text: Resumed. }]
"#,
        Some(1),
    );
    let h = f.start("solo", WorkspaceMode::Worktree);
    let id = h.id().clone();
    let settled = |h: &ExecutionHandle| {
        let of = |status| ["hog-2", "hog-3"].iter().any(|a| is(h, a, status));
        is(h, "dev-1", AgentRunStatus::Asleep)
            && of(AgentRunStatus::Running)
            && of(AgentRunStatus::Queued)
    };
    soon("one asleep, one at work, one queued", || settled(&h)).await;
    soon("a session", || f.router.sessions_of("hog").len() == 1).await;
    let ask = message("hog-2", "Which port?", true, None);
    call(&f.engine, &id, "dev-1", ask).await.unwrap();

    // Twice: what the first restart writes must not confuse the second one.
    let (first, h) = restarted(&f, h).await;
    soon("the same after a restart", || settled(&h)).await;
    first.shut_down().await;
    let (engine, h) = restarted(&f, h).await;
    soon("the same after two restarts", || settled(&h)).await;

    let state = h.state();
    let sleeps = state.agent_wait("dev-1").unwrap();
    assert_eq!(sleeps.reason, WaitReason::Children);
    assert_eq!(sleeps.agents, ["hog-2", "hog-3"]);
    let left = unread(&engine, &id, "hog-2").await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].mail.text, "Which port?");
    assert_eq!(h.state().mail[0].outcome, Some(MailOutcome::Submitted));
    engine.shut_down().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn after_a_restart_an_agent_the_human_stopped_still_waits_for_them() {
    let f = fixture(
        "turns: [{ events: [{ type: message, text: Working. }], hang: true }]",
        None,
    );
    let h = f.start("solo", WorkspaceMode::Worktree);
    let id = h.id().clone();
    soon("a session", || f.router.sessions_of("dev").len() == 1).await;
    soon("its first words", || {
        h.state()
            .agents
            .get("dev-1")
            .is_some_and(|a| a.status == AgentRunStatus::Running && a.pulse.seen_seq > 0)
    })
    .await;
    soon("its turn stops", || {
        f.engine.stop_turn(&id, "dev-1").is_ok()
    })
    .await;
    let waits = |h: &ExecutionHandle| is(h, "dev-1", AgentRunStatus::WaitingMessage);
    soon("it waits for the user", || waits(&h)).await;
    let (engine, h) = restarted(&f, h).await;
    soon("it still does", || waits(&h)).await;
    assert_eq!(
        h.state().agent_wait("dev-1").unwrap().reason,
        WaitReason::Message
    );
    engine.shut_down().await;
}
