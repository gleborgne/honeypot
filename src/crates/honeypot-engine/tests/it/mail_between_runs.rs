//! What an agent hears of its requests to another run of its task, when that run ends.

use std::sync::Arc;

use crate::common::*;
use honeypot_core::{ExecutionId, ExecutionStatus, HarnessKind};
use honeypot_engine::tools::{AgentId, AgentMail, ToolResponse};
use honeypot_engine::{
    Caller, Engine, EngineConfig, ExecutionHandle, HarnessRegistry, StartRequest, TaskSpec,
    ToolRequest, WorkspaceMode,
};
use honeypot_store::TaskLayout;

const PART: &str = "
name: part
steps:
  - id: first
    type: agent
    agent: early
  - id: work
    type: agent
    agent: dev
";

/// Ends at once. The human writes to it later: it works until it is stopped.
const EARLY: &str = "
turns:
  - events: [{ type: message, text: Done. }]
resumed:
  - events: [{ type: message, text: Again. }]
    hang: true
";

const ASKS: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
"#;

/// Two runs of one task, each with `early-1` over and `dev-2` at work.
struct Pair {
    f: Fixture,
    task: TaskSpec,
    folder: TaskLayout,
    handles: Vec<ExecutionHandle>,
}

impl Pair {
    async fn new() -> Self {
        let f = Fixture::no_repos(&[("early", ""), ("dev", "")], &[("part", PART)], None);
        f.router.script("early", EARLY);
        f.router.script("dev", ASKS);
        let task = TaskSpec::new("Whole task");
        let folder = f.task_folder(&task);
        let mut handles = Vec::new();
        for _ in 0..2 {
            let handle = f
                .engine
                .start(StartRequest {
                    folder: folder.clone(),
                    task: task.clone(),
                    resolved: f.resolve("part"),
                    mode: WorkspaceMode::Worktree,
                    repos: None,
                    start_from: Vec::new(),
                    commits: Default::default(),
                })
                .unwrap();
            let asks = async {
                while handle.state().pending.is_empty() {
                    tokio::time::sleep(std::time::Duration::from_millis(10)).await;
                }
            };
            tokio::time::timeout(TIMEOUT, asks).await.unwrap();
            handles.push(handle);
        }
        Self {
            f,
            task,
            folder,
            handles,
        }
    }

    fn ids(&self) -> (ExecutionId, ExecutionId) {
        (self.handles[0].id().clone(), self.handles[1].id().clone())
    }

    /// `dev-2` of the first run asks `dev-2` of the other one, which reads it or not.
    async fn ask(&self, reply_within: Option<u32>, read: bool) -> String {
        let (id, other) = self.ids();
        let request = ToolRequest::SendMessage {
            to: format!("dev-2 of {other}"),
            text: "Which port?".into(),
            needs_reply: true,
            reply_to: None,
            wait_seconds: None,
            reply_within,
        };
        let tools = self.f.engine.tools();
        tools.call(&dev(&id), request).await.unwrap();
        if read {
            assert_eq!(self.read(&other).await.len(), 1);
        }
        self.f.replay(&other).mail[0].mail.id.clone()
    }

    async fn read(&self, run: &ExecutionId) -> Vec<AgentMail> {
        let tools = self.f.engine.tools();
        match tools.call(&dev(run), ToolRequest::ReadMessages).await {
            Ok(ToolResponse::Messages { messages }) => messages,
            other => panic!("{other:?}"),
        }
    }
}

fn dev(run: &ExecutionId) -> Caller {
    Caller {
        execution: run.clone(),
        agent: AgentId::from("dev-2"),
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_ends_before_the_deadline_tells_that_no_answer_will_come() {
    let pair = Pair::new().await;
    let (id, other) = pair.ids();
    let asked = pair.ask(Some(600), true).await;
    pair.f.engine.cancel(&other).await.unwrap();
    let told = pair.read(&id).await;
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(
        told[0].mail.text.contains("ended without an answer"),
        "{told:?}"
    );
    assert_eq!(told[0].mail.reply_to.as_ref(), Some(&asked));
    pair.f.engine.cancel(&id).await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupted_run_open_for_a_talk_keeps_what_it_has_to_hear() {
    let mut pair = Pair::new().await;
    let (id, other) = pair.ids();
    let asked = pair.ask(None, false).await;
    pair.f.engine.shut_down().await;
    pair.handles.clear();
    let mut harnesses = HarnessRegistry::new();
    harnesses.register_bridged(HarnessKind::Fake, Arc::new(pair.f.router.clone()));
    let engine = Engine::new(EngineConfig::new(pair.f.layout.clone(), harnesses));
    engine.recover_interrupted(&pair.folder).unwrap();

    // The human writes to the agent that had finished: the run is in memory, its steps stand.
    let (project, folder, task) = (pair.f.project(), &pair.folder, &pair.task);
    engine
        .continue_agent(
            &project,
            &id,
            folder,
            task.clone(),
            "early-1",
            "Hi".into(),
            false,
        )
        .await
        .unwrap();
    let part = engine
        .resume_interrupted(&project, &other, folder, task.clone())
        .unwrap();
    engine.cancel(&other).await.unwrap();
    assert_finished(&finish(part).await, ExecutionStatus::Cancelled);

    let state = pair.f.replay(&id);
    let left = state.mail.last().expect("the notice");
    assert_eq!((left.mail.to.as_str(), left.outcome), ("dev-2", None));
    assert_eq!(left.mail.reply_to.as_ref(), Some(&asked));
    engine.shut_down().await;
}
