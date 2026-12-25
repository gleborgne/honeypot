//! Runs started by a supervisor inside its task (`start_run`).

use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::common::*;
use async_trait::async_trait;
use honeypot_config::ResolvedOrchestration;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, PermissionDecision, RequestId,
    RunOrigin,
};
use honeypot_engine::tools::{AgentId, AgentStatus, ToolError, ToolErrorCode, ToolResponse};
use honeypot_engine::{
    Caller, Engine, EngineEvent, RunHost, RunRequest, RunStarted, StartRequest, TaskSpec,
    ToolRequest, WorkspaceMode,
};
use honeypot_store::TaskLayout;
use tokio::sync::broadcast;

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [dev]
    max_agents: 2
"#;

const PART: &str = r#"
name: part
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// Blocks on a permission, then reports. The other turns are for what it receives meanwhile.
const ASKS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Report." }
  - events: [{ type: message, text: "Report 2." }]
  - events: [{ type: message, text: "Report 3." }]
"#;

/// Starts `part` whatever is asked, like the service does with the recipes of the root folder.
struct Host {
    engine: Engine,
    folder: Mutex<Option<TaskLayout>>,
    recipe: ResolvedOrchestration,
    started: Mutex<Vec<(RunOrigin, ExecutionId)>>,
}

#[async_trait]
impl RunHost for Host {
    async fn start_run(&self, request: RunRequest) -> Result<RunStarted, ToolError> {
        let mut started = self.started.lock().unwrap();
        let known = started.iter().find(|(o, _)| o.key == request.origin.key);
        if let Some((_, execution)) = known {
            return Ok(RunStarted {
                execution: execution.clone(),
                orchestration: "part".into(),
                existing: true,
            });
        }
        let mut task = TaskSpec::new("Whole task").part(&request.origin);
        task.id = request.task;
        let handle = self
            .engine
            .start(StartRequest {
                folder: self.folder.lock().unwrap().clone().unwrap(),
                task,
                resolved: self.recipe.clone(),
                mode: WorkspaceMode::Worktree,
                repos: None,
                start_from: request.start_from,
                commits: Default::default(),
            })
            .map_err(|e| ToolError::refused(e.to_string()))?;
        started.push((request.origin, handle.id().clone()));
        Ok(RunStarted {
            execution: handle.id().clone(),
            orchestration: "part".into(),
            existing: false,
        })
    }
}

fn fixture() -> (Fixture, Arc<Host>) {
    let f = Fixture::new(
        &[("lead", ""), ("dev", "")],
        &[("team", TEAM), ("part", PART)],
        None,
    );
    let host = Arc::new(Host {
        engine: f.engine.clone(),
        folder: Mutex::default(),
        recipe: f.resolve("part"),
        started: Mutex::default(),
    });
    f.engine.set_run_host(host.clone());
    (f, host)
}

/// Starts `team`. The folder of its task is given to the host before any agent can ask.
fn start(f: &Fixture, host: &Host) -> honeypot_engine::ExecutionHandle {
    let task = TaskSpec::new("Whole task");
    let folder = f.task_folder(&task);
    *host.folder.lock().unwrap() = Some(folder.clone());
    f.engine
        .start(StartRequest {
            folder,
            task,
            resolved: f.resolve("team"),
            mode: WorkspaceMode::Worktree,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        })
        .unwrap()
}

async fn permission(rx: &mut broadcast::Receiver<EngineEvent>, id: &ExecutionId) -> RequestId {
    next_journal(rx, id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await
}

fn run(key: &str) -> ToolRequest {
    ToolRequest::StartRun {
        key: key.into(),
        prompt: "Do part A.".into(),
        title: None,
        orchestration: None,
        project: None,
        repos: Vec::new(),
        inputs: Vec::new(),
    }
}

fn caller(execution: &ExecutionId, agent: &str) -> Caller {
    Caller {
        execution: execution.clone(),
        agent: AgentId::from(agent),
    }
}

fn code(result: Result<ToolResponse, ToolError>) -> ToolErrorCode {
    result.unwrap_err().code
}

fn commit(dir: &Path, file: &str) {
    std::fs::write(dir.join(file), "work\n").unwrap();
    git(dir, &["add", "-A"]);
    git(dir, &["commit", "-q", "-m", file]);
}

/// The state of `id` once it no longer runs.
async fn ended(f: &Fixture, id: &ExecutionId) -> ExecutionState {
    tokio::time::timeout(TIMEOUT, async {
        while f.engine.live_executions().contains(id) {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("the run ends in time");
    f.replay(id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_supervisor_sleeps_during_its_run_and_wakes_with_the_result() {
    let (f, host) = fixture();
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: r1, name: start_run, input: { key: part-a, title: "Part A", prompt: "Do part A." } }
  - events:
      - { type: tool_call, id: c1, name: complete_step, input: {} }
"#,
    );
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let mut sleeps = f.engine.subscribe();
    let handle = start(&f, &host);
    let id = handle.id().clone();
    next_journal(&mut sleeps, &id, |e| match e {
        ExecutionEvent::AgentStatusChanged { status, .. } => {
            (*status == honeypot_core::AgentRunStatus::Asleep).then_some(())
        }
        _ => None,
    })
    .await;
    let child = host.started.lock().unwrap()[0].1.clone();
    let asked = permission(&mut rx, &child).await;

    // The run knows its part and the whole task, and works in its own copy.
    let prompt = f.router.sessions_of("dev")[0].prompts[0].clone();
    assert!(prompt.contains("Do part A."), "{prompt}");
    let copy = f.worktree(&child);
    assert_eq!(f.router.sessions_of("dev")[0].spec.workdir, copy);
    commit(&copy, "part-a.txt");

    // A message to the run reaches its agents.
    let sent = f
        .engine
        .tools()
        .call(
            &caller(&id, "lead-1"),
            ToolRequest::SendMessage {
                to: child.to_string(),
                text: "Keep it short.".into(),
                needs_reply: false,
                reply_to: None,
                wait_seconds: None,
                reply_within: None,
            },
        )
        .await
        .unwrap();
    assert!(matches!(sent, ToolResponse::MessageSent { recipients, .. } if recipients.len() == 1));

    f.engine
        .answer_permission(&child, &asked, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    assert_eq!(f.replay(&child).lifecycle, ExecutionStatus::Succeeded);

    let woken = f.router.sessions_of("lead")[0].prompts[1].clone();
    let branch = git(&copy, &["branch", "--show-current"]);
    assert!(woken.contains("part-a"), "{woken}");
    assert!(woken.contains(branch.trim()), "{woken}");
    assert!(!woken.contains("NOT committed"), "{woken}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn runs_are_checked_found_again_and_stopped() {
    let (f, host) = fixture();
    f.router.script("lead", ASKS);
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let mut children = f.engine.subscribe();
    let handle = start(&f, &host);
    let id = handle.id().clone();
    permission(&mut rx, &id).await;
    let tools = f.engine.tools();
    let lead = caller(&id, "lead-1");
    let main = f.worktree(&id);

    // What is not committed would be missing.
    std::fs::write(main.join("draft.txt"), "draft").unwrap();
    assert_eq!(
        code(tools.call(&lead, run("a")).await),
        ToolErrorCode::Refused
    );
    std::fs::remove_file(main.join("draft.txt")).unwrap();
    commit(&main, "base.txt");
    for bad in ["", "a b", "../x"] {
        assert_eq!(
            code(tools.call(&lead, run(bad)).await),
            ToolErrorCode::InvalidInput
        );
    }
    let mut missing = run("a");
    if let ToolRequest::StartRun { inputs, .. } = &mut missing {
        inputs.push("plan.md".into());
    }
    assert_eq!(
        code(tools.call(&lead, missing).await),
        ToolErrorCode::InvalidInput
    );
    assert!(host.started.lock().unwrap().is_empty());

    // It starts from the last commit of the supervisor.
    let ToolResponse::RunStarted {
        run: first,
        existing: false,
        ..
    } = tools.call(&lead, run("a")).await.unwrap()
    else {
        panic!("a new run");
    };
    let child = ExecutionId::from(first.as_str());
    assert!(f.worktree(&child).join("base.txt").is_file());
    permission(&mut children, &child).await;

    // The same key gives the same run; the agents of a run that lead nobody start none.
    let again = tools.call(&lead, run("a")).await.unwrap();
    assert!(matches!(again, ToolResponse::RunStarted { run, existing: true, .. } if run == first));
    assert_eq!(
        code(tools.call(&caller(&child, "dev-1"), run("b")).await),
        ToolErrorCode::Forbidden
    );
    let read = ToolRequest::ReadResult {
        agent: first.clone(),
    };
    assert!(matches!(
        tools.call(&lead, read.clone()).await.unwrap(),
        ToolResponse::AgentResult {
            status: AgentStatus::Running,
            result: None
        }
    ));
    // The step cannot end before the run.
    assert_eq!(
        code(
            tools
                .call(&lead, ToolRequest::CompleteStep { summary: None })
                .await
        ),
        ToolErrorCode::Refused
    );

    let stopped = tools
        .call(
            &lead,
            ToolRequest::StopAgent {
                agent: first.clone(),
            },
        )
        .await
        .unwrap();
    assert!(matches!(stopped, ToolResponse::Stopped { agents } if agents == [first]));
    assert_eq!(
        ended(&f, &child).await.lifecycle,
        ExecutionStatus::Cancelled
    );
    assert!(matches!(
        tools.call(&lead, read).await.unwrap(),
        ToolResponse::AgentResult {
            status: AgentStatus::Failed,
            result: Some(_)
        }
    ));

    // The end of the supervisor is the end of its runs.
    tools.call(&lead, run("b")).await.unwrap();
    let second = host.started.lock().unwrap()[1].1.clone();
    permission(&mut children, &second).await;
    f.engine.cancel(&id).await.unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Cancelled);
    assert_eq!(
        ended(&f, &second).await.lifecycle,
        ExecutionStatus::Cancelled
    );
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_request_between_two_runs_is_answered_or_told_as_lost() {
    let (f, host) = fixture();
    f.router.script("lead", ASKS);
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let mut children = f.engine.subscribe();
    let handle = start(&f, &host);
    let id = handle.id().clone();
    permission(&mut rx, &id).await;
    let tools = f.engine.tools();
    let lead = caller(&id, "lead-1");
    tools.call(&lead, run("a")).await.unwrap();
    let child = host.started.lock().unwrap()[0].1.clone();
    permission(&mut children, &child).await;
    let dev = caller(&child, "dev-1");
    let read = || async {
        match tools.call(&lead, ToolRequest::ReadMessages).await.unwrap() {
            ToolResponse::Messages { messages } => messages,
            other => panic!("{other:?}"),
        }
    };

    let ask = message(child.as_str(), "Which port?", true, None);
    tools.call(&lead, ask).await.unwrap();
    let asked = f.replay(&child).mail[0].mail.clone();
    assert_eq!(asked.from, format!("lead-1 of {id}"));
    // The answer goes to the exact author, named by its address or by its run.
    let wrong = message("dev-9 of elsewhere", "8080", false, Some(&asked.id));
    assert_eq!(
        code(tools.call(&dev, wrong).await),
        ToolErrorCode::InvalidInput
    );
    for to in [asked.from.as_str(), id.as_str()] {
        let answer = message(to, "8080", false, Some(&asked.id));
        tools.call(&dev, answer).await.unwrap();
        let got = read().await;
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].mail.text, "8080");
        assert_eq!(got[0].mail.reply_to.as_ref(), Some(&asked.id));
    }
    assert_eq!(
        f.replay(&child).mail[0].outcome,
        Some(honeypot_core::MailOutcome::Answered)
    );

    // The other run stops with a request unread.
    let ask = message(child.as_str(), "And the host?", true, None);
    tools.call(&lead, ask).await.unwrap();
    f.engine.cancel(&child).await.unwrap();
    let told = read().await;
    assert_eq!(told.len(), 1);
    assert!(
        told[0]
            .mail
            .text
            .contains("without having received your message: \"And the host?\""),
        "{}",
        told[0].mail.text
    );
    assert_eq!(f.replay(&child).requests_to("dev-1").lost, 1);
    f.engine.cancel(&id).await.unwrap();
    finish(handle).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_was_interrupted_finds_what_became_of_its_request() {
    let (f, _) = fixture();
    f.router.script("dev", ASKS);
    let mut rx = f.engine.subscribe();
    let task = TaskSpec::new("Whole task");
    let folder = f.task_folder(&task);
    let mut handles = Vec::new();
    for _ in 0..2 {
        let request = StartRequest {
            folder: folder.clone(),
            task: task.clone(),
            resolved: f.resolve("part"),
            mode: WorkspaceMode::Worktree,
            repos: None,
            start_from: Vec::new(),
            commits: Default::default(),
        };
        let handle = f.engine.start(request).unwrap();
        permission(&mut rx, handle.id()).await;
        handles.push(handle);
    }
    let (id, other) = (handles[0].id().clone(), handles[1].id().clone());
    let ask = message(other.as_str(), "Which port?", true, None);
    let dev = caller(&id, "dev-1");
    f.engine.tools().call(&dev, ask).await.unwrap();
    let asked = f.replay(&other).mail[0].mail.id.clone();

    // The service stops; then only the other run goes on, and is cancelled.
    f.engine.shut_down().await;
    drop(handles);
    let mut harnesses = honeypot_engine::HarnessRegistry::new();
    harnesses.register_bridged(honeypot_core::HarnessKind::Fake, Arc::new(f.router.clone()));
    let config = honeypot_engine::EngineConfig::new(f.layout.clone(), harnesses);
    let engine = Engine::new(config);
    engine.recover_interrupted(&folder).unwrap();
    let part = engine
        .resume_interrupted(&f.project(), &other, &folder, task)
        .unwrap();
    engine.cancel(&other).await.unwrap();
    assert_finished(&finish(part).await, ExecutionStatus::Cancelled);

    let state = f.replay(&id);
    assert_eq!(state.lifecycle, ExecutionStatus::Interrupted);
    let left = state.mail.last().unwrap();
    assert_eq!((left.mail.to.as_str(), left.outcome), ("dev-1", None));
    assert_eq!(left.mail.reply_to.as_ref(), Some(&asked));
    assert!(left.mail.text.contains("without having received"));
    engine.shut_down().await;
}
