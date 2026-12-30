//! Process-level tests of the Antigravity connector, against a fake `agy` executable.

use std::path::{Path, PathBuf};
use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_harness::antigravity::AntigravityHarness;
use honeypot_harness::{Harness, HarnessEvent, HarnessSession, PermissionDecision, SessionSpec};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_agy");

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
            mcp_config: Some(json!({"mcpServers": [
                {"type": "http", "name": "honeypot", "url": "http://127.0.0.1:1/mcp",
                 "headers": []}]})),
            ..SessionSpec::default()
        };
        spec.env.insert(
            "FAKE_AGY_RECORD".into(),
            self.path("record.jsonl").to_string_lossy().into_owned(),
        );
        spec
    }

    fn record(&self) -> Vec<Value> {
        std::fs::read_to_string(self.path("record.jsonl"))
            .expect("record")
            .lines()
            .map(|l| serde_json::from_str(l).expect("json"))
            .collect()
    }
}

async fn start(spec: SessionSpec) -> Box<dyn HarnessSession> {
    AntigravityHarness::with_command(FAKE, Vec::new())
        .start(spec)
        .await
        .expect("start")
}

async fn drain(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let mut out = Vec::new();
    while let Some(e) = tokio::time::timeout(Duration::from_secs(10), session.next_event())
        .await
        .expect("timeout")
    {
        out.push(e);
    }
    out
}

fn canon(p: &Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

fn request<'a>(record: &'a [Value], method: &str) -> &'a Value {
    &record
        .iter()
        .find(|m| m["method"] == method)
        .unwrap_or_else(|| panic!("no {method}: {record:?}"))["params"]
}

#[tokio::test]
async fn new_session_runs_in_the_session_folder() {
    let env = Env::new();
    let mut spec = env.spec();
    spec.system_prompt = Some("Be brief.".into());
    let mut session = start(spec).await;
    session.send("hello".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnCompleted { usage: None })
    );
    session.stop().await.expect("stop");

    let record = env.record();
    assert_eq!(
        record[0]["args"],
        json!(["acp", "--process-per-session", "--agent", "honeypot-agent"])
    );
    let cwd = Path::new(record[0]["cwd"].as_str().expect("cwd"));
    assert_eq!(canon(cwd), canon(&env.path("session")));
    let new = request(&record, "session/new");
    assert_eq!(new["cwd"], json!(env.path("session")));
    assert_eq!(new["additionalDirectories"], json!([env.path("repo")]));
    assert_eq!(new["mcpServers"][0]["name"], "honeypot");
    assert_eq!(
        new["_meta"]["antigravity"]["eagerMcpServers"],
        json!(["honeypot"])
    );
    // The system prompt is in the definition, not in the prompt.
    assert_eq!(
        request(&record, "session/prompt")["prompt"],
        json!([{"type": "text", "text": "hello"}])
    );
    assert!(
        env.path("session/.agents/agents/honeypot-agent.md")
            .is_file()
    );
    assert_eq!(
        std::fs::read_dir(env.path("repo")).expect("repo").count(),
        0
    );
}

#[tokio::test]
async fn resume_uses_session_resume() {
    let env = Env::new();
    let mut spec = env.spec();
    spec.resume = Some("old".into());
    let mut session = start(spec).await;
    assert_eq!(session.session_id(), Some("old"));
    session.stop().await.expect("stop");

    let record = env.record();
    let resume = request(&record, "session/resume");
    assert_eq!(resume["sessionId"], "old");
    assert_eq!(resume["cwd"], json!(env.path("session")));
    assert!(record.iter().all(|m| m["method"] != "session/new"));
}

#[tokio::test]
async fn model_and_effort_are_set_on_the_session() {
    let env = Env::new();
    for resume in [None, Some("old".to_owned())] {
        let _ = std::fs::remove_file(env.path("record.jsonl"));
        let mut spec = env.spec();
        spec.model = Some("gemini-x".into());
        spec.effort = Some("max".into());
        spec.resume = resume;
        let mut session = start(spec).await;
        session.stop().await.expect("stop");
        let set: Vec<Value> = env
            .record()
            .iter()
            .filter(|m| m["method"] == "session/set_config_option")
            .map(|m| json!([m["params"]["configId"], m["params"]["value"]]))
            .collect();
        assert_eq!(
            set,
            [
                json!(["mode", "default"]),
                json!(["model", "gemini-x"]),
                json!(["thought_level", "xhigh"])
            ]
        );
    }

    let mut spec = env.spec();
    spec.model = Some("unknown".into());
    let Err(error) = AntigravityHarness::with_command(FAKE, Vec::new())
        .start(spec)
        .await
    else {
        panic!("an unknown model is refused");
    };
    assert!(error.to_string().contains("Unknown model ID"), "{error}");
}

#[tokio::test]
async fn an_empty_turn_is_an_error() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("empty".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert!(
        matches!(events.last(), Some(HarnessEvent::Error { message }) if message.contains("Antigravity")),
        "{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, HarnessEvent::TurnCompleted { .. }))
    );
    // The next turn is judged on its own.
    session.send("hello".into()).await.expect("send");
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnCompleted { usage: None })
    );
    session.stop().await.expect("stop");
}

#[tokio::test]
async fn only_foreign_tools_ask_for_a_permission() {
    let env = Env::new();
    let mut session = start(env.spec()).await;
    session.send("permissions".into()).await.expect("send");
    let mut events = Vec::new();
    while let Some(event) = tokio::time::timeout(Duration::from_secs(10), session.next_event())
        .await
        .expect("timeout")
    {
        if let HarnessEvent::PermissionRequested { request_id, .. } = &event {
            session
                .answer_permission(request_id, PermissionDecision::Deny)
                .await
                .expect("answer");
        }
        events.push(event);
    }
    session.stop().await.expect("stop");

    let asked: Vec<_> = events
        .iter()
        .filter_map(|e| match e {
            HarnessEvent::PermissionRequested { tool, input, .. } => Some((tool.as_str(), input)),
            _ => None,
        })
        .collect();
    let shell = if cfg!(windows) { "PowerShell" } else { "Bash" };
    assert_eq!(asked, [(shell, &json!({"command": "git status"}))]);
    assert_eq!(
        events.last(),
        Some(&HarnessEvent::TurnCompleted { usage: None })
    );
    let record = env.record();
    let answer = |id: &str| {
        record
            .iter()
            .find(|m| m["id"] == id)
            .unwrap_or_else(|| panic!("no answer to {id}"))["result"]["outcome"]["optionId"]
            .clone()
    };
    assert_eq!(answer("p1"), "deny");
    assert_eq!(answer("p2"), "allow");
}

#[tokio::test]
async fn stop_kills_the_worker_processes() {
    let env = Env::new();
    let beat = env.path("heartbeat");
    let mut spec = env.spec();
    spec.env.insert(
        "FAKE_AGY_HEARTBEAT".into(),
        beat.to_string_lossy().into_owned(),
    );
    let mut session = start(spec).await;
    let size = || std::fs::metadata(&beat).map(|m| m.len()).unwrap_or(0);
    for _ in 0..100 {
        if size() > 0 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(size() > 0, "the worker did not start");

    session.stop().await.expect("stop");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let after = size();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(size(), after, "the worker is still running");
}

#[tokio::test]
async fn the_models_come_with_the_levels_of_each() {
    let found = honeypot_harness::models::list_with(HarnessKind::Antigravity, Path::new(FAKE))
        .await
        .expect("models");
    let efforts = |id: &str| found.find(id).and_then(|m| m.efforts.clone());
    assert_eq!(found.models.len(), 2);
    assert_eq!(efforts("neon"), Some(vec!["low".into(), "xhigh".into()]));
    assert_eq!(efforts("team"), Some(vec![]));
    // The default model is `neon`, with its levels.
    assert_eq!(efforts(""), efforts("neon"));
}

#[tokio::test]
async fn a_cli_that_stops_without_answering_is_an_error() {
    // Asked as `opencode models`, the fake prints nothing and ends.
    let found = honeypot_harness::models::list_with(HarnessKind::Opencode, Path::new(FAKE)).await;
    assert!(found.is_err());
}

#[tokio::test]
async fn commands_are_listed_in_a_session_of_their_own() {
    let env = Env::new();
    let commands = AntigravityHarness::with_command(FAKE, Vec::new())
        .commands(env.spec())
        .await
        .expect("commands");
    let names: Vec<_> = commands
        .iter()
        .map(|c| (c.name.as_str(), c.hint.as_deref()))
        .collect();
    assert_eq!(names, [("plan", Some("<goal>")), ("goal", None)]);

    let record = env.record();
    assert!(!record.iter().any(|m| m["method"] == "session/prompt"));
    let new = request(&record, "session/new");
    assert_eq!(new["mcpServers"], json!([]));
    // The folder of the conversation is left alone.
    assert_ne!(new["cwd"], json!(env.path("session")));
    assert!(!env.path("session").exists());
}

#[tokio::test]
async fn the_limits_are_read_without_a_session() {
    let env = Env::new();
    let report = AntigravityHarness::with_command(FAKE, Vec::new())
        .limits(env.spec())
        .await
        .expect("limits");
    assert_eq!(report.windows[0].used, Some(46));
    assert_eq!(report.windows[0].scope.as_deref(), Some("Gemini"));
}
