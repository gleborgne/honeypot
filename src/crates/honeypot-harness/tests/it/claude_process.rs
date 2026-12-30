//! Process-level tests of the Claude connector, against a fake `claude` executable.

use std::path::Path;
use std::time::Duration;

use honeypot_harness::claude::{ClaudeConfig, ClaudeHarness};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, ImageInput, MidTurn, PermissionDecision,
    SessionSpec, UserMessage,
};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_claude");
const SIMPLE_TURN: &str = include_str!("../fixtures/claude_simple_turn.jsonl");

struct Env {
    dir: tempfile::TempDir,
}

impl Env {
    fn new(script: &str) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("script.txt"), script).expect("script");
        Self { dir }
    }

    fn path(&self, name: &str) -> std::path::PathBuf {
        self.dir.path().join(name)
    }

    fn spec(&self) -> SessionSpec {
        let mut spec = SessionSpec {
            workdir: self.dir.path().to_path_buf(),
            ..SessionSpec::default()
        };
        for (k, p) in [
            ("FAKE_CLAUDE_RECORD", "record.json"),
            ("FAKE_CLAUDE_SCRIPT", "script.txt"),
            ("FAKE_CLAUDE_STDIN", "stdin.log"),
        ] {
            spec.env
                .insert(k.into(), self.path(p).to_string_lossy().into_owned());
        }
        spec.env.insert("HONEYPOT_TEST_VAR".into(), "42".into());
        spec
    }

    fn record(&self) -> Value {
        serde_json::from_str(&std::fs::read_to_string(self.path("record.json")).expect("record"))
            .expect("json")
    }
}

async fn drain(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(e) = session.next_event().await {
        out.push(e);
    }
    out
}

fn canon(p: &Path) -> String {
    std::fs::canonicalize(p)
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .trim_start_matches(r"\\?\")
        .to_lowercase()
}

#[tokio::test]
async fn command_line_cwd_env_and_transcript() {
    let env = Env::new(&format!(
        "{}\n---\n{}",
        SIMPLE_TURN.trim_end(),
        SIMPLE_TURN.trim_end()
    ));
    let mut spec = env.spec();
    spec.model = Some("sonnet".into());
    spec.system_prompt = Some("Be brief.".into());
    spec.additional_dirs = vec![env.path("extra")];
    spec.resume = Some("old-session".into());
    spec.mcp_config = Some(
        json!({"mcpServers": {"honeypot": {"type": "http", "url": "http://127.0.0.1:1/mcp"}}}),
    );

    let harness = ClaudeHarness::with_binary(FAKE);
    let mut session = harness.start(spec).await.expect("start");
    assert_eq!(session.session_id(), None);
    // Nothing in flight yet: no event, no blocking.
    assert_eq!(session.next_event().await, None);

    session.send("hello".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert!(matches!(
        events.first(),
        Some(HarnessEvent::SessionStarted { .. })
    ));
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, HarnessEvent::ToolCall { name, .. } if name == "Read"))
    );
    assert_eq!(
        session.session_id(),
        Some("9f1c2b7e-0000-4000-8000-000000000001")
    );

    // Second turn, same session id: SessionStarted is not repeated.
    session.send("again".into()).await.expect("send 2");
    let events = drain(session.as_mut()).await;
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, HarnessEvent::SessionStarted { .. }))
    );
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));

    let record = env.record();
    let args: Vec<&str> = record["args"]
        .as_array()
        .expect("args")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let mcp = args[args.iter().position(|a| *a == "--mcp-config").expect("mcp") + 1];
    assert!(serde_json::from_str::<Value>(mcp).is_ok());
    let expected_prefix = [
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--replay-user-messages",
        "--model",
        "sonnet",
        "--append-system-prompt",
        "Be brief.",
        "--mcp-config",
    ];
    assert_eq!(&args[..expected_prefix.len()], expected_prefix);
    let tail = &args[expected_prefix.len() + 1..];
    assert_eq!(tail[0], "--allowedTools");
    assert_eq!(tail[1], "mcp__honeypot");
    let tail = &tail[2..];
    assert_eq!(tail[0], "--permission-prompt-tool");
    assert_eq!(tail[1], "mcp__honeypot__request_permission");
    assert_eq!(
        &tail[2..4],
        ["--add-dir", &*env.path("extra").to_string_lossy()]
    );
    assert_eq!(&tail[4..6], ["--resume", "old-session"]);
    // Artifacts are on, and publishing one asks first.
    assert_eq!(tail[6], "--settings");
    let settings: Value = serde_json::from_str(tail[7]).expect("settings");
    assert_eq!(settings["permissions"]["ask"][0], "Artifact*");
    assert_eq!(tail.len(), 8);
    assert_eq!(record["env"]["CLAUDE_CODE_ARTIFACT"], "1");
    assert_eq!(record["env"]["HONEYPOT_TEST_VAR"], "42");
    assert_eq!(
        canon(Path::new(record["cwd"].as_str().expect("cwd"))),
        canon(env.dir.path())
    );

    // stdin carried stream-json user messages.
    let stdin = std::fs::read_to_string(env.path("stdin.log")).expect("stdin log");
    let first: Value = serde_json::from_str(stdin.lines().next().expect("line")).expect("json");
    assert_eq!(first["type"], "user");
    assert_eq!(first["message"]["role"], "user");
    assert_eq!(first["message"]["content"], "hello");

    session.stop().await.expect("stop");
    assert_eq!(session.next_event().await, None);
}

#[tokio::test]
async fn mcp_config_written_to_file_and_removed() {
    let env = Env::new("");
    let cfg_dir = env.path("cfg");
    std::fs::create_dir(&cfg_dir).expect("mkdir");
    let mut spec = env.spec();
    spec.mcp_config = Some(json!({"mcpServers": {}}));
    let harness = ClaudeHarness::new(ClaudeConfig {
        binary: FAKE.into(),
        mcp_config_dir: Some(cfg_dir.clone()),
        include_partial_messages: true,
        ..ClaudeConfig::default()
    });
    let mut session = harness.start(spec).await.expect("start");
    session.send("x".into()).await.expect("send");
    // Wait until the fake has recorded its argv.
    for _ in 0..100 {
        if env.path("record.json").exists() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let record = env.record();
    let args: Vec<&str> = record["args"]
        .as_array()
        .expect("args")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    let file = args[args.iter().position(|a| *a == "--mcp-config").expect("mcp") + 1];
    assert!(file.ends_with(".json"));
    assert!(Path::new(file).exists());
    assert!(args.contains(&"--include-partial-messages"));

    session.stop().await.expect("stop");
    drop(session);
    assert!(!Path::new(file).exists());
}

#[tokio::test]
async fn process_exit_becomes_exited_event() {
    let env = Env::new("#exit 3");
    let harness = ClaudeHarness::with_binary(FAKE);
    let mut session = harness.start(env.spec()).await.expect("start");
    session.send("go".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert_eq!(events, vec![HarnessEvent::Exited { code: Some(3) }]);
    assert!(matches!(
        session.send("more".into()).await,
        Err(HarnessError::Closed)
    ));
}

#[tokio::test]
async fn answer_permission_explains_mcp_route() {
    let env = Env::new("");
    let harness = ClaudeHarness::with_binary(FAKE);
    let mut session = harness.start(env.spec()).await.expect("start");
    let err = session
        .answer_permission("p1", PermissionDecision::Allow)
        .await
        .expect_err("must fail");
    assert!(err.to_string().contains("MCP"));
    session.stop().await.expect("stop");
}

const SECOND_TURN: &str = r#"{"type":"assistant","message":{"id":"msg_03","type":"message","role":"assistant","model":"m","content":[{"type":"text","text":"Second answer."}]},"parent_tool_use_id":null,"session_id":"9f1c2b7e-0000-4000-8000-000000000001"}
{"type":"result","subtype":"success","is_error":false,"result":"Second answer.","session_id":"9f1c2b7e-0000-4000-8000-000000000001"}"#;

fn harness_with_grace(grace: Duration) -> ClaudeHarness {
    ClaudeHarness::new(ClaudeConfig {
        binary: FAKE.into(),
        mid_turn_grace: grace,
        ..ClaudeConfig::default()
    })
}

fn completions(events: &[HarnessEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, HarnessEvent::TurnCompleted { .. }))
        .count()
}

fn said(events: &[HarnessEvent], text: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(e, HarnessEvent::Message { text: t } if t == text))
}

#[tokio::test]
async fn images_are_sent_as_base64_content_blocks() {
    let env = Env::new(SIMPLE_TURN.trim_end());
    let harness = ClaudeHarness::with_binary(FAKE);
    let mut session = harness.start(env.spec()).await.expect("start");
    assert_eq!(session.mid_turn(), MidTurn::Deliver);
    assert!(session.accepts_images());
    session
        .send(UserMessage {
            text: "What is on this screenshot?".into(),
            images: vec![ImageInput {
                media_type: "image/png".into(),
                data: vec![0x89, b'P', b'N', b'G'],
            }],
        })
        .await
        .expect("send");
    drain(session.as_mut()).await;
    let stdin = std::fs::read_to_string(env.path("stdin.log")).expect("stdin log");
    let line: Value = serde_json::from_str(stdin.lines().next().expect("line")).expect("json");
    assert_eq!(
        line["message"]["content"],
        json!([
            {"type": "text", "text": "What is on this screenshot?"},
            {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "iVBORw=="}},
        ])
    );
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn a_message_sent_mid_turn_extends_the_turn_with_replay() {
    let env = Env::new(&format!("{}\n---\n{SECOND_TURN}", SIMPLE_TURN.trim_end()));
    let mut spec = env.spec();
    spec.env.insert("FAKE_CLAUDE_REPLAY".into(), "1".into());
    let harness = harness_with_grace(Duration::from_secs(20));
    let mut session = harness.start(spec).await.expect("start");
    session.send("first".into()).await.expect("send");
    assert!(matches!(
        session.next_event().await,
        Some(HarnessEvent::SessionStarted { .. })
    ));
    session.send("second".into()).await.expect("send mid-turn");
    let started = std::time::Instant::now();
    let events = drain(session.as_mut()).await;
    assert_eq!(completions(&events), 1, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));
    assert!(said(&events, "The README is titled Demo."));
    assert!(said(&events, "Second answer."));
    // The replay told the connector everything was read: no grace wait.
    assert!(started.elapsed() < Duration::from_secs(15));
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn a_message_sent_mid_turn_without_replay_waits_for_the_next_turn() {
    let env = Env::new(&format!("{}\n---\n{SECOND_TURN}", SIMPLE_TURN.trim_end()));
    let harness = harness_with_grace(Duration::from_secs(20));
    let mut session = harness.start(env.spec()).await.expect("start");
    session.send("first".into()).await.expect("send");
    assert!(session.next_event().await.is_some());
    session.send("second".into()).await.expect("send mid-turn");
    let events = drain(session.as_mut()).await;
    assert_eq!(completions(&events), 1, "{events:?}");
    assert!(said(&events, "Second answer."));
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn a_merged_mid_turn_message_ends_the_turn_after_the_grace() {
    // The second stdin line yields no new turn: Claude read it in the running turn.
    let env = Env::new(&format!("{}\n---\n", SIMPLE_TURN.trim_end()));
    let harness = harness_with_grace(Duration::from_millis(300));
    let mut session = harness.start(env.spec()).await.expect("start");
    session.send("first".into()).await.expect("send");
    assert!(session.next_event().await.is_some());
    session.send("second".into()).await.expect("send mid-turn");
    let events = drain(session.as_mut()).await;
    assert_eq!(completions(&events), 1, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));
    // Idle again: the next message starts a new turn normally.
    assert_eq!(session.next_event().await, None);
    session.stop().await.expect("stop");
}

/// What Claude prints when it resumes a session whose background command was cut: a turn of its
/// own about that command, then the one of the human.
fn after_a_cut_command(own_words: Option<&str>) -> String {
    let init = json!({"type": "system", "subtype": "init", "session_id": "s1"});
    let words = own_words.map(|text| {
        json!({"type": "assistant", "parent_tool_use_id": null, "session_id": "s1",
            "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}})
    });
    let own_end = json!({"type": "result", "subtype": "success", "is_error": false,
        "num_turns": 0, "session_id": "s1", "origin": {"kind": "task-notification"}});
    let read = json!({"type": "user", "message": {"role": "user", "content": "first"},
        "parent_tool_use_id": null, "session_id": "s1", "isReplay": true});
    let mut script = String::new();
    let lines = [
        Some(init.clone()),
        words,
        Some(own_end),
        Some(init),
        Some(read),
    ];
    for line in lines.into_iter().flatten() {
        script.push_str(&format!("{line}\n"));
    }
    script + SECOND_TURN
}

#[tokio::test]
async fn a_turn_about_a_background_command_does_not_end_the_one_of_the_human() {
    for own_words in [None, Some("The command was cut.")] {
        let env = Env::new(&after_a_cut_command(own_words));
        let harness = harness_with_grace(Duration::from_secs(20));
        let mut session = harness.start(env.spec()).await.expect("start");
        session.send("first".into()).await.expect("send");
        let events = drain(session.as_mut()).await;
        assert!(said(&events, "Second answer."), "{events:?}");
        assert_eq!(completions(&events), 1, "{events:?}");
        session.stop().await.expect("stop");
    }
}

#[tokio::test]
async fn missing_binary_is_a_spawn_error() {
    let env = Env::new("");
    let harness = ClaudeHarness::with_binary("honeypot-no-such-claude");
    let result = harness.start(env.spec()).await;
    assert!(matches!(result, Err(HarnessError::Spawn(_))));
}

#[tokio::test]
async fn what_the_human_may_answer_comes_after_the_turn() {
    let guess = json!({"type": "prompt_suggestion", "suggestion": "push it", "uuid": "u"});
    let turn = format!("{}\n{guess}", SIMPLE_TURN.trim_end());
    let env = Env::new(&format!("{turn}\n---\n{}", SIMPLE_TURN.trim_end()));
    let mut spec = env.spec();
    spec.suggests = true;
    let harness = ClaudeHarness::with_binary(FAKE);
    let mut session = harness.start(spec).await.expect("start");

    session.send("hello".into()).await.expect("send");
    drain(session.as_mut()).await;
    let read = tokio::time::timeout(Duration::from_secs(10), session.reply_suggestion());
    assert_eq!(read.await.expect("in time").as_deref(), Some("push it"));

    // The next turn proposes nothing, and is read whole.
    session.send("again".into()).await.expect("send 2");
    assert_eq!(completions(&drain(session.as_mut()).await), 1);
    let read = tokio::time::timeout(Duration::from_millis(200), session.reply_suggestion());
    assert!(!matches!(read.await, Ok(Some(_))));

    let args = env.record()["args"].to_string();
    assert!(args.contains(r#""--prompt-suggestions","true""#), "{args}");
}
