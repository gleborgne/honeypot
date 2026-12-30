//! What the human does with a running agent besides writing to it: stop its turn, change what
//! waits, change its settings. And what its context holds.

use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::{TranscriptItem, agent_context, agent_settings, lanes, transcript};
use honeypot_core::{
    AccessMode, AgentRunStatus, ContextUse, ExecutionEvent, ExecutionId, ExecutionStatus,
    MessageDelivery, PermissionDecision, SessionSettings, SettingsChange,
};
use honeypot_engine::{EngineError, EngineEvent, ExecutionHandle, WorkspaceMode};
use tokio::sync::broadcast;

const SOLO: &str = "
name: solo
steps:
  - id: work
    type: agent
    agent: dev
";

const AGENT: &str = "dev-1";

/// A first turn that goes on until it is stopped, then two short ones.
const HANGS: &str = "
turns:
  - events: [{ type: message, text: Working. }]
    hang: true
  - events: [{ type: message, text: Second. }]
  - events: [{ type: message, text: Third. }]
";

struct Run {
    f: Fixture,
    rx: broadcast::Receiver<EngineEvent>,
    handle: ExecutionHandle,
    id: ExecutionId,
}

impl Run {
    fn new(script: &str) -> Self {
        Self::of("", script)
    }

    fn of(agent: &str, script: &str) -> Self {
        let agents = [("dev", agent), ("spare", "harness: codex")];
        let f = Fixture::no_repos(&agents, &[("solo", SOLO)], None);
        f.router.script("dev", script);
        f.router.script(
            "spare",
            "turns: [{ events: [{ type: message, text: Done. }] }]",
        );
        let rx = f.engine.subscribe();
        let handle = f.start("solo", WorkspaceMode::CurrentBranch);
        let id = handle.id().clone();
        Self { f, rx, handle, id }
    }

    /// Until the agent said `text`.
    async fn said(&mut self, text: &str) {
        next_journal(&mut self.rx, &self.id, |e| match e {
            ExecutionEvent::AgentMessage { text: t, .. } if t == text => Some(()),
            _ => None,
        })
        .await;
    }

    async fn stopped(&mut self) -> Vec<String> {
        next_journal(&mut self.rx, &self.id, |e| match e {
            ExecutionEvent::AgentTurnStopped { waiting, .. } => Some(waiting.clone()),
            _ => None,
        })
        .await
    }

    fn send(&self, text: &str, hold: bool) -> honeypot_engine::messages::SentMessage {
        self.f
            .engine
            .send_message(&self.id, AGENT, text.into(), hold)
            .unwrap()
    }

    fn change(&self, change: SettingsChange) -> SessionSettings {
        self.f
            .engine
            .change_settings(&self.id, AGENT, &change)
            .unwrap()
    }

    fn items(&self) -> Vec<TranscriptItem> {
        transcript(&self.f.journal(&self.id), AGENT)
            .into_iter()
            .map(|e| e.item)
            .collect()
    }

    /// The prompts after the first one.
    fn prompts(&self) -> Vec<String> {
        let sessions = self.f.router.sessions_of("dev");
        let all = sessions.iter().flat_map(|s| s.prompts.clone());
        all.skip(1).collect()
    }

    async fn succeeds(self) -> Fixture {
        let state = finish(self.handle).await;
        assert_finished(&state, ExecutionStatus::Succeeded);
        self.f
    }
}

fn mode(mode: AccessMode) -> SettingsChange {
    SettingsChange {
        mode: Some(mode),
        ..SettingsChange::default()
    }
}

fn model(model: &str) -> SettingsChange {
    SettingsChange {
        model: Some(model.into()),
        ..SettingsChange::default()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_a_turn_keeps_the_session_and_what_waits() {
    let mut run = Run::new(HANGS);
    run.said("Working.").await;
    let held = run.send("Later.", true);
    assert_eq!(held.delivery, MessageDelivery::NextTurn);

    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    assert!(run.stopped().await.is_empty());
    let engine = run.f.engine.clone();
    assert!(!engine.agent_session(&run.id, AGENT).unwrap().busy);
    // Nothing to stop any more, and the held message does not wake the agent up.
    assert!(matches!(
        engine.stop_turn(&run.id, AGENT),
        Err(EngineError::NoTurn(_))
    ));
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(run.prompts().is_empty());
    assert_eq!(
        lanes(&run.f.journal(&run.id))[0].status,
        AgentRunStatus::WaitingMessage
    );

    run.send("Go on.", false);
    run.said("Second.").await;
    let id = run.id.clone();
    let f = run.succeeds().await;
    let session = f.router.sessions_of("dev");
    assert_eq!(session.len(), 1, "the same process");
    assert_eq!(session[0].prompts[1..], ["Go on.", "Later."]);
    let items: Vec<TranscriptItem> = transcript(&f.journal(&id), AGENT)
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert!(items.contains(&TranscriptItem::TurnStopped));
    assert!(
        !items
            .iter()
            .any(|i| matches!(i, TranscriptItem::Error { .. })),
        "a stop is not an error: {items:?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_a_turn_withdraws_the_permission_it_waits_for() {
    let mut run = Run::new(
        "
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: npm test } }
  - events: [{ type: message, text: Second. }]
",
    );
    let request = next_journal(&mut run.rx, &run.id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.stopped().await;
    assert!(
        run.f
            .engine
            .answer_permission(&run.id, &request, PermissionDecision::AllowOnce)
            .is_err()
    );
    assert!(run.f.replay(&run.id).pending.is_empty());
    run.send("Do something else.", false);
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_the_stopped_turn_did_not_read_waits_again() {
    let mut run = Run::new(
        "
turns:
  - { events: [{ type: message, text: Working. }], hang: true }
  - { events: [{ type: message, text: Heard. }], hang: true, unread: 1 }
  - { events: [{ type: message, text: Third. }] }
",
    );
    run.said("Working.").await;
    let sent = run.send("One more thing.", false);
    assert_eq!(sent.delivery, MessageDelivery::Immediate);
    run.said("Heard.").await;
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    assert_eq!(run.stopped().await, std::slice::from_ref(&sent.id));
    assert!(run.items().iter().any(
        |i| matches!(i, TranscriptItem::HumanMessage { id, delivered: false, .. } if *id == sent.id)
    ));
    // It can be changed again, then sent.
    let engine = run.f.engine.clone();
    engine
        .edit_message(&run.id, AGENT, &sent.id, "Another thing.".into())
        .unwrap();
    engine.send_message_now(&run.id, AGENT, &sent.id).unwrap();
    run.said("Third.").await;
    assert_eq!(run.prompts(), ["One more thing.", "Another thing."]);
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waiting_messages_are_edited_removed_and_sent_now() {
    let mut run = Run::new(HANGS);
    run.said("Working.").await;
    let [a, b, c] = ["a", "b", "c"].map(|text| run.send(text, true).id);
    let engine = run.f.engine.clone();
    engine
        .edit_message(&run.id, AGENT, &a, "a, better".into())
        .unwrap();
    assert!(matches!(
        engine.edit_message(&run.id, AGENT, &a, " ".into()),
        Err(EngineError::EmptyMessage)
    ));
    engine.remove_message(&run.id, AGENT, &b).unwrap();
    engine.send_message_now(&run.id, AGENT, &c).unwrap();

    run.said("Second.").await;
    run.said("Third.").await;
    // "c" stopped the turn and went alone; "a" waited for the end of the next one.
    assert_eq!(run.prompts(), ["c", "a, better"]);
    for refused in [
        engine.edit_message(&run.id, AGENT, &c, "x".into()),
        engine.remove_message(&run.id, AGENT, &c),
        engine.send_message_now(&run.id, AGENT, &c),
    ] {
        assert!(
            matches!(
                refused,
                Err(EngineError::MessageDelivered(_)
                    | EngineError::AgentNotRunning(_)
                    | EngineError::UnknownExecution(_))
            ),
            "{refused:?}"
        );
    }
    let texts: Vec<(String, bool)> = run
        .items()
        .into_iter()
        .filter_map(|i| match i {
            TranscriptItem::HumanMessage {
                text, delivered, ..
            } => Some((text, delivered)),
            _ => None,
        })
        .collect();
    // In the order the agent read them.
    assert_eq!(texts, [("c".into(), true), ("a, better".into(), true)]);
    run.succeeds().await;
}

/// Edits race with the delivery: each message is read once, as the last accepted edit says.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_edit_is_either_read_or_refused() {
    let mut run = Run::new(
        "
queue_mid_turn: true
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: npm test } }
  - events: [{ type: message, text: Second. }]
",
    );
    let request = next_journal(&mut run.rx, &run.id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    let message = run.send("v0", false).id;
    let engine = run.f.engine.clone();
    let id = run.id.clone();
    let editor = tokio::task::spawn_blocking(move || {
        let mut last = "v0".to_owned();
        for n in 1..2_000 {
            let text = format!("v{n}");
            match engine.edit_message(&id, AGENT, &message, text.clone()) {
                Ok(()) => last = text,
                Err(_) => break,
            }
        }
        last
    });
    run.f
        .engine
        .answer_permission(&run.id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let last = editor.await.unwrap();
    run.said("Second.").await;
    assert_eq!(run.prompts(), [last]);
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_model_applies_to_the_running_session() {
    let mut run = Run::of("model: small\neffort: low", HANGS);
    run.said("Working.").await;
    let settings = run.change(model("large"));
    assert_eq!(settings.model.as_deref(), Some("large"));
    let live = run.f.engine.agent_session(&run.id, AGENT).unwrap();
    assert_eq!(live.model.as_deref(), Some("large"));
    assert_eq!(live.effort.as_deref(), Some("low"));
    assert!(live.controls.model && live.controls.stop_turn);
    assert!(matches!(
        run.f
            .engine
            .change_settings(&run.id, AGENT, &model("--dangerous")),
        Err(EngineError::InvalidSetting(_))
    ));
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.stopped().await;
    run.send("Go on.", false);
    let id = run.id.clone();
    let f = run.succeeds().await;
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].configured.len(), 1);
    assert_eq!(sessions[0].configured[0].model.as_deref(), Some("large"));
    assert_eq!(agent_settings(&f.journal(&id), AGENT), settings);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_with_fixed_settings_is_resumed_with_the_new_ones() {
    let script = format!(
        "{HANGS}\nfixed_settings: true\nresumed:\n  - events: [{{ type: message, text: Resumed. }}]\n"
    );
    let mut run = Run::of("model: small", &script);
    run.said("Working.").await;
    run.change(model("large"));
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.stopped().await;
    run.send("Go on.", false);
    run.said("Resumed.").await;
    let f = run.succeeds().await;
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 2);
    assert!(sessions[1].spec.resume.is_some());
    assert_eq!(sessions[1].spec.model.as_deref(), Some("large"));
    assert_eq!(sessions[1].prompts, ["Go on."]);
}

const EDIT_THEN_PUSH: &str = "
turns:
  - events: [{ type: message, text: Working. }]
    hang: true
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: npm test } }
      - { type: permission_requested, request_id: p2, tool: Bash, input: { command: git push } }
      - { type: message, text: Done. }
";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_access_asks_nothing_but_keeps_the_denials() {
    let mut run = Run::of("permissions:\n  git_push: deny", EDIT_THEN_PUSH);
    run.said("Working.").await;
    run.change(mode(AccessMode::Full));
    run.send("Test and push.", false);
    // Nobody answers: the tests ran, the push was denied.
    run.said("Permission p2 denied.").await;
    let items = run.items();
    assert!(
        !items
            .iter()
            .any(|i| matches!(i, TranscriptItem::Permission { .. })),
        "{items:?}"
    );
    assert!(items.iter().any(|i| matches!(
        i,
        TranscriptItem::SettingsChanged { settings } if settings.mode == AccessMode::Full
    )));
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn full_access_also_settles_what_was_already_asked() {
    let mut run = Run::of("", EDIT_THEN_PUSH);
    run.said("Working.").await;
    run.send("Test and push.", false);
    next_journal(&mut run.rx, &run.id, |e| {
        matches!(e, ExecutionEvent::PermissionRequested { .. }).then_some(())
    })
    .await;
    run.change(mode(AccessMode::Full));
    // Nobody answers the request that was open.
    run.said("Done.").await;
    run.succeeds().await;
}

const ALLOWS_ALL: &str = "permissions: { edit_files: allow, run_commands: allow, \
                          network: allow, delete_files: allow, git_push: allow }";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_defined_with_full_access_has_it_from_the_start() {
    let mut run = Run::of(ALLOWS_ALL, EDIT_THEN_PUSH);
    run.said("Working.").await;
    assert!(run.f.engine.has_full_access(&run.id, AGENT));
    run.send("Test and push.", false);
    // Nobody answers, and nobody chose a mode: nothing was asked.
    run.said("Done.").await;
    assert!(
        !run.items()
            .iter()
            .any(|i| matches!(i, TranscriptItem::Permission { .. }))
    );
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_mode_does_not_change_what_the_rules_give() {
    let mut run = Run::of("permissions:\n  run_commands: allow", HANGS);
    run.said("Working.").await;
    run.change(mode(AccessMode::Full));
    assert!(!run.f.engine.has_full_access(&run.id, AGENT));
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.stopped().await;
    run.send("Go on.", false);
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn codex_receives_the_chosen_access_mode_while_running() {
    let mut run = Run::of("harness: codex", HANGS);
    run.said("Working.").await;
    assert!(
        run.f
            .engine
            .agent_session(&run.id, AGENT)
            .unwrap()
            .controls
            .access_mode
    );
    run.change(mode(AccessMode::Full));
    tokio::time::timeout(TIMEOUT, async {
        while !run.f.router.sessions_of("dev")[0]
            .codex_access
            .contains(&true)
        {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    run.change(mode(AccessMode::FollowRules));
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    run.stopped().await;
    run.send("Go on.", false);
    let f = run.succeeds().await;
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].spec.codex_full_access, Some(false));
    assert_eq!(sessions[0].codex_access.last(), Some(&false));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ask_every_time_asks_for_what_the_rules_allow() {
    let mut run = Run::of("permissions:\n  run_commands: allow", EDIT_THEN_PUSH);
    run.said("Working.").await;
    run.change(mode(AccessMode::AskAll));
    run.send("Test.", false);
    for _ in 0..2 {
        let request = next_journal(&mut run.rx, &run.id, |e| match e {
            ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
            _ => None,
        })
        .await;
        run.f
            .engine
            .answer_permission(&run.id, &request, PermissionDecision::AllowOnce)
            .unwrap();
    }
    run.succeeds().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_context_and_its_compaction_are_journaled() {
    let mut run = Run::new(
        "
turns:
  - events:
      - { type: message, text: Working. }
      - { type: context_use, tokens: 150000, window: 200000 }
      - { type: compacted, tokens_before: 150000 }
    hang: true
  - events:
      - { type: context_use, tokens: 20000 }
",
    );
    next_journal(&mut run.rx, &run.id, |e| match e {
        ExecutionEvent::ConversationCompacted { .. } => Some(()),
        _ => None,
    })
    .await;
    let context = |run: &Run| run.f.engine.agent_session(&run.id, AGENT).unwrap().context;
    assert_eq!(context(&run).tokens, None, "unknown, not invented");
    assert_eq!(context(&run).window, Some(200_000));
    assert!(run.items().contains(&TranscriptItem::Compacted {
        tokens_before: Some(150_000),
        tokens_after: None,
    }));
    run.send("Go on.", false);
    let id = run.id.clone();
    let f = run.succeeds().await;
    assert_eq!(
        agent_context(&f.journal(&id), AGENT),
        ContextUse {
            tokens: Some(20_000),
            window: Some(200_000),
        }
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn background_commands_are_journaled() {
    let run = Run::new(
        "
turns:
  - events:
      - { type: background_command, id: b1, description: Runs the tests, status: running }
      - { type: message, text: I wait. }
      - { type: background_command, id: b1, status: failed }
",
    );
    let id = run.id.clone();
    let f = run.succeeds().await;
    let commands: Vec<_> = honeypot_core::projection::transcript(&f.journal(&id), AGENT)
        .into_iter()
        .filter_map(|entry| match entry.item {
            TranscriptItem::BackgroundCommand { command, ended_at } => {
                Some((command.description, command.status, ended_at.is_some()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        commands,
        [(
            "Runs the tests".to_owned(),
            honeypot_core::BackgroundStatus::Failed,
            true
        )]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stop_that_ends_the_process_keeps_what_it_did_not_read() {
    let mut run = Run::new(
        "
turns:
  - { events: [{ type: message, text: Working. }], hang: true }
  - { events: [{ type: message, text: Heard. }], hang: true, unread: 1 }
resumed:
  - { events: [{ type: message, text: Third. }] }
no_interrupt: true
",
    );
    run.said("Working.").await;
    let sent = run.send("One more thing.", false);
    run.said("Heard.").await;
    run.f.engine.stop_turn(&run.id, AGENT).unwrap();
    assert_eq!(run.stopped().await, std::slice::from_ref(&sent.id));
    let engine = run.f.engine.clone();
    engine.send_message_now(&run.id, AGENT, &sent.id).unwrap();
    run.said("Third.").await;
    let f = run.succeeds().await;
    let sessions = f.router.sessions_of("dev");
    assert_eq!(sessions.len(), 2);
    assert!(sessions[1].spec.resume.is_some());
    assert_eq!(sessions[1].prompts, ["One more thing."]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_of_a_turn_cut_by_the_quota_goes_to_the_next_session() {
    let mut run = Run::of(
        "fallback: spare",
        "
turns:
  - { events: [{ type: message, text: Working. }], hang: true }
  - { events: [{ type: message, text: Heard. }, { type: quota_exhausted }] }
",
    );
    run.said("Working.").await;
    run.send("One more thing.", false);
    let f = run.succeeds().await;
    let sessions = f.router.sessions_of("spare");
    assert!(sessions[0].prompts[0].contains("One more thing."));
}
