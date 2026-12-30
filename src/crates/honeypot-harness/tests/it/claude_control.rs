//! Stopping a turn, live settings, sign-outs, the account and the gentle end of the Claude
//! connector, against the fake `claude` executable.

use std::path::PathBuf;
use std::time::Duration;

use honeypot_core::HarnessKind;
use honeypot_harness::account::HarnessAccount;
use honeypot_harness::claude::{ClaudeHarness, is_replayed_user_message};
use honeypot_harness::{
    ContextUse, Harness, HarnessError, HarnessEvent, HarnessSession, LiveSettings, SessionSpec,
};
use serde_json::{Value, json};

const FAKE: &str = env!("CARGO_BIN_EXE_fake_claude");
const INIT: &str = r#"{"type":"system","subtype":"init","session_id":"s1","model":"opus"}"#;
const DONE: &str = r#"{"type":"result","subtype":"success","is_error":false,"result":"ok"}"#;

struct Env {
    dir: tempfile::TempDir,
    vars: Vec<(String, String)>,
}

impl Env {
    fn new(script: &str) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        std::fs::write(dir.path().join("script"), script).expect("script");
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        // The variables of the machine that runs the tests must not count.
        let off = [
            "ANTHROPIC_API_KEY",
            "ANTHROPIC_AUTH_TOKEN",
            "ANTHROPIC_BASE_URL",
            "CLAUDE_CODE_OAUTH_TOKEN",
            "CLAUDE_CODE_USE_BEDROCK",
            "CLAUDE_CODE_USE_VERTEX",
        ]
        .map(|n| (n.to_owned(), String::new()));
        let mut vars = vec![
            ("FAKE_CLAUDE_SCRIPT".to_owned(), path("script")),
            ("FAKE_CLAUDE_STDIN".to_owned(), path("stdin")),
            ("FAKE_CLAUDE_FAREWELL".to_owned(), path("farewell")),
            ("FAKE_CLAUDE_STATUS".to_owned(), path("status")),
            ("FAKE_CLAUDE_STATUS_CALLS".to_owned(), path("calls")),
            ("CLAUDE_CONFIG_DIR".to_owned(), path("config")),
        ];
        vars.extend(off);
        Self { dir, vars }
    }

    fn with(mut self, name: &str, value: &str) -> Self {
        self.vars.retain(|(n, _)| n != name);
        self.vars.push((name.into(), value.into()));
        self
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    async fn start(&self) -> Box<dyn HarnessSession> {
        let spec = SessionSpec {
            workdir: self.dir.path().to_path_buf(),
            env: self.vars.iter().cloned().collect(),
            ..SessionSpec::default()
        };
        ClaudeHarness::with_binary(FAKE)
            .start(spec)
            .await
            .expect("start")
    }

    fn account(&self) -> HarnessAccount {
        HarnessAccount::of_machine(HarnessKind::Claude)
            .expect("Claude signs in")
            .with_binary(FAKE, self.vars.clone())
    }
}

async fn drain(session: &mut dyn HarnessSession) -> Vec<HarnessEvent> {
    let all = async {
        let mut out = Vec::new();
        while let Some(e) = session.next_event().await {
            out.push(e);
        }
        out
    };
    tokio::time::timeout(Duration::from_secs(20), all)
        .await
        .expect("the turn ends")
}

fn has(events: &[HarnessEvent], what: impl Fn(&HarnessEvent) -> bool) -> bool {
    events.iter().any(what)
}

#[tokio::test]
async fn an_interrupted_turn_is_stopped_and_the_session_goes_on() {
    let env = Env::new(&format!("{INIT}\n---\n{DONE}"));
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    assert!(matches!(
        session.next_event().await,
        Some(HarnessEvent::SessionStarted { .. })
    ));
    session.interrupt().await.unwrap();
    session.interrupt().await.unwrap();
    assert_eq!(
        drain(session.as_mut()).await,
        [HarnessEvent::TurnStopped { unread: 0 }],
        "neither an error nor a completed turn"
    );
    let asked: Vec<Value> = env
        .read("stdin")
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .filter(|v: &Value| v["type"] == "control_request")
        .filter(|v| v["request"]["subtype"] != "get_context_usage")
        .collect();
    assert_eq!(asked.len(), 1, "asked once");
    assert_eq!(asked[0]["request"]["subtype"], "interrupt");

    session.send("again".into()).await.unwrap();
    assert_eq!(
        drain(session.as_mut()).await,
        [HarnessEvent::TurnCompleted { usage: None }]
    );
    // Nothing runs: nothing to stop.
    session.interrupt().await.unwrap();
    assert_eq!(session.next_event().await, None);
}

#[tokio::test]
async fn messages_claude_had_not_read_are_counted() {
    let env = Env::new(INIT);
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    session.next_event().await.unwrap();
    session.send("and this".into()).await.unwrap();
    session.interrupt().await.unwrap();
    assert_eq!(
        drain(session.as_mut()).await,
        [HarnessEvent::TurnStopped { unread: 1 }]
    );
}

#[tokio::test]
async fn a_refused_interruption_ends_the_process() {
    let env = Env::new(INIT).with("FAKE_CLAUDE_CONTROL", "refuse");
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    session.next_event().await.unwrap();
    session.interrupt().await.unwrap();
    assert_eq!(
        drain(session.as_mut()).await,
        [HarnessEvent::Exited { code: None }]
    );
}

#[tokio::test]
async fn settings_change_live_or_are_refused() {
    let change = || LiveSettings {
        model: Some("sonnet".into()),
        effort: Some("high".into()),
    };
    for (control, refused) in [("accept", false), ("refuse", true), ("ignore", true)] {
        let env = Env::new(&format!("{INIT}\n{DONE}")).with("FAKE_CLAUDE_CONTROL", control);
        let mut session = env.start().await;
        session.configure(change()).await.unwrap();
        session.send("work".into()).await.unwrap();
        let events = drain(session.as_mut()).await;
        assert_eq!(
            has(&events, |e| matches!(
                e,
                HarnessEvent::SettingsRefused { .. }
            )),
            refused,
            "{control}: {events:?}"
        );
        assert!(has(&events, |e| matches!(
            e,
            HarnessEvent::TurnCompleted { .. }
        )));
    }
    let mut session = Env::new("").start().await;
    let max = LiveSettings {
        effort: Some("max".into()),
        ..LiveSettings::default()
    };
    assert!(matches!(
        session.configure(max).await,
        Err(HarnessError::Unsupported(_))
    ));
}

fn api_error(error: &str, text: &str) -> String {
    let assistant = json!({"type": "assistant", "error": error, "message": {
        "model": "<synthetic>", "content": [{"type": "text", "text": text}]}});
    let result = json!({"type": "result", "subtype": "success", "is_error": true, "result": text});
    format!("{INIT}\n{assistant}\n{result}")
}

#[tokio::test]
async fn a_sign_out_is_one_event_of_its_own() {
    let text = "Not logged in · Please run /login";
    let env = Env::new(&format!(
        "{}\n---\n{DONE}",
        api_error("authentication_failed", text)
    ));
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    let events = drain(session.as_mut()).await;
    assert_eq!(
        events[1..],
        [HarnessEvent::SignedOut {
            message: text.into()
        }]
    );
}

#[tokio::test]
async fn other_errors_and_prose_are_not_sign_outs() {
    let prose = json!({"type": "assistant", "message": {"content": [
        {"type": "text", "text": "The API answers API Error: 401 when you are not logged in."}]}});
    for script in [
        api_error("overloaded", "API Error: 529 Overloaded"),
        api_error("server_error", "API Error: 500 not logged in"),
        format!("{INIT}\n{prose}\n{DONE}"),
    ] {
        let env = Env::new(&script);
        let mut session = env.start().await;
        session.send("work".into()).await.unwrap();
        let events = drain(session.as_mut()).await;
        assert!(
            !has(&events, |e| matches!(e, HarnessEvent::SignedOut { .. })),
            "{events:?}"
        );
        assert!(has(&events, |e| matches!(
            e,
            HarnessEvent::TurnCompleted { .. }
        )));
    }
    // A key of the person is refused: signing in to claude.ai would not help.
    let env = Env::new(&api_error("authentication_failed", "API Error: 401 x"))
        .with("ANTHROPIC_API_KEY", "k");
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    let events = drain(session.as_mut()).await;
    assert!(has(&events, |e| matches!(e, HarnessEvent::Error { .. })));
}

#[tokio::test]
async fn context_use_and_compaction_are_reported() {
    let answer = |parent: Value, input: u64| {
        json!({"type": "assistant", "parent_tool_use_id": parent, "message": {
            "model": "opus", "content": [{"type": "text", "text": "hi"}],
            "usage": {"input_tokens": input, "cache_read_input_tokens": 1000, "output_tokens": 5}}})
    };
    let compacted = json!({"type": "system", "subtype": "compact_boundary",
        "compact_metadata": {"trigger": "auto", "pre_tokens": 1015}});
    let result = json!({"type": "result", "subtype": "success", "is_error": false, "modelUsage": {
        "opus": {"contextWindow": 200_000}, "haiku": {"contextWindow": 100}}});
    let script = format!(
        "{INIT}\n{}\n{}\n{compacted}\n{result}",
        answer(Value::Null, 10),
        answer(json!("t1"), 9999),
    );
    let env = Env::new(&script);
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    let events: Vec<HarnessEvent> = drain(session.as_mut())
        .await
        .into_iter()
        .filter(|e| {
            matches!(
                e,
                HarnessEvent::ContextUse { .. } | HarnessEvent::Compacted { .. }
            )
        })
        .collect();
    let context = |tokens, window| HarnessEvent::ContextUse {
        context: ContextUse { tokens, window },
    };
    assert_eq!(
        events,
        [
            context(Some(1015), None),
            HarnessEvent::Compacted {
                tokens_before: Some(1015),
                tokens_after: None
            },
            context(None, Some(200_000)),
        ],
        "the answer of a sub-agent of Claude is another context"
    );
}

/// The person made Claude sum up the conversation long before the end of the window of the model.
#[tokio::test]
async fn the_window_is_the_one_claude_works_with() {
    let turn = |model: &str, input: u64| {
        let answer = json!({"type": "assistant", "parent_tool_use_id": null, "message": {
            "model": model, "content": [{"type": "text", "text": "hi"}],
            "usage": {"input_tokens": input, "output_tokens": 5}}});
        let result = json!({"type": "result", "subtype": "success", "is_error": false,
            "modelUsage": {model: {"contextWindow": 1_000_000}}});
        format!("{answer}\n{result}")
    };
    let script = format!("{INIT}\n{}\n---\n{}", turn("opus", 10), turn("sonnet", 20));
    let env = Env::new(&script).with("FAKE_CLAUDE_WINDOW", "400000");
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    let mut events = drain(session.as_mut()).await;
    session.send("again".into()).await.unwrap();
    events.extend(drain(session.as_mut()).await);
    let asked = |env: &Env| env.read("stdin").matches("get_context_usage").count();
    assert_eq!(asked(&env), 1, "once for a model");
    let seen: Vec<ContextUse> = (events.iter())
        .filter_map(|event| match event {
            HarnessEvent::ContextUse { context } => Some(*context),
            _ => None,
        })
        .collect();
    let context = |tokens| ContextUse {
        tokens,
        window: Some(400_000),
    };
    // This Claude answers only after its first turn: the window of the model counts until then,
    // and never again.
    assert_eq!(seen[2..], [Some(15), Some(25)].map(context));

    let model = LiveSettings {
        model: Some("haiku".into()),
        effort: None,
    };
    session.configure(model).await.unwrap();
    session.stop().await.unwrap();
    assert_eq!(asked(&env), 2, "another model has another window");
}

#[tokio::test]
async fn a_stopped_or_dropped_session_ends_by_itself() {
    let env = Env::new(INIT);
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    session.next_event().await.unwrap();
    session.stop().await.unwrap();
    assert_eq!(env.read("farewell"), "ended");
    assert!(
        env.read("stdin").contains("interrupt"),
        "its turn is stopped, not finished"
    );

    let env = Env::new(INIT);
    let mut session = env.start().await;
    session.send("work".into()).await.unwrap();
    session.next_event().await.unwrap();
    drop(session);
    honeypot_process::wait_stopped(Duration::from_secs(20)).await;
    assert_eq!(env.read("farewell"), "ended");
}

#[tokio::test]
async fn the_status_is_asked_once_and_falls_back_to_the_file() {
    let env = Env::new("");
    std::fs::write(
        env.path("status"),
        r#"{"loggedIn": false, "email": "secret"}"#,
    )
    .unwrap();
    let account = env.account();
    assert_eq!(account.signed_in().await, Some(false));
    assert_eq!(account.signed_in().await, Some(false));
    assert_eq!(env.read("calls").lines().count(), 1);

    std::fs::remove_file(env.path("status")).unwrap();
    std::fs::create_dir(env.path("config")).unwrap();
    let before = std::time::SystemTime::now() - Duration::from_secs(60);
    assert!(!account.renewed_since(before));
    std::fs::write(env.path("config").join(".credentials.json"), "").unwrap();
    assert_eq!(account.signed_in().await, Some(false), "still cached");
    account.forget().await;
    assert_eq!(account.signed_in().await, Some(true), "the file is there");
    assert!(account.renewed_since(before));
}

#[tokio::test]
async fn an_api_key_needs_no_sign_in() {
    let env = Env::new("").with("ANTHROPIC_API_KEY", "k");
    let account = env.account();
    assert_eq!(account.external(), Some("api_key"));
    assert_eq!(account.signed_in().await, Some(true));
    assert_eq!(env.read("calls"), "", "nothing to ask");
}

#[tokio::test]
async fn a_sign_in_shows_its_address_and_takes_a_code() {
    let env = Env::new("").with("FAKE_CLAUDE_LOGIN", "code");
    let account = env.account();
    for (code, works) in [("bad", false), ("good", true)] {
        let mut sign_in = account.start_sign_in().unwrap();
        let mut updates = sign_in.updates();
        let progress = tokio::time::timeout(
            Duration::from_secs(20),
            updates.wait_for(|p| p.needs_code && p.url.is_some()),
        )
        .await
        .unwrap()
        .unwrap()
        .clone();
        assert!(progress.url.unwrap().ends_with("state=fake"));
        sign_in.submit_code(code).await.unwrap();
        assert_eq!(sign_in.wait().await, works);
    }
    assert_eq!(account.signed_in().await, Some(true));
}

#[tokio::test]
async fn a_session_that_said_nothing_read_nothing() {
    let env = Env::new(INIT);
    let mut session = env.start().await;
    assert_eq!(session.unread(), 0);
    session.send("work".into()).await.unwrap();
    session.next_event().await.unwrap();
    assert_eq!(session.unread(), 1);
}

#[test]
fn what_a_subagent_is_told_is_not_a_message_read() {
    let line = |parent: Value| {
        serde_json::json!({
            "type": "user",
            "message": { "role": "user", "content": "Dig." },
            "parent_tool_use_id": parent,
        })
        .to_string()
    };
    assert!(is_replayed_user_message(&line(Value::Null)));
    assert!(!is_replayed_user_message(&line("toolu_1".into())));
}

#[tokio::test]
async fn commands_are_listed_without_a_turn() {
    let env = Env::new("").with("FAKE_CLAUDE_RECORD", "");
    let record = env.path("record").to_string_lossy().into_owned();
    let env = env.with("FAKE_CLAUDE_RECORD", &record);
    let spec = SessionSpec {
        workdir: env.dir.path().to_path_buf(),
        env: env.vars.iter().cloned().collect(),
        resume: Some("s1".into()),
        mcp_config: Some(json!({"mcpServers": {"honeypot": {"type": "http", "url": "http://h"}}})),
        ..SessionSpec::default()
    };
    let commands = ClaudeHarness::with_binary(FAKE)
        .commands(spec)
        .await
        .expect("commands");
    let names: Vec<_> = commands
        .iter()
        .map(|c| (c.name.as_str(), c.hint.as_deref()))
        .collect();
    assert_eq!(names, [("review", Some("<branch>")), ("compact", None)]);

    // The session of the conversation is left alone, and HoneyPot's server is not called.
    let record = env.read("record");
    assert!(record.contains("--no-session-persistence"), "{record}");
    assert!(!record.contains("--resume"), "{record}");
    assert!(!record.contains("http://h"), "{record}");
    // Without it, Claude Code leaves `/design` out of the list.
    let record: serde_json::Value = serde_json::from_str(&record).expect("json");
    assert_eq!(record["env"]["CLAUDE_CODE_ARTIFACT"], "1");
}

#[tokio::test]
async fn a_refused_list_is_an_error() {
    let env = Env::new("").with("FAKE_CLAUDE_CONTROL", "refuse");
    let spec = SessionSpec {
        workdir: env.dir.path().to_path_buf(),
        env: env.vars.iter().cloned().collect(),
        ..SessionSpec::default()
    };
    let failure = ClaudeHarness::with_binary(FAKE).commands(spec).await;
    assert!(
        matches!(failure, Err(HarnessError::Spawn(_))),
        "{failure:?}"
    );
}

#[tokio::test]
async fn the_limits_are_read_without_a_turn() {
    let env = Env::new("");
    let spec = |env: &Env| SessionSpec {
        workdir: env.dir.path().to_path_buf(),
        env: env.vars.iter().cloned().collect(),
        ..SessionSpec::default()
    };
    let claude = ClaudeHarness::with_binary(FAKE);
    let report = claude.limits(spec(&env)).await.expect("limits");
    assert_eq!(report.windows[0].used, Some(73));
    assert!(!env.read("stdin").contains(r#""type":"user""#));

    let refused = env.with("FAKE_CLAUDE_CONTROL", "refuse");
    assert!(claude.limits(spec(&refused)).await.is_err());
}
