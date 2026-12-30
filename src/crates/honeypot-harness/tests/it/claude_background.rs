//! Turns that end while a background command still runs, against the fake `claude` executable.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use honeypot_harness::claude::{ClaudeConfig, ClaudeHarness};
use honeypot_harness::{
    BackgroundStatus, Harness, HarnessEvent, HarnessSession, SessionSpec, TokenUsage,
};
use serde_json::{Value, json};

const LONG: Duration = Duration::from_secs(20);
const IDLE: &str = r#"{"type":"system","subtype":"session_state_changed","state":"idle"}"#;

fn says(text: &str) -> String {
    let message = json!({"type": "assistant", "parent_tool_use_id": null, "session_id": "s1",
        "message": {"role": "assistant", "content": [{"type": "text", "text": text}]}});
    let end = json!({"type": "result", "subtype": "success", "is_error": false,
        "result": text, "session_id": "s1",
        "usage": {"input_tokens": 100, "output_tokens": 10}});
    format!("{message}\n{end}\n")
}

/// The agent starts a command, says it waits, and its turn ends.
fn leaves_a_command() -> String {
    let started = json!({"type": "system", "subtype": "task_started", "task_id": "b1",
        "is_backgrounded": true, "task_type": "local_bash", "description": "Runs the tests"});
    let list = json!({"type": "system", "subtype": "background_tasks_changed", "tasks": [
        {"task_id": "b1", "task_type": "local_bash", "description": "Runs the tests"}]});
    format!(
        "{started}\n{list}\n{}{IDLE}\n",
        says("I wait for the tests.")
    )
}

fn command_ends() -> String {
    let told = json!({"type": "system", "subtype": "task_notification", "task_id": "b1",
        "status": "completed", "summary": "ok"});
    let list = json!({"type": "system", "subtype": "background_tasks_changed", "tasks": []});
    format!("{told}\n{list}\n")
}

struct Run {
    dir: tempfile::TempDir,
    session: Box<dyn HarnessSession>,
}

impl Run {
    async fn new(script: &str, background_wait: Duration) -> Self {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = |name: &str| dir.path().join(name).to_string_lossy().into_owned();
        std::fs::write(path("script"), script).expect("script");
        let mut spec = SessionSpec {
            workdir: dir.path().to_path_buf(),
            ..SessionSpec::default()
        };
        spec.env.insert("FAKE_CLAUDE_SCRIPT".into(), path("script"));
        spec.env.insert("FAKE_CLAUDE_STDIN".into(), path("stdin"));
        spec.env.insert("FAKE_CLAUDE_REPLAY".into(), "1".into());
        let harness = ClaudeHarness::new(ClaudeConfig {
            binary: PathBuf::from(env!("CARGO_BIN_EXE_fake_claude")),
            mid_turn_grace: Duration::from_millis(500),
            background_wait,
            ..ClaudeConfig::default()
        });
        let mut session = harness.start(spec).await.expect("start");
        session.send("Run the tests".into()).await.expect("send");
        Self { dir, session }
    }

    async fn until_said(&mut self, text: &str) {
        while let Some(event) = self.session.next_event().await {
            if matches!(&event, HarnessEvent::Message { text: t } if t == text) {
                return;
            }
        }
        panic!("`{text}` was not said");
    }

    /// The end of the turn is not there: the session still waits.
    async fn still_waits(&mut self) {
        let next = tokio::time::timeout(Duration::from_millis(700), self.session.next_event());
        assert_eq!(next.await.ok(), None);
    }

    async fn rest(&mut self) -> Vec<HarnessEvent> {
        let mut out = Vec::new();
        while let Some(event) = self.session.next_event().await {
            out.push(event);
        }
        out
    }
}

fn turn_ends(events: &[HarnessEvent]) -> usize {
    let end = |e: &&HarnessEvent| matches!(e, HarnessEvent::TurnCompleted { .. });
    events.iter().filter(end).count()
}

fn commands(events: &[HarnessEvent]) -> Vec<BackgroundStatus> {
    let status = |e: &HarnessEvent| match e {
        HarnessEvent::BackgroundCommand(command) => Some(command.status),
        _ => None,
    };
    events.iter().filter_map(status).collect()
}

#[tokio::test]
async fn the_turn_goes_on_until_the_command_ends_and_its_result_is_told() {
    let script = format!(
        "{}#wait 1000\n{}{}",
        leaves_a_command(),
        command_ends(),
        says("The tests pass.")
    );
    let mut run = Run::new(&script, LONG).await;
    let events = run.rest().await;
    assert_eq!(turn_ends(&events), 1, "{events:?}");
    assert!(matches!(
        events.last(),
        Some(HarnessEvent::TurnCompleted { .. })
    ));
    let said = |text: &str| {
        let is = |e: &HarnessEvent| matches!(e, HarnessEvent::Message { text: t } if t == text);
        events.iter().any(is)
    };
    assert!(said("I wait for the tests.") && said("The tests pass."));
    assert_eq!(
        commands(&events),
        [BackgroundStatus::Running, BackgroundStatus::Done]
    );
}

/// Claude ends a turn before the command and another one after it: to us they are one.
#[tokio::test]
async fn the_tokens_of_the_turns_that_make_one_add_up() {
    let script = format!(
        "{}#wait 1000\n{}{}---\n{}",
        leaves_a_command(),
        command_ends(),
        says("The tests pass."),
        says("You are welcome.")
    );
    let mut run = Run::new(&script, LONG).await;
    let spent = |turns: u64| {
        Some(HarnessEvent::TurnCompleted {
            usage: Some(TokenUsage {
                input_tokens: 100 * turns,
                output_tokens: 10 * turns,
                cached_input_tokens: None,
            }),
        })
    };
    assert_eq!(run.rest().await.pop(), spent(2));
    // The next one starts from nothing.
    run.session.send("Thanks".into()).await.expect("send");
    assert_eq!(run.rest().await.pop(), spent(1));
}

#[tokio::test]
async fn a_command_that_ends_without_a_word_ends_the_turn() {
    let script = format!("{}#wait 200\n{}", leaves_a_command(), command_ends());
    let started = Instant::now();
    let mut run = Run::new(&script, LONG).await;
    let events = run.rest().await;
    assert_eq!(turn_ends(&events), 1, "{events:?}");
    assert!(started.elapsed() < LONG);
}

#[tokio::test]
async fn a_command_that_never_ends_does_not_hold_the_turn_for_ever() {
    let mut run = Run::new(&leaves_a_command(), Duration::from_millis(300)).await;
    let events = run.rest().await;
    assert_eq!(turn_ends(&events), 1, "{events:?}");
    assert_eq!(commands(&events), [BackgroundStatus::Running]);
}

#[tokio::test]
async fn a_message_during_the_wait_is_answered_and_the_wait_goes_on() {
    let script = format!(
        "{}---\n{}---\n{}{}",
        leaves_a_command(),
        says("Not yet."),
        command_ends(),
        says("The tests pass.")
    );
    let mut run = Run::new(&script, LONG).await;
    run.until_said("I wait for the tests.").await;
    run.still_waits().await;
    run.session.send("Done?".into()).await.expect("send");
    run.until_said("Not yet.").await;
    run.still_waits().await;
    run.session.send("And now?".into()).await.expect("send");
    run.until_said("The tests pass.").await;
    assert_eq!(turn_ends(&run.rest().await), 1);
    assert_eq!(run.session.unread(), 0);
}

#[tokio::test]
async fn stopping_during_the_wait_stops_the_command_too() {
    let mut run = Run::new(&leaves_a_command(), LONG).await;
    run.until_said("I wait for the tests.").await;
    run.still_waits().await;
    run.session.interrupt().await.expect("interrupt");
    let events = run.rest().await;
    assert_eq!(events, [HarnessEvent::TurnStopped { unread: 0 }]);
    let sent = std::fs::read_to_string(run.dir.path().join("stdin")).expect("stdin");
    let requests: Vec<Value> = sent
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|line| line["type"] == "control_request")
        .map(|line| line["request"].clone())
        .filter(|request| request["subtype"] != "get_context_usage")
        .collect();
    assert_eq!(requests[0]["subtype"], "stop_task", "{requests:?}");
    assert_eq!(requests[0]["task_id"], "b1");
    assert_eq!(requests[1]["subtype"], "interrupt");
}
