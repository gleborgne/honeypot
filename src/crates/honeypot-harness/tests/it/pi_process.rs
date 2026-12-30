//! Process-level tests of the Pi connector, against a fake `pi` executable.

use std::path::PathBuf;
use std::time::Duration;

use honeypot_harness::pi::PiHarness;
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, LiveSettings, PermissionDecision,
    SessionSpec, TokenUsage,
};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_pi");

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::create_dir_all(dir.path().join("repo")).expect("repo");
        Self { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn spec(&self) -> SessionSpec {
        let mut spec = SessionSpec {
            workdir: self.path("repo"),
            session_dir: Some(self.path("session")),
            mcp_config: Some(json!({"mcpServers": {"honeypot": {
                "type": "http", "url": "http://127.0.0.1:1/mcp", "headers": {}}}})),
            ..SessionSpec::default()
        };
        let record = self.path("record.jsonl").to_string_lossy().into_owned();
        spec.env.insert("FAKE_PI_RECORD".into(), record);
        spec
    }

    fn record(&self) -> Vec<Value> {
        std::fs::read_to_string(self.path("record.jsonl"))
            .expect("record")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect()
    }

    /// The types of the commands sent after the start, in order.
    fn sent(&self) -> Vec<String> {
        let kinds = self.record().into_iter().skip(1);
        kinds
            .filter_map(|m| m["type"].as_str().map(str::to_owned))
            .filter(|kind| kind != "get_state")
            .collect()
    }
}

fn harness() -> PiHarness {
    PiHarness::with_command(FAKE, Vec::new())
}

async fn start(spec: SessionSpec) -> Box<dyn HarnessSession> {
    let mut session = harness().start(spec).await.expect("start");
    assert!(matches!(
        session.next_event().await,
        Some(HarnessEvent::SessionStarted { .. })
    ));
    session
}

async fn next(session: &mut dyn HarnessSession) -> Option<HarnessEvent> {
    tokio::time::timeout(Duration::from_secs(10), session.next_event())
        .await
        .expect("timeout")
}

async fn drain(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(event) = next(session).await {
        out.push(event);
    }
    out
}

fn says(text: &str) -> HarnessEvent {
    HarnessEvent::Message { text: text.into() }
}

#[tokio::test]
async fn a_turn_from_the_prompt_to_its_usage() {
    let env = Env::new();
    let mut spec = env.spec();
    spec.system_prompt = Some("Be brief.".into());
    spec.model = Some("p/some/model".into());
    spec.effort = Some("high".into());
    let mut session = start(spec).await;
    session.send("hello".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert!(events.contains(&says("ok")), "{events:?}");
    let usage = TokenUsage {
        input_tokens: 15,
        output_tokens: 2,
        cached_input_tokens: Some(5),
    };
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnCompleted { usage: Some(usage) })
    );
    assert!(events.iter().any(|e| matches!(e,
        HarnessEvent::ContextUse { context } if context.tokens == Some(17)
            && context.window == Some(2000))));
    let id = session.session_id().expect("id").to_owned();
    session.stop().await.expect("stop");

    let record = env.record();
    let args = record[0]["args"].to_string();
    assert!(args.contains(&id) && args.contains("honeypot.js"), "{args}");
    assert!(args.contains("--append-system-prompt"), "{args}");
    assert!(record[0]["servers"].as_str().unwrap().contains("honeypot"));
    assert_eq!(record[2]["provider"], "p");
    assert_eq!(record[2]["modelId"], "some/model");
    assert_eq!(record[3]["level"], "high");
    // Nothing is written in the repository.
    assert_eq!(std::fs::read_dir(env.path("repo")).unwrap().count(), 0);
}

#[tokio::test]
async fn pi_never_runs_without_the_extension() {
    for how in ["silent", "broken"] {
        let env = Env::new();
        let mut spec = env.spec();
        spec.env.insert("FAKE_PI_START".into(), how.into());
        let Err(HarnessError::Spawn(why)) = harness().start(spec).await else {
            panic!("{how}: it must not start");
        };
        assert!(
            why.contains("code 3") || why.contains("no such function"),
            "{why}"
        );
    }
}

#[tokio::test]
async fn a_tool_waits_for_the_answer() {
    for (decision, runs) in [
        (PermissionDecision::Allow, true),
        (PermissionDecision::Deny, false),
    ] {
        let env = Env::new();
        let mut session = start(env.spec()).await;
        session.send("tool".into()).await.expect("send");
        let asked = drain(session.as_mut()).await;
        let Some(HarnessEvent::PermissionRequested {
            request_id,
            tool,
            input,
        }) = asked.last()
        else {
            panic!("{asked:?}");
        };
        assert_eq!((tool.as_str(), input), ("Bash", &json!({"command": "ls"})));
        session
            .answer_permission(request_id, decision)
            .await
            .expect("answer");
        assert!(matches!(
            session
                .answer_permission(request_id, PermissionDecision::Allow)
                .await,
            Err(HarnessError::UnknownPermission(_))
        ));
        let events = drain(session.as_mut()).await;
        let ran = events
            .iter()
            .any(|e| matches!(e, HarnessEvent::ToolCall { name, .. } if name == "Bash"));
        assert_eq!(ran, runs, "{events:?}");
        assert!(
            events.iter().any(
                |e| matches!(e, HarnessEvent::ToolResult { is_error, .. } if *is_error != runs)
            )
        );
        assert!(matches!(
            events.last(),
            Some(HarnessEvent::TurnCompleted { .. })
        ));
        session.stop().await.expect("stop");
    }
}

#[tokio::test]
async fn a_message_joins_the_run() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("hang".into()).await.expect("send");
    assert_eq!(
        next(session.as_mut()).await,
        Some(HarnessEvent::MessageDelta { text: "so".into() })
    );
    session.send("more".into()).await.expect("send");
    assert_eq!(session.unread(), 1);
    let events = drain(session.as_mut()).await;
    assert!(events.contains(&says("both")), "{events:?}");
    let ends = events
        .iter()
        .filter(|e| matches!(e, HarnessEvent::TurnCompleted { .. }));
    assert_eq!(ends.count(), 1);
    assert_eq!(session.unread(), 0);
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn a_message_too_late_for_the_run_starts_another() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("late".into()).await.expect("send");
    next(session.as_mut()).await;
    session.send("more".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert!(
        events.contains(&says("so")) && events.contains(&says("ok")),
        "{events:?}"
    );
    let ends = events
        .iter()
        .filter(|e| matches!(e, HarnessEvent::TurnCompleted { .. }));
    assert_eq!(ends.count(), 1);
    session.stop().await.expect("stop");
    assert_eq!(env.sent(), ["prompt", "prompt", "clear_queue", "prompt"]);
}

#[tokio::test]
async fn an_interrupt_stops_the_run_and_the_session_goes_on() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("hang".into()).await.expect("send");
    next(session.as_mut()).await;
    session.interrupt().await.expect("interrupt");
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnStopped { unread: 0 })
    );
    // Pi answers `abort` once the run is over: this is not the end of another turn.
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    assert_eq!(drain(session.as_mut()).await, []);
    // Also while the human is asked.
    session.send("tool".into()).await.expect("send");
    drain(session.as_mut()).await;
    session.interrupt().await.expect("interrupt");
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnStopped { unread: 0 })
    );
    session.send("hello".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert!(events.contains(&says("ok")), "{events:?}");
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn compact_waits_for_the_run_and_holds_what_follows() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("hello".into()).await.expect("send");
    session
        .send("/compact the code".into())
        .await
        .expect("send");
    session.send("again".into()).await.expect("send");
    assert_eq!(session.unread(), 3);
    let events = drain(session.as_mut()).await;
    let compacted = HarnessEvent::Compacted {
        tokens_before: Some(900),
        tokens_after: Some(100),
    };
    assert!(events.contains(&compacted), "{events:?}");
    assert_eq!(events.iter().filter(|e| **e == says("ok")).count(), 2);
    let ends = events
        .iter()
        .filter(|e| matches!(e, HarnessEvent::TurnCompleted { .. }));
    assert_eq!(ends.count(), 1);
    session.stop().await.expect("stop");
    assert_eq!(env.sent(), ["prompt", "compact", "prompt"]);
}

#[tokio::test]
async fn a_failure_ends_the_turn() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("quota".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::QuotaExhausted { resets_at: None })
    );
    // A command of an extension starts no run: the turn ends all the same.
    session.send("/handled".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert_eq!(events, [HarnessEvent::TurnCompleted { usage: None }]);
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn an_unknown_model_is_refused() {
    let env = Env::new();
    let mut spec = env.spec();
    spec.model = Some("p/unknown".into());
    assert!(matches!(
        harness().start(spec).await,
        Err(HarnessError::Unsupported(why)) if why.contains("not found")
    ));
    let mut session = start(env.spec()).await;
    let settings = LiveSettings {
        model: Some("p/unknown".into()),
        effort: None,
    };
    session.configure(settings).await.expect("configure");
    assert!(matches!(
        next(session.as_mut()).await,
        Some(HarnessEvent::SettingsRefused { .. })
    ));
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn commands_are_listed() {
    let env = Env::new();
    let commands = harness().commands(env.spec()).await.expect("commands");
    let names: Vec<&str> = commands.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["compact", "skill:greet"]);
}
