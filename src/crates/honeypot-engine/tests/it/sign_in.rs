//! Agents whose harness is signed out: they wait for the sign-in, then go on with the message
//! that had no answer. And the other states of an agent that a restart must keep.

use std::sync::Arc;
use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::{TranscriptItem, agent_settings, lanes, transcript};
use honeypot_core::{
    AccessMode, AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus,
    HarnessKind, SettingsChange,
};
use honeypot_engine::{
    Engine, EngineConfig, EngineError, HarnessRegistry, TaskSpec, WorkspaceMode,
};

const SOLO: &str = "
name: solo
steps:
  - id: work
    type: agent
    agent: dev
";

const AGENT: &str = "dev-1";

/// Signed out at the first message; the session works once it is resumed.
const SIGNED_OUT: &str = "
turns:
  - events: [{ type: signed_out, message: Please sign in }]
resumed:
  - events: [{ type: message, text: Done. }]
";

async fn until<T>(what: &str, mut probe: impl FnMut() -> Option<T>) -> T {
    let deadline = std::time::Instant::now() + TIMEOUT;
    loop {
        if let Some(found) = probe() {
            return found;
        }
        assert!(std::time::Instant::now() < deadline, "never: {what}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Until `agents` wait for the sign-in.
async fn parked(engine: &Engine, agents: usize) {
    until("agents waiting for the sign-in", || {
        engine
            .signed_out(HarnessKind::Fake)
            .filter(|s| s.agents == agents)
    })
    .await;
}

fn status(f: &Fixture, id: &ExecutionId) -> AgentRunStatus {
    lanes(&f.journal(id))[0].status
}

fn fixture(script: &str) -> Fixture {
    let f = Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", script);
    f
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_agent_goes_on_after_the_sign_in_with_its_message() {
    let f = fixture(SIGNED_OUT);
    let handles: Vec<_> = (0..3)
        .map(|_| f.start("solo", WorkspaceMode::Worktree))
        .collect();
    let ids: Vec<ExecutionId> = handles.iter().map(|h| h.id().clone()).collect();
    parked(&f.engine, 3).await;
    for id in &ids {
        assert_eq!(status(&f, id), AgentRunStatus::WaitingSignIn);
        assert!(f.engine.agent_session(id, AGENT).unwrap().signed_out);
    }
    // What the human writes meanwhile waits too.
    f.engine
        .send_message(&ids[0], AGENT, "And the docs.".into(), false)
        .unwrap();

    f.engine.signed_in(HarnessKind::Fake);
    for handle in handles {
        assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    }
    assert_eq!(f.engine.signed_out(HarnessKind::Fake), None);
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 6, "one session each, resumed once");
    for id in &ids {
        let of: Vec<_> = sessions
            .iter()
            .filter(|s| s.env[honeypot_engine::ENV_EXECUTION] == id.as_str())
            .collect();
        assert_eq!(of.len(), 2);
        assert!(of[1].spec.resume.is_some());
        assert_eq!(of[1].prompts.len(), 1);
        let first = &of[0].prompts[0];
        if *id == ids[0] {
            assert_eq!(of[1].prompts[0], format!("{first}\n\nAnd the docs."));
        } else {
            assert_eq!(&of[1].prompts[0], first);
        }
        let items: Vec<_> = transcript(&f.journal(id), AGENT)
            .into_iter()
            .map(|e| e.item)
            .collect();
        assert!(items.contains(&TranscriptItem::SignedOut));
        assert!(
            !items
                .iter()
                .any(|i| matches!(i, TranscriptItem::Error { .. }))
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sign_in_for_nothing_parks_the_agent_again() {
    let f = fixture("turns:\n  - events: [{ type: signed_out, message: no }]\n");
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    parked(&f.engine, 1).await;
    f.engine.signed_in(HarnessKind::Fake);
    until("a second session", || {
        (f.router.sessions_of("dev").len() == 2).then_some(())
    })
    .await;
    parked(&f.engine, 1).await;
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions[0].prompts, sessions[1].prompts);
    f.engine.cancel(&id).await.unwrap();
    drop(handle);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_execution_can_be_paused_and_cancelled() {
    let f = fixture(SIGNED_OUT);
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    parked(&f.engine, 1).await;
    f.engine.pause(&id).unwrap();
    assert_eq!(handle.state().status(), ExecutionStatus::Paused);
    f.engine.signed_in(HarnessKind::Fake);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(f.router.sessions_of("dev").len(), 1, "paused: no session");
    f.engine.resume(&id).unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);

    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    // The second script of the agent is the same: signed out again.
    parked(&f.engine, 1).await;
    f.engine.cancel(&id).await.unwrap();
    assert_eq!(f.replay(&id).status(), ExecutionStatus::Cancelled);
    until("the agent left", || {
        f.engine
            .signed_out(HarnessKind::Fake)
            .is_none()
            .then_some(())
    })
    .await;
    drop(handle);
}

// ---------------------------------------------------------------------------
// Restarts
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_that_stops_leaves_its_executions_unfinished() {
    let f = fixture("turns: [{ events: [{ type: message, text: Working. }], hang: true }]");
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    until("the agent works", || {
        f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::AgentMessage { .. }))
            .then_some(())
    })
    .await;
    f.engine.shut_down().await;
    let before = f.journal(&id).len();
    assert_eq!(f.replay(&id).status(), ExecutionStatus::Running);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(f.journal(&id).len(), before, "nothing goes on");
    drop(handle);
}

/// A service that can be cut: its engine runs in its own runtime.
struct Service {
    runtime: tokio::runtime::Runtime,
    engine: Engine,
}

impl Service {
    fn new(f: &Fixture) -> Self {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .unwrap();
        let _in = runtime.enter();
        let mut harnesses = HarnessRegistry::new();
        harnesses.register_bridged(HarnessKind::Fake, Arc::new(f.router.clone()));
        let engine = Engine::new(EngineConfig::new(f.layout.clone(), harnesses));
        drop(_in);
        Self { runtime, engine }
    }

    fn cut(self) {
        self.runtime.shutdown_background();
        // The tasks end at their next poll at the latest.
        std::thread::sleep(Duration::from_millis(100));
    }

    /// Goes on with an execution an earlier service left.
    async fn resume(&self, f: &Fixture, task: &TaskSpec, id: &ExecutionId) -> ExecutionState {
        let (engine, folder) = (self.engine.clone(), f.task_folder(task));
        let (project, task, id) = (f.project(), task.clone(), id.clone());
        self.runtime
            .spawn(async move {
                engine.recover_interrupted(&folder).unwrap();
                let handle = engine
                    .resume_interrupted(&project, &id, &folder, task)
                    .unwrap();
                finish(handle).await
            })
            .await
            .unwrap()
    }
}

/// Starts `solo` in `service`; returns its task and its id.
async fn start(f: &Fixture, service: &Service) -> (TaskSpec, ExecutionId) {
    let task = TaskSpec::new("Add a greeting");
    let request = honeypot_engine::StartRequest {
        folder: f.task_folder(&task),
        task: task.clone(),
        resolved: f.resolve("solo"),
        mode: WorkspaceMode::Worktree,
        repos: None,
        start_from: Vec::new(),
        commits: Default::default(),
    };
    let engine = service.engine.clone();
    let id = service
        .runtime
        .spawn(async move { engine.start(request).unwrap().id().clone() })
        .await
        .unwrap();
    (task, id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_agent_survives_a_restart() {
    // One turn for what had no answer, then one for what the human wrote meanwhile.
    let second = "  - events: [{ type: message, text: Docs. }]\n";
    let f = fixture(&format!("{SIGNED_OUT}{second}"));
    let service = Service::new(&f);
    let (task, id) = start(&f, &service).await;
    parked(&service.engine, 1).await;
    service
        .engine
        .send_message(&id, AGENT, "And the docs.".into(), false)
        .unwrap();
    service.cut();

    let service = Service::new(&f);
    let state = service.resume(&f, &task, &id).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 2);
    assert!(sessions[1].spec.resume.is_some());
    let said = sessions[1].prompts.join("\n");
    let first = sessions[0].prompts[0].trim_end();
    assert_eq!(said.matches(first).count(), 1, "{said}");
    assert_eq!(said.matches("And the docs.").count(), 1, "{said}");
    service.cut();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_agent_and_its_settings_survive_a_restart() {
    let f = fixture(
        "
turns:
  - { events: [{ type: message, text: Working. }], hang: true }
resumed:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: npm test } }
      - { type: message, text: Done. }
",
    );
    let service = Service::new(&f);
    let (task, id) = start(&f, &service).await;
    until("the agent works", || {
        service.engine.agent_session(&id, AGENT).filter(|s| s.busy)
    })
    .await;
    let settings = service
        .engine
        .change_settings(
            &id,
            AGENT,
            &SettingsChange {
                mode: Some(AccessMode::Full),
                model: Some("large".into()),
                effort: None,
            },
        )
        .unwrap();
    until("the first message", || {
        f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::AgentMessage { .. }))
            .then_some(())
    })
    .await;
    let held = service
        .engine
        .send_message(&id, AGENT, "Later.".into(), true)
        .unwrap();
    service.engine.stop_turn(&id, AGENT).unwrap();
    until("the stop", || {
        (status(&f, &id) == AgentRunStatus::WaitingMessage).then_some(())
    })
    .await;
    service.cut();

    let service = Service::new(&f);
    let (engine, wanted) = (service.engine.clone(), id.clone());
    let human = tokio::spawn(async move {
        let live = until("the agent is back", || {
            engine
                .agent_session(&wanted, AGENT)
                .filter(|s| !s.busy && !s.signed_out)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        // It still waits, and so does the message.
        assert_eq!(live.settings.mode, AccessMode::Full);
        engine
            .edit_message(&wanted, AGENT, &held.id, "Now.".into())
            .unwrap();
        engine.send_message_now(&wanted, AGENT, &held.id).unwrap();
        assert!(matches!(
            engine.edit_message(&wanted, "dev-9", &held.id, "x".into()),
            Err(EngineError::UnknownAgent(_))
        ));
    });
    let state = service.resume(&f, &task, &id).await;
    human.await.unwrap();
    assert_finished(&state, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 2, "no session until the user wrote");
    assert_eq!(sessions[1].prompts, ["Now."]);
    assert_eq!(sessions[1].spec.model.as_deref(), Some("large"));
    let journal = f.journal(&id);
    assert_eq!(agent_settings(&journal, AGENT), settings);
    assert!(
        !journal
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::PermissionRequested { .. })),
        "full access still holds"
    );
    service.cut();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_a_lost_session_should_have_read_goes_to_the_next_one() {
    // A message written during the turn waits for its end: the service stops before.
    let f = fixture(
        "
turns:
  - { events: [{ type: message, text: Working. }], hang: true }
queue_mid_turn: true
",
    );
    f.router.script(
        "dev",
        "{ turns: [{ events: [{ type: message, text: Done. }] }], lost_sessions: true }",
    );
    let service = Service::new(&f);
    let (task, id) = start(&f, &service).await;
    until("the first message", || {
        f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::AgentMessage { .. }))
            .then_some(())
    })
    .await;
    service
        .engine
        .send_message(&id, AGENT, "And the docs.".into(), false)
        .unwrap();
    service.cut();

    let service = Service::new(&f);
    let state = service.resume(&f, &task, &id).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    let sessions = f.router.sessions_of("dev");
    let last = sessions.last().unwrap();
    assert!(last.spec.resume.is_none());
    let said = last.prompts.join("\n");
    assert_eq!(said.matches("And the docs.").count(), 1, "{said}");
    service.cut();
}
