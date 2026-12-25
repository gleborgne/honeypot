//! Process-level tests of the Codex connector, against a fake `codex` executable.

use std::path::PathBuf;
use std::time::Duration;

use honeypot_core::ContextUse;
use honeypot_harness::codex::CodexHarness;
use honeypot_harness::{
    Harness, HarnessEvent, HarnessSession, ImageInput, LiveSettings, MidTurn, PermissionDecision,
    SessionSpec, TokenUsage, UserMessage,
};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_codex");

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        Self { dir }
    }

    fn file(&self) -> PathBuf {
        self.dir.path().join("record.jsonl")
    }

    fn spec(&self) -> SessionSpec {
        let mut spec = SessionSpec {
            workdir: self.dir.path().to_owned(),
            ..SessionSpec::default()
        };
        let file = self.file().to_string_lossy().into_owned();
        spec.env.insert("FAKE_CODEX_RECORD".into(), file);
        spec
    }

    /// The parameters of every request of this method.
    fn asked(&self, method: &str) -> Vec<Value> {
        let record = std::fs::read_to_string(self.file()).expect("record");
        record
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("json"))
            .filter(|message| message["method"] == method)
            .map(|message| message["params"].clone())
            .collect()
    }

    async fn start(&self) -> Box<dyn HarnessSession> {
        let mut session = harness().start(self.spec()).await.expect("start");
        assert_eq!(
            events(session.as_mut()).await,
            [HarnessEvent::SessionStarted {
                session_id: "thread-1".into()
            }]
        );
        session
    }
}

fn harness() -> CodexHarness {
    CodexHarness::with_command(FAKE, vec!["app-server".into()])
}

async fn next(session: &mut dyn HarnessSession) -> Option<HarnessEvent> {
    tokio::time::timeout(Duration::from_secs(10), session.next_event())
        .await
        .expect("timeout")
}

/// Everything until the session waits, without what is typed and the context size.
async fn events(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(event) = next(session).await {
        if !matches!(
            event,
            HarnessEvent::MessageDelta { .. }
                | HarnessEvent::ContextUse { .. }
                | HarnessEvent::Limits { .. }
        ) {
            out.push(event);
        }
    }
    out
}

fn message(text: &str) -> HarnessEvent {
    HarnessEvent::Message { text: text.into() }
}

fn completed(tokens: Option<(u64, u64)>) -> HarnessEvent {
    HarnessEvent::TurnCompleted {
        usage: tokens.map(|(input_tokens, output_tokens)| TokenUsage {
            input_tokens,
            output_tokens,
            cached_input_tokens: None,
        }),
    }
}

#[tokio::test]
async fn a_turn_gives_the_answer_and_its_cost() {
    let env = Env::new();
    let mut session = env.start().await;
    session.send("hello".into()).await.expect("send");
    let mut all = Vec::new();
    while let Some(event) = next(session.as_mut()).await {
        all.push(event);
    }
    assert_eq!(
        all,
        [
            HarnessEvent::MessageDelta {
                text: "hello".into()
            },
            message("hello"),
            HarnessEvent::ContextUse {
                context: ContextUse {
                    tokens: Some(11),
                    window: Some(1000)
                }
            },
            completed(Some((10, 1))),
        ]
    );
    assert_eq!(session.unread(), 0);
    session.stop().await.expect("stop");
    // Its input was closed: it ended by itself.
    let record = std::fs::read_to_string(env.file()).expect("record");
    assert!(record.lines().next().unwrap().contains(r#"["app-server"]"#));
    assert_eq!(record.lines().last(), Some(r#"{"end":true}"#));
}

#[tokio::test]
async fn a_session_is_opened_or_resumed_with_its_settings() {
    let env = Env::new();
    let spec = SessionSpec {
        model: Some("m1".into()),
        effort: Some("low".into()),
        system_prompt: Some("Brief.".into()),
        ..env.spec()
    };
    let mut session = harness().start(spec.clone()).await.expect("start");
    session.stop().await.expect("stop");
    let opened = &env.asked("thread/start")[0];
    assert_eq!(opened["model"], "m1");
    assert_eq!(opened["config"]["model_reasoning_effort"], "low");
    assert_eq!(opened["developerInstructions"], "Mine.\n\nBrief.");
    // How Codex asks stays the choice of the user.
    for key in ["approvalPolicy", "approvalsReviewer", "sandbox"] {
        assert!(opened.get(key).is_none(), "{key}");
    }

    let resumed = SessionSpec {
        resume: Some("thread-1".into()),
        ..spec
    };
    let mut session = harness().start(resumed).await.expect("resume");
    assert_eq!(session.session_id(), Some("thread-1"));
    session.send("hello".into()).await.expect("send");
    // The turns before are not paid twice.
    let last = events(session.as_mut()).await.pop();
    assert_eq!(last, Some(completed(Some((10, 1)))));
    session.stop().await.expect("stop");
    assert_eq!(env.asked("thread/resume")[0]["threadId"], "thread-1");
}

#[tokio::test]
async fn new_settings_and_pictures_go_with_the_next_turn() {
    let env = Env::new();
    let mut session = env.start().await;
    let settings = LiveSettings {
        model: Some("m2".into()),
        effort: Some("high".into()),
    };
    session.configure(settings).await.expect("configure");
    let picture = UserMessage {
        text: "look".into(),
        images: vec![ImageInput {
            media_type: "image/png".into(),
            data: b"png".to_vec(),
        }],
    };
    session.send(picture).await.expect("send");
    events(session.as_mut()).await;
    session.send("again".into()).await.expect("send");
    events(session.as_mut()).await;
    let turns = env.asked("turn/start");
    assert_eq!(
        (&turns[0]["model"], &turns[0]["effort"]),
        (&json!("m2"), &json!("high"))
    );
    assert_eq!(
        turns[0]["input"][1],
        json!({"type": "image", "url": "data:image/png;base64,cG5n"})
    );
    // Codex keeps them for the following turns.
    assert!(turns[1].get("model").is_none());
}

#[tokio::test]
async fn a_command_is_asked_then_answered() {
    let input = json!({"command": "git push", "description": "Publish?"});
    for (decision, written, status) in [
        (PermissionDecision::Allow, "accept", ""),
        (PermissionDecision::Deny, "decline", "declined"),
    ] {
        let env = Env::new();
        let mut session = env.start().await;
        session.send("command".into()).await.expect("send");
        let asked = events(session.as_mut()).await;
        let [
            HarnessEvent::ToolCall { name, .. },
            HarnessEvent::PermissionRequested {
                request_id,
                tool,
                input: seen,
            },
        ] = asked.as_slice()
        else {
            panic!("{asked:?}");
        };
        assert_eq!(
            (name.as_str(), tool.as_str(), seen),
            ("Bash", "Bash", &input)
        );
        session
            .answer_permission(request_id, decision)
            .await
            .expect("answer");
        assert_eq!(
            events(session.as_mut()).await,
            [
                HarnessEvent::ToolResult {
                    id: "c".into(),
                    output: json!(status),
                    is_error: decision == PermissionDecision::Deny,
                },
                message("ok"),
                completed(Some((10, 1))),
            ]
        );
        let record = std::fs::read_to_string(env.file()).expect("record");
        assert!(record.contains(&format!(r#""decision":"{written}""#)));
    }
}

#[tokio::test]
async fn a_patch_applies_only_when_every_file_is_allowed() {
    let env = Env::new();
    let mut session = env.start().await;
    session.send("patch".into()).await.expect("send");
    let mut files = Vec::new();
    for decision in [PermissionDecision::Allow, PermissionDecision::Deny] {
        let asked = events(session.as_mut()).await;
        let Some(HarnessEvent::PermissionRequested {
            request_id, input, ..
        }) = asked.last()
        else {
            panic!("{asked:?}");
        };
        files.push(input["file_path"].clone());
        session
            .answer_permission(request_id, decision)
            .await
            .expect("answer");
    }
    assert_eq!(files, ["a", "b"]);
    let results = events(session.as_mut()).await;
    let refused = |e: &&HarnessEvent| matches!(e, HarnessEvent::ToolResult { is_error: true, .. });
    assert_eq!(results.iter().filter(refused).count(), 2);
}

#[tokio::test]
async fn a_message_joins_the_running_turn() {
    let env = Env::new();
    let mut session = env.start().await;
    assert_eq!(session.mid_turn(), MidTurn::Deliver);
    session.send("wait".into()).await.expect("send");
    // Before Codex named the turn, then after.
    session.send("more".into()).await.expect("send");
    assert_eq!(session.unread(), 2);
    assert_eq!(
        events(session.as_mut()).await,
        [message("noted"), completed(Some((10, 1)))]
    );
    assert_eq!(session.unread(), 0);
    let steered = &env.asked("turn/steer")[0];
    assert_eq!(steered["expectedTurnId"], "turn-1");
    assert_eq!(env.asked("turn/start").len(), 1);
}

#[tokio::test]
async fn a_message_that_came_too_late_starts_the_next_turn() {
    let env = Env::new();
    let mut session = env.start().await;
    session.send("wait".into()).await.expect("send");
    session.send("late".into()).await.expect("send");
    // One end, once everything is answered.
    assert_eq!(
        events(session.as_mut()).await,
        [message("late"), completed(Some((10, 1)))]
    );
    assert_eq!(env.asked("turn/start").len(), 2);
}

#[tokio::test]
async fn a_turn_is_stopped_before_or_after_codex_named_it() {
    let env = Env::new();
    let mut session = env.start().await;
    session.send("wait".into()).await.expect("send");
    session.interrupt().await.expect("interrupt");
    assert_eq!(
        events(session.as_mut()).await,
        [HarnessEvent::TurnStopped { unread: 0 }]
    );
    // While it waits for a permission.
    session.send("command".into()).await.expect("send");
    events(session.as_mut()).await;
    session.interrupt().await.expect("interrupt");
    assert_eq!(
        events(session.as_mut()).await.last(),
        Some(&HarnessEvent::TurnStopped { unread: 0 })
    );
    session.send("hello".into()).await.expect("send");
    // It does not pay for the turns that were stopped.
    assert_eq!(
        events(session.as_mut()).await,
        [message("hello"), completed(Some((10, 1)))]
    );
}

#[tokio::test]
async fn failures_say_what_happened() {
    let env = Env::new();
    let mut session = env.start().await;
    session.send("quota".into()).await.expect("send");
    let resets_at = jiff::Timestamp::from_second(1_900_000_000).ok();
    assert_eq!(
        events(session.as_mut()).await,
        [HarnessEvent::QuotaExhausted { resets_at }]
    );
    session.send("signed out".into()).await.expect("send");
    let message = "Sign in.".to_owned();
    assert_eq!(
        events(session.as_mut()).await,
        [HarnessEvent::SignedOut { message }]
    );
    session.send("die".into()).await.expect("send");
    assert_eq!(
        events(session.as_mut()).await,
        [HarnessEvent::Exited { code: Some(3) }]
    );
    assert!(session.send("hello".into()).await.is_err());
}

#[tokio::test]
async fn commands_become_requests() {
    let env = Env::new();
    let commands = harness().commands(env.spec()).await.expect("commands");
    let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "review", "ask"]);

    let mut session = env.start().await;
    session.send("/compact".into()).await.expect("send");
    assert_eq!(
        events(session.as_mut()).await,
        [
            HarnessEvent::Compacted {
                tokens_before: None,
                tokens_after: None
            },
            completed(None)
        ]
    );
    // The raw text a review types first is not a message.
    session.send("/review".into()).await.expect("send");
    assert_eq!(events(session.as_mut()).await[0], message("fine"));
    session.send("/ask me".into()).await.expect("send");
    assert_eq!(events(session.as_mut()).await[0], message("$ask me"));
    session.send("/unknown".into()).await.expect("send");
    assert_eq!(events(session.as_mut()).await[0], message("/unknown"));
    assert_eq!(
        env.asked("review/start")[0]["target"],
        json!({"type": "uncommittedChanges"})
    );
    assert_eq!(
        env.asked("turn/start")[0]["input"][1],
        json!({"type": "skill", "name": "ask", "path": "/s/ask"})
    );
}

#[tokio::test]
async fn the_limits_are_read_without_a_conversation() {
    let env = Env::new();
    let report = harness().limits(env.spec()).await.expect("limits");
    assert!(report.whole);
    assert_eq!(report.windows[0].used, Some(11));
    assert!(env.asked("thread/start").is_empty());
}
