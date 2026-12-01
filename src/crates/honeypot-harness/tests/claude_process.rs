//! Process-level tests of the Claude connector, against a fake `claude` executable.

use std::path::Path;

use honeypot_harness::claude::{ClaudeConfig, ClaudeHarness};
use honeypot_harness::{
    Harness, HarnessError, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec,
};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_claude");
const SIMPLE_TURN: &str = include_str!("fixtures/claude_simple_turn.jsonl");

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
        "--setting-sources",
        "project,local",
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
    assert_eq!(&tail[4..], ["--resume", "old-session"]);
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

#[tokio::test]
async fn missing_binary_is_a_spawn_error() {
    let env = Env::new("");
    let harness = ClaudeHarness::with_binary("honeypot-no-such-claude");
    let result = harness.start(env.spec()).await;
    assert!(matches!(result, Err(HarnessError::Spawn(_))));
}
