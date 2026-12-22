//! Workstream tools (§8) with the fake harness and a fake host: what the engine checks
//! (role, one level only, inputs, workstream-only tools) and how `wait_task` waits.

#![allow(clippy::unwrap_used)]

mod common;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use common::*;
use honeypot_core::{
    ExecutionStatus, HumanAnswer, ProjectId, RequestId, StateFamily, TaskId, TaskParent,
    WorkstreamEnd, WorkstreamStart,
};
use honeypot_engine::WorkspaceMode;
use honeypot_engine::tools::{AgentId, ToolErrorCode};
use honeypot_engine::workstreams::{
    ChildRef, DelegateAction, DelegateOutcome, DelegateRequest, ParentRef, WorkstreamHost,
    WorkstreamSummary,
};
use honeypot_engine::{Caller, StartRequest, TaskSpec, ToolError, ToolRequest, ToolResponse};
use tokio::sync::watch;

const TEAM: &str = r#"
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [dev]
"#;

/// The supervisor holds its step open on a question, then completes it.
const LEAD_HOLDS: &str = r#"
turns:
  - events:
      - { type: tool_call, id: a1, name: ask_human, input: { question: "hold" } }
      - { type: tool_call, id: c1, name: complete_step, input: {} }
"#;

#[derive(Default)]
struct FakeHost {
    delegated: Mutex<Vec<DelegateRequest>>,
    notes: Mutex<Vec<(ChildRef, String)>>,
    summaries: Mutex<Vec<WorkstreamSummary>>,
    changes: Mutex<Option<watch::Sender<u64>>>,
}

impl FakeHost {
    fn new() -> Arc<Self> {
        let host = Self::default();
        let (tx, _) = watch::channel(0);
        *host.changes.lock().unwrap() = Some(tx);
        Arc::new(host)
    }

    fn finish_all(&self) {
        for s in self.summaries.lock().unwrap().iter_mut() {
            s.end = Some(WorkstreamEnd::Done);
            s.family = StateFamily::Done;
            s.status = Some(ExecutionStatus::Succeeded);
        }
        self.changes
            .lock()
            .unwrap()
            .as_ref()
            .unwrap()
            .send_modify(|n| *n += 1);
    }
}

fn summary(request: &DelegateRequest) -> WorkstreamSummary {
    WorkstreamSummary {
        project: request.project.clone(),
        task: TaskId::from(format!("ws-{}", request.key)),
        key: Some(request.key.clone()),
        title: request.title.clone(),
        start: request.start,
        available: true,
        family: StateFamily::Runs,
        status: Some(ExecutionStatus::Running),
        execution: None,
        end: None,
        closed: false,
        launch_pending: false,
        steps_done: 0,
        steps_total: 2,
        current_step: Some("build".into()),
        last_activity: None,
        pending_decisions: 0,
        pull_requests: vec![],
        consumes_parent_branch: false,
        summary_path: None,
        outputs: vec![],
        last_progress: None,
        questions: vec![],
    }
}

#[async_trait]
impl WorkstreamHost for FakeHost {
    async fn delegate(&self, request: DelegateRequest) -> Result<DelegateOutcome, ToolError> {
        let s = summary(&request);
        let outcome = DelegateOutcome {
            action: DelegateAction::Created,
            project: request.project.clone(),
            task: s.task.clone(),
            execution: None,
            pending_approval: true,
            start: request.start,
        };
        self.summaries.lock().unwrap().push(s);
        self.delegated.lock().unwrap().push(request);
        Ok(outcome)
    }

    async fn status(
        &self,
        _parent: &ParentRef,
        target: Option<&str>,
    ) -> Result<Vec<WorkstreamSummary>, ToolError> {
        Ok(self
            .summaries
            .lock()
            .unwrap()
            .iter()
            .filter(|s| target.is_none_or(|t| s.key.as_deref() == Some(t)))
            .cloned()
            .collect())
    }

    fn changes(&self) -> watch::Receiver<u64> {
        self.changes.lock().unwrap().as_ref().unwrap().subscribe()
    }

    async fn message(&self, _: &ParentRef, _: &str, _: &str) -> Result<(), ToolError> {
        Ok(())
    }

    async fn report_progress(&self, child: &ChildRef, note: &str) -> Result<(), ToolError> {
        self.notes
            .lock()
            .unwrap()
            .push((child.clone(), note.to_owned()));
        Ok(())
    }

    async fn answer_question(
        &self,
        _: &ParentRef,
        _: &RequestId,
        _: &str,
    ) -> Result<(), ToolError> {
        Ok(())
    }

    async fn escalate_question(
        &self,
        _: &ParentRef,
        _: &RequestId,
        _: Option<&str>,
    ) -> Result<(), ToolError> {
        Ok(())
    }
}

fn delegate(key: &str, start: WorkstreamStart, inputs: Vec<String>) -> ToolRequest {
    ToolRequest::DelegateTask {
        project: "site".into(),
        key: key.into(),
        title: format!("Website part {key}"),
        description: "Use the new API.".into(),
        success_criteria: vec![],
        orchestration: None,
        start,
        inputs,
        relaunch: false,
    }
}

fn lead(execution: &honeypot_core::ExecutionId) -> Caller {
    Caller {
        execution: execution.clone(),
        agent: AgentId::from("lead-1"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn delegate_task_checks_the_caller_and_hands_over_to_the_host() {
    let f = Fixture::new(&[("lead", ""), ("dev", "")], &[("team", TEAM)], None);
    f.router.script("lead", LEAD_HOLDS);
    let mut rx = f.engine.subscribe();
    let handle = f.start("team", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let tools = f.engine.tools();

    // No host yet: refused.
    let err = tools
        .call(&lead(&id), delegate("site", WorkstreamStart::Now, vec![]))
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::Refused);

    let host = FakeHost::new();
    f.engine.set_workstream_host(host.clone());
    // Bad key, unknown input.
    let err = tools
        .call(&lead(&id), delegate("a b", WorkstreamStart::Now, vec![]))
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::InvalidInput);
    let err = tools
        .call(
            &lead(&id),
            delegate("site", WorkstreamStart::Now, vec!["api.md".into()]),
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::InvalidInput);
    // `task.md` exists, but is the engine's own.
    std::fs::write(f.artifacts_dir(&id).join("api.md"), "GET /v2/greeting").unwrap();
    let response = tools
        .call(
            &lead(&id),
            delegate("site", WorkstreamStart::Now, vec!["api.md".into()]),
        )
        .await
        .unwrap();
    assert!(matches!(
        response,
        ToolResponse::Delegated(DelegateOutcome {
            action: DelegateAction::Created,
            pending_approval: true,
            ..
        })
    ));
    {
        let delegated = host.delegated.lock().unwrap();
        let d = &delegated[0];
        assert_eq!(d.parent.execution, id);
        assert_eq!(d.parent.agent, "lead");
        assert_eq!(d.parent.project, f.project());
        assert_eq!(d.parent_title, "Add a greeting");
        assert_eq!(d.parent_repos.len(), 1);
        assert_eq!(d.inputs[0].name, "api.md");
        assert!(d.inputs[0].path.is_file());
    }

    // Workstream-only tools are refused to a task that is not a workstream.
    for request in [
        ToolRequest::ReportProgress {
            note: "half done".into(),
        },
        ToolRequest::AskParent {
            question: "Which route?".into(),
        },
    ] {
        let err = tools.call(&lead(&id), request).await.unwrap_err();
        assert_eq!(err.code, ToolErrorCode::Refused, "{err}");
    }

    // task_status is non-blocking.
    let status = tools
        .call(&lead(&id), ToolRequest::TaskStatus { task: None })
        .await
        .unwrap();
    assert!(matches!(
        status,
        ToolResponse::Workstreams { all_final: false, ref workstreams } if workstreams.len() == 1
    ));

    // complete_step stays allowed while the workstream runs.
    f.engine
        .answer_human(&id, &request, HumanAnswer::Reply { text: "go".into() })
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn wait_task_returns_on_final_states_and_refuses_follow_ups() {
    let f = Fixture::new(&[("lead", ""), ("dev", "")], &[("team", TEAM)], None);
    f.router.script("lead", LEAD_HOLDS);
    let host = FakeHost::new();
    f.engine.set_workstream_host(host.clone());
    let mut rx = f.engine.subscribe();
    let handle = f.start("team", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let tools = f.engine.tools();
    tools
        .call(&lead(&id), delegate("site", WorkstreamStart::Now, vec![]))
        .await
        .unwrap();
    tools
        .call(
            &lead(&id),
            delegate("docs", WorkstreamStart::AfterParent, vec![]),
        )
        .await
        .unwrap();

    // Waiting on a follow-up would never end.
    let err = tools
        .call(
            &lead(&id),
            ToolRequest::WaitTask {
                tasks: vec!["docs".into()],
                timeout_seconds: None,
            },
        )
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::Refused);

    // Timeout: the current state, not final.
    let response = tools
        .call(
            &lead(&id),
            ToolRequest::WaitTask {
                tasks: vec![],
                timeout_seconds: Some(1),
            },
        )
        .await
        .unwrap();
    assert!(matches!(
        response,
        ToolResponse::Workstreams {
            all_final: false,
            ..
        }
    ));

    // Every `now` workstream ends: wait_task returns them (the follow-up is not waited).
    let finisher = Arc::clone(&host);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(200)).await;
        finisher.finish_all();
    });
    let response = tokio::time::timeout(
        TIMEOUT,
        tools.call(
            &lead(&id),
            ToolRequest::WaitTask {
                tasks: vec![],
                timeout_seconds: None,
            },
        ),
    )
    .await
    .unwrap()
    .unwrap();
    match response {
        ToolResponse::Workstreams {
            all_final,
            workstreams,
        } => {
            assert!(all_final);
            assert_eq!(workstreams.len(), 1);
            assert_eq!(workstreams[0].end, Some(WorkstreamEnd::Done));
        }
        other => panic!("unexpected {other:?}"),
    }

    f.engine
        .answer_human(&id, &request, HumanAnswer::Reply { text: "go".into() })
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_workstream_cannot_delegate_but_reports_progress() {
    let f = Fixture::new(&[("lead", ""), ("dev", "")], &[("team", TEAM)], None);
    f.router.script("lead", LEAD_HOLDS);
    let host = FakeHost::new();
    f.engine.set_workstream_host(host.clone());
    let mut rx = f.engine.subscribe();
    let mut task = TaskSpec::new("Website");
    task.parent = Some(TaskParent::manual(
        ProjectId::from("api"),
        TaskId::from("mother"),
    ));
    task.context = Some("Parent task: Add the v2 API (project api).".into());
    let handle = f
        .engine
        .start(StartRequest {
            folder: f.task_folder(&task),
            task,
            resolved: f.resolve("team"),
            mode: WorkspaceMode::CurrentBranch,
            repos: None,
        })
        .unwrap();
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let tools = f.engine.tools();

    // One level only.
    let err = tools
        .call(&lead(&id), delegate("deeper", WorkstreamStart::Now, vec![]))
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::Refused);
    let err = tools
        .call(&lead(&id), ToolRequest::TaskStatus { task: None })
        .await
        .unwrap_err();
    assert_eq!(err.code, ToolErrorCode::Refused);

    tools
        .call(
            &lead(&id),
            ToolRequest::ReportProgress {
                note: "pages drafted".into(),
            },
        )
        .await
        .unwrap();
    let notes = host.notes.lock().unwrap().clone();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].0.execution, id);
    assert_eq!(notes[0].0.agent, "lead");
    assert_eq!(notes[0].1, "pages drafted");

    // The generated context is in task.md.
    let task_md = std::fs::read_to_string(f.artifacts_dir(&id).join("task.md")).unwrap();
    assert!(task_md.contains("## Context"), "{task_md}");
    assert!(task_md.contains("project api"), "{task_md}");

    f.engine
        .answer_human(&id, &request, HumanAnswer::Reply { text: "go".into() })
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
}
