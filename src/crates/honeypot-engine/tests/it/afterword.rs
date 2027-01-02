//! Writing to an agent that has finished: it takes its conversation up again.

use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::{AgentLane, TranscriptItem, lanes, transcript};
use honeypot_core::{
    AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionStatus, HumanAnswer, SettingsChange,
    StepState,
};
use honeypot_engine::messages::SentMessage;
use honeypot_engine::{EngineError, Left, TaskSpec, WorkspaceMode, at_rest};

const SOLO: &str = "
name: solo
steps:
  - id: work
    type: agent
    agent: dev
";

const GATED: &str = "
name: gated
steps:
  - id: work
    type: agent
    agent: dev
  - id: ok
    type: human_gate
    kind: question
";

const TEAM: &str = "
name: team
steps:
  - id: build
    type: supervised
    supervisor: lead
    allowed_agents: [dev]
    max_agents: 2
";

const AGENT: &str = "dev-1";

/// Says "First." and ends; says "Again." each time it is resumed.
const ANSWERS: &str = "
turns:
  - events: [{ type: message, text: First. }]
resumed:
  - events: [{ type: message, text: Again. }]
";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_settings_of_a_finished_agent_are_known_and_changed() {
    let f = Fixture::no_repos(
        &[("dev", "model: small\neffort: low")],
        &[("solo", SOLO)],
        None,
    );
    f.router.script("dev", ANSWERS);
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let run = Run { f, id };
    run.quiet().await;
    let rest = || at_rest(&run.f.journal(&run.id))[AGENT].clone();
    let before = rest();
    assert_eq!(before.model.as_deref(), Some("small"));
    assert_eq!(before.effort.as_deref(), Some("low"));

    let change = |model: &str| {
        run.f.engine.change_settings_at_rest(
            &run.id,
            &run.f.folder_of(&run.id),
            AGENT,
            &SettingsChange {
                model: Some(model.into()),
                ..SettingsChange::default()
            },
        )
    };
    assert!(matches!(
        change("--dangerous"),
        Err(EngineError::InvalidSetting(_))
    ));
    change("large").unwrap();
    let folder = run.f.folder_of(&run.id);
    let name = |name| run.f.engine.rename_agent(&run.id, &folder, AGENT, name);
    assert_eq!(name(" Front  door ").unwrap(), "Front door");
    assert!(matches!(name(" "), Err(EngineError::InvalidSetting(_))));
    let after = rest();
    assert_eq!(after.model.as_deref(), Some("large"));
    assert_eq!(after.effort.as_deref(), Some("low"));
    assert_eq!(
        run.f.engine.state(&run.id).map(|s| s.status()),
        None,
        "nothing starts"
    );

    run.write("Go on.").await;
    run.said(AGENT, "Again.", 1).await;
    run.quiet().await;
    let sessions = run.f.router.sessions_of("dev");
    assert_eq!(sessions[1].spec.model.as_deref(), Some("large"));
    let lanes = honeypot_core::projection::lanes(&run.f.journal(&run.id));
    let label = lanes.iter().find(|lane| lane.id == AGENT);
    let label = label.and_then(|lane| lane.label.as_deref());
    assert_eq!(
        label,
        Some("Front door"),
        "it keeps its name when it goes on"
    );
}

/// Resumed, it works until it is stopped.
const HANGS_AFTER: &str = "
turns:
  - events: [{ type: message, text: First. }]
resumed:
  - events: [{ type: message, text: Again. }]
    hang: true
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

struct Run {
    f: Fixture,
    id: ExecutionId,
}

impl Run {
    /// `solo`, over, with `dev` playing `script`.
    async fn over(script: &str, mode: WorkspaceMode) -> Self {
        let f = if mode == WorkspaceMode::Worktree {
            Fixture::new(&[("dev", "")], &[("solo", SOLO)], None)
        } else {
            Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], None)
        };
        f.router.script("dev", script);
        let handle = f.start("solo", mode);
        let id = handle.id().clone();
        assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
        Self { f, id }
    }

    async fn write_to(&self, agent: &str, text: &str) -> Result<SentMessage, EngineError> {
        self.f
            .engine
            .continue_agent(
                &self.f.project(),
                &self.id,
                &self.f.folder_of(&self.id),
                TaskSpec::new("Add a greeting"),
                agent,
                text.into(),
                false,
            )
            .await
    }

    async fn write(&self, text: &str) -> SentMessage {
        self.write_to(AGENT, text).await.unwrap()
    }

    /// Nobody works any more, and the run left the memory.
    async fn quiet(&self) {
        until("the end of the talk", || {
            self.f.engine.open_executions().is_empty().then_some(())
        })
        .await;
    }

    async fn said(&self, agent: &str, text: &str, times: usize) {
        let deadline = std::time::Instant::now() + TIMEOUT;
        while self.said_count(agent, text) < times {
            assert!(
                std::time::Instant::now() < deadline,
                "{agent} never said {text}: {:#?}",
                self.f.journal(&self.id)
            );
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn said_count(&self, agent: &str, text: &str) -> usize {
        self.items(agent)
            .iter()
            .filter(|i| matches!(i, TranscriptItem::AgentMessage { text: t, .. } if t == text))
            .count()
    }

    fn items(&self, agent: &str) -> Vec<TranscriptItem> {
        transcript(&self.f.journal(&self.id), agent)
            .into_iter()
            .map(|e| e.item)
            .collect()
    }

    fn lane(&self, agent: &str) -> AgentLane {
        lanes(&self.f.journal(&self.id))
            .into_iter()
            .find(|l| l.id == agent)
            .unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_can_report_a_new_plan() {
    let run = Run::over(
        "
turns:
  - events:
      - { type: tool_call, id: p1, name: report_progress, input: { current: 1, steps: [Read files, Check results] } }
resumed:
  - events:
      - { type: tool_call, id: p2, name: report_progress, input: { current: 1, steps: [Fix the report] } }
      - { type: message, text: Changed the plan. }
    hang: true
",
        WorkspaceMode::CurrentBranch,
    )
    .await;
    run.quiet().await;
    run.write("Fix the report.").await;
    run.said(AGENT, "Changed the plan.", 1).await;

    let journal = run.f.journal(&run.id);
    assert!(journal.iter().any(|e| matches!(
        &e.event,
        ExecutionEvent::AgentProgress { progress, .. }
            if progress.step.as_deref() == Some("Fix the report")
    )));
    assert_eq!(
        run.lane(AGENT).progress.unwrap().step.as_deref(),
        Some("Fix the report")
    );
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.quiet().await;
    let stopped = run.lane(AGENT).progress.unwrap();
    assert!(!stopped.finished);
    assert_eq!(
        stopped.steps[0].status,
        honeypot_core::PlanStatus::InProgress
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_follow_up_leaves_its_plan_open() {
    let run = Run::over(
        "
turns:
  - events: [{ type: message, text: First. }]
resumed:
  - events:
      - { type: tool_call, id: p, name: report_progress, input: { current: 1, steps: [Fix the report] } }
      - { type: error, message: Build broke. }
",
        WorkspaceMode::CurrentBranch,
    )
    .await;
    run.quiet().await;
    run.write("Fix the report.").await;
    run.quiet().await;
    let failed = run.lane(AGENT).progress.unwrap();
    assert!(!failed.finished);
    assert_eq!(
        failed.steps[0].status,
        honeypot_core::PlanStatus::InProgress
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_answers_in_the_same_conversation() {
    let run = Run::over(ANSWERS, WorkspaceMode::Worktree).await;
    let before = run.f.replay(&run.id);

    run.write("Why this way?").await;
    run.said(AGENT, "Again.", 1).await;
    run.quiet().await;
    run.write("And the tests?").await;
    run.said(AGENT, "Again.", 2).await;
    run.quiet().await;

    let sessions = run.f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 3);
    for (session, said) in sessions[1..]
        .iter()
        .zip(["Why this way?", "And the tests?"])
    {
        assert!(session.spec.resume.is_some());
        assert_eq!(session.spec.workdir, sessions[0].spec.workdir);
        assert_eq!(session.prompts, [said]);
    }
    // Neither the agent nor its run changed state.
    assert_eq!(run.lane(AGENT).status, AgentRunStatus::Succeeded);
    let after = run.f.replay(&run.id);
    assert_eq!(after.lifecycle, ExecutionStatus::Succeeded);
    assert_eq!(after.steps, before.steps);
    assert_eq!(lanes(&run.f.journal(&run.id)).len(), 1, "the same agent");
    assert!(before.resumed_at.is_none() && after.resumed_at.is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_during_the_answer_reaches_the_same_talk() {
    let run = Run::over(HANGS_AFTER, WorkspaceMode::Worktree).await;
    run.write("One.").await;
    run.said(AGENT, "Again.", 1).await;
    assert!(run.f.engine.live_executions().is_empty(), "no step runs");
    assert_eq!(
        run.f.engine.open_executions(),
        std::slice::from_ref(&run.id)
    );
    run.write("Two.").await;
    assert_eq!(run.f.router.sessions_of("dev").len(), 2, "one talk");

    // The human stops everything: the agent has finished again, the run is untouched.
    run.f.engine.cancel(&run.id).await.unwrap();
    run.quiet().await;
    assert_eq!(run.lane(AGENT).status, AgentRunStatus::Succeeded);
    assert_eq!(
        run.f.replay(&run.id).lifecycle,
        ExecutionStatus::Succeeded,
        "not cancelled"
    );
    // And it can be written to again.
    run.write("Three.").await;
    run.said(AGENT, "Again.", 2).await;
    run.f.engine.cancel(&run.id).await.unwrap();
    run.quiet().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_whose_session_is_lost_is_told_what_it_did() {
    let run = Run::over(
        "
turns:
  - events: [{ type: message, text: First. }]
lost_sessions: true
",
        WorkspaceMode::Worktree,
    )
    .await;
    run.write("Why this way?").await;
    run.said(AGENT, "First.", 2).await;
    run.quiet().await;
    let sessions = run.f.router.sessions_of("dev");
    let last = sessions.last().unwrap();
    assert!(last.spec.resume.is_none());
    let said = last.prompts.join("\n");
    assert!(said.contains("Your work is over"), "{said}");
    assert!(said.contains("Why this way?"), "{said}");
    assert!(said.contains("First."), "{said}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_answers_while_a_later_step_waits() {
    let f = Fixture::no_repos(&[("dev", "")], &[("gated", GATED)], None);
    f.router.script("dev", HANGS_AFTER);
    let mut rx = f.engine.subscribe();
    let handle = f.start("gated", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let (request, _, _) = next_human(&mut rx, &id).await;
    let run = Run { f, id };

    run.write("Why this way?").await;
    run.said(AGENT, "Again.", 1).await;
    assert_eq!(
        run.f.engine.live_executions(),
        std::slice::from_ref(&run.id)
    );
    // The run ends; the agent goes on with the human.
    run.f
        .engine
        .answer_human(
            &run.id,
            &request,
            HumanAnswer::Reply {
                text: "Yes.".into(),
            },
        )
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    assert!(run.f.engine.live_executions().is_empty());
    assert_eq!(
        run.f.engine.open_executions(),
        std::slice::from_ref(&run.id)
    );
    run.write("Still there?").await;
    run.f.engine.cancel(&run.id).await.unwrap();
    run.quiet().await;
    let state = run.f.replay(&run.id);
    assert_eq!(state.lifecycle, ExecutionStatus::Succeeded);
    assert!(
        state
            .steps
            .values()
            .all(|s| s.state == StepState::Succeeded)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_sub_agent_and_its_supervisor_answer_too() {
    let f = Fixture::no_repos(&[("lead", ""), ("dev", "")], &[("team", TEAM)], None);
    f.router.script(
        "lead",
        r#"
turns:
  - events:
      - { type: tool_call, id: s1, name: spawn_agent, input: { agent: dev, prompt: "part A" } }
      - { type: tool_call, id: w1, name: wait_agent, input: {} }
      - { type: tool_call, id: c1, name: complete_step, input: {} }
resumed:
  - events:
      - { type: tool_call, id: s2, name: spawn_agent, input: { agent: dev, prompt: "part B" } }
      - { type: tool_call, id: w2, name: wait_agent, input: {} }
      - { type: message, text: Again. }
"#,
    );
    f.router.script("dev", ANSWERS);
    let handle = f.start("team", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let run = Run { f, id };
    let agents = lanes(&run.f.journal(&run.id));
    let sub = agents.iter().find(|l| l.parent.is_some()).unwrap();
    let lead = agents.iter().find(|l| l.parent.is_none()).unwrap();

    run.write_to(&sub.id, "Why this way?").await.unwrap();
    run.said(&sub.id, "Again.", 1).await;
    run.quiet().await;
    let devs = run.f.router.sessions_of("dev");
    assert!(devs[1].spec.resume.is_some());
    assert_eq!(devs[1].env["HONEYPOT_ROLE"], "sub_agent");

    // The supervisor may still create agents.
    run.write_to(&lead.id, "Do part B.").await.unwrap();
    run.said(&lead.id, "Again.", 1).await;
    run.quiet().await;
    let after = lanes(&run.f.journal(&run.id));
    assert_eq!(after.len(), 3, "{after:?}");
    assert!(
        after.iter().all(|l| l.status == AgentRunStatus::Succeeded),
        "{:#?}",
        run.f.journal(&run.id)
    );
    let devs = run.f.router.sessions_of("dev");
    assert!(devs[2].prompts[0].contains("part B"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_answer_is_said_and_leaves_the_agent_as_it_was() {
    let run = Run::over(
        "
turns:
  - events: [{ type: message, text: First. }]
resumed:
  - events: [{ type: message, text: Again. }, { type: error, message: Broken. }]
",
        WorkspaceMode::Worktree,
    )
    .await;
    run.write("Why?").await;
    run.quiet().await;
    assert_eq!(run.lane(AGENT).status, AgentRunStatus::Succeeded);
    let errors = run
        .items(AGENT)
        .iter()
        .filter(|i| matches!(i, TranscriptItem::Error { .. }))
        .count();
    assert_eq!(errors, 1, "{:?}", run.items(AGENT));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_cannot_be_continued_is_refused() {
    let run = Run::over(ANSWERS, WorkspaceMode::Worktree).await;
    assert!(matches!(
        run.write_to("ghost-1", "Hello").await,
        Err(EngineError::UnknownAgent(_))
    ));
    assert!(matches!(
        run.write_to(AGENT, "  ").await,
        Err(EngineError::EmptyMessage)
    ));
    run.quiet().await;
    // Neither its folder nor the repository to create it from.
    let cwd = run.f.router.sessions_of("dev")[0].spec.workdir.clone();
    std::fs::remove_dir_all(cwd).unwrap();
    std::fs::remove_dir_all(run.f.repo.join(".git")).unwrap();
    let before = run.f.journal(&run.id).len();
    assert!(matches!(
        run.write_to(AGENT, "Hello").await,
        Err(EngineError::WorkspaceGone)
    ));
    run.quiet().await;
    assert_eq!(run.f.journal(&run.id).len(), before, "nothing is journaled");
}

/// Closing a task removes the worktree, and the branch too once it is merged.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_folder_that_is_gone_is_created_again() {
    let run = Run::over(ANSWERS, WorkspaceMode::Worktree).await;
    let cwd = run.f.router.sessions_of("dev")[0].spec.workdir.clone();
    std::fs::write(cwd.join("feature.txt"), "work").unwrap();
    git(&cwd, &["add", "-A"]);
    git(&cwd, &["commit", "-q", "-m", "feature"]);
    let branch = git(&cwd, &["symbolic-ref", "--short", "HEAD"]);
    let branch = branch.trim();

    std::fs::remove_dir_all(&cwd).unwrap();
    run.write("With the branch.").await;
    run.quiet().await;
    assert!(cwd.join("feature.txt").is_file(), "the work of the branch");

    let repo = run.f.repo.clone();
    git(&repo, &["merge", "-q", branch]);
    std::fs::remove_dir_all(&cwd).unwrap();
    git(&repo, &["worktree", "prune"]);
    git(&repo, &["branch", "-D", branch]);
    run.write("Without the branch.").await;
    run.quiet().await;
    assert!(cwd.join("feature.txt").is_file(), "the merged work");
    let again = git(&cwd, &["symbolic-ref", "--short", "HEAD"]);
    assert_eq!(again.trim(), branch);
    let sessions = run.f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 3);
    assert!(sessions.iter().all(|s| s.spec.workdir == cwd));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_service_that_stops_ends_the_talk() {
    let run = Run::over(HANGS_AFTER, WorkspaceMode::Worktree).await;
    run.write("One.").await;
    run.said(AGENT, "Again.", 1).await;
    run.f.engine.shut_down().await;
    assert_eq!(run.f.replay(&run.id).lifecycle, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupted_run_reads_the_message_when_it_is_resumed() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script(
        "dev",
        "
turns:
  - { events: [{ type: message, text: First. }], hang: true }
resumed:
  - events: [{ type: message, text: Again. }]
  - events: [{ type: message, text: Again. }]
",
    );
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let run = Run { f, id };
    run.said(AGENT, "First.", 1).await;
    run.f.engine.shut_down().await;
    drop(handle);

    let engine = run.f.engine_again();
    let folder = run.f.folder_of(&run.id);
    engine.recover_interrupted(&folder).unwrap();
    let left = engine
        .leave_message(&run.id, &folder, AGENT, &"And the docs.".into(), None)
        .unwrap();
    assert!(matches!(left, Left::ForResume(_)), "{left:?}");
    let handle = engine
        .resume_interrupted(
            &run.f.project(),
            &run.id,
            &folder,
            TaskSpec::new("Add a greeting"),
        )
        .unwrap();
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let sessions = run.f.router.sessions_of("dev");
    let said = sessions[1..]
        .iter()
        .flat_map(|s| s.prompts.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(said.matches("And the docs.").count(), 1, "{said}");
    let events = run.f.journal(&run.id);
    let written = events
        .iter()
        .filter(|e| matches!(e.event, ExecutionEvent::HumanMessage { .. }))
        .count();
    assert_eq!(written, 1);
}

/// On one thread: the agents of the run are not registered again when the human takes the
/// message back.
#[tokio::test]
async fn a_message_taken_back_while_the_run_comes_back_is_never_read() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script(
        "dev",
        "
turns:
  - { events: [{ type: message, text: First. }], hang: true }
resumed:
  - events: [{ type: message, text: Again. }]
  - events: [{ type: message, text: Again. }]
",
    );
    let handle = f.start("solo", WorkspaceMode::Worktree);
    let id = handle.id().clone();
    let run = Run { f, id };
    run.said(AGENT, "First.", 1).await;
    run.f.engine.shut_down().await;
    drop(handle);

    let engine = &run.f.engine_again();
    let folder = run.f.folder_of(&run.id);
    engine.recover_interrupted(&folder).unwrap();
    let mut ids = Vec::new();
    for text in ["Take me back.", "Keep me."] {
        match engine.leave_message(&run.id, &folder, AGENT, &text.into(), None) {
            Ok(Left::ForResume(sent)) => ids.push(sent.id),
            other => panic!("{other:?}"),
        }
    }
    let handle = engine
        .resume_interrupted(
            &run.f.project(),
            &run.id,
            &folder,
            TaskSpec::new("Add a greeting"),
        )
        .unwrap();
    assert!(engine.agents(&run.id).is_empty());
    let take_back = || engine.take_back_message(&run.id, &folder, AGENT, &ids[0]);
    assert!(take_back().unwrap());
    assert!(!take_back().unwrap());
    assert_finished(&finish(handle).await, ExecutionStatus::Succeeded);
    let sessions = run.f.router.sessions_of("dev");
    let said = sessions[1..]
        .iter()
        .flat_map(|s| s.prompts.clone())
        .collect::<Vec<_>>()
        .join("\n");
    assert_eq!(said.matches("Keep me.").count(), 1, "{said}");
    assert!(!said.contains("Take me back."), "{said}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_waits_for_a_slot_gets_its_messages_when_it_starts() {
    let f = Fixture::no_repos(&[("dev", "")], &[("solo", SOLO)], Some(1));
    f.router.script(
        "dev",
        "turns: [{ events: [{ type: message, text: First. }], hang: true }]",
    );
    f.router.script("dev", ANSWERS);
    let first = f.start("solo", WorkspaceMode::Worktree);
    until("the first session", || {
        (f.router.sessions_of("dev").len() == 1).then_some(())
    })
    .await;
    let second = f.start("solo", WorkspaceMode::Worktree);
    let id = second.id().clone();
    until("the agent in the queue", || {
        (!f.engine.agents(&id).is_empty()).then_some(())
    })
    .await;
    let run = Run { f, id };
    run.write("Mind the tests.").await;
    assert_eq!(run.f.router.sessions_of("dev").len(), 1, "still queued");

    run.f.engine.cancel(first.id()).await.unwrap();
    assert_finished(&finish(second).await, ExecutionStatus::Succeeded);
    let sessions = run.f.router.sessions_of("dev");
    let prompts = sessions[1].prompts.join(" ");
    assert!(prompts.contains("Mind the tests."), "{prompts}");
}

/// Proposes an answer after each turn.
const PROPOSES: &str = "
turns:
  - events: [{ type: message, text: First. }]
    suggestion: Push it.
resumed:
  - events: [{ type: message, text: Again. }]
    suggestion: Close the task.
";

fn proposed(f: &Fixture, id: &ExecutionId) -> Option<String> {
    honeypot_core::projection::reply_suggestion(&f.journal(id), AGENT)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finished_agent_proposes_what_to_answer() {
    let run = Run::over(PROPOSES, WorkspaceMode::Worktree).await;
    let is = |text: &'static str| {
        let run = &run;
        move || proposed(&run.f, &run.id).filter(|t| t == text)
    };
    until("the first suggestion", is("Push it.")).await;
    run.quiet().await;
    run.write("Do it.").await;
    until("the second suggestion", is("Close the task.")).await;
    let state = run.f.replay(&run.id);
    assert_eq!(state.lifecycle, ExecutionStatus::Succeeded);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_with_a_step_after_it_proposes_nothing() {
    let f = Fixture::no_repos(&[("dev", "")], &[("gated", GATED)], None);
    f.router.script("dev", PROPOSES);
    let mut rx = f.engine.subscribe();
    let handle = f.start("gated", WorkspaceMode::CurrentBranch);
    next_human(&mut rx, handle.id()).await;
    assert!(!f.router.sessions_of("dev")[0].spec.suggests);
    assert_eq!(proposed(&f, handle.id()), None);
}
