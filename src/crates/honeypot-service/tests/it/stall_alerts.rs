//! Stall alerts (spec §17, "Règles de blocage"): the rules seen through `GET /inbox`,
//! their dismissal (`POST /alerts/{id}/dismiss`), the overdue flag of the decisions and
//! their settings.

use std::sync::Arc;
use std::sync::atomic::{AtomicI64, Ordering};

use crate::common::{Env, PROJECT, Running, wait_for};
use honeypot_service::{Clock, ServiceConfig};
use honeypot_store::MachineSettings;
use jiff::{SignedDuration, Timestamp};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// A check that keeps the agent busy, silently, for a few seconds.
const SLOW_CHECK: &str = if cfg!(windows) {
    "ping -n 7 127.0.0.1 > nul"
} else {
    "sleep 6"
};

const LOOP_FLOW: &str = r#"
name: loop-flow
steps:
  - id: review
    type: loop
    max_iterations: 2
    until:
      - verdict: { from: reviewer, equals: approved }
    steps:
      - id: reviewer
        type: agent
        agent: fake-analyst
"#;

/// A clock running ahead of the real one by a settable offset.
struct Offset(Arc<AtomicI64>);

impl Offset {
    fn install(config: &mut ServiceConfig, seconds: i64) -> Self {
        let offset = Arc::new(AtomicI64::new(seconds));
        let read = Arc::clone(&offset);
        config.clock = Clock::new(move || {
            Timestamp::now()
                .checked_add(SignedDuration::from_secs(read.load(Ordering::SeqCst)))
                .unwrap()
        });
        Self(offset)
    }

    fn set(&self, seconds: i64) {
        self.0.store(seconds, Ordering::SeqCst);
    }
}

/// The demo project, with a slow `slow` check on its repository.
fn env_with_slow_check() -> Env {
    let env = Env::new();
    let repo_path = env.repo.display().to_string().replace('\\', "/");
    std::fs::write(
        env.root.join("projects").join(PROJECT).join("project.yaml"),
        format!(
            "name: Demo\nrepos:\n  - name: app\n    path: '{repo_path}'\n    checks:\n      slow: '{SLOW_CHECK}'\n"
        ),
    )
    .unwrap();
    env
}

async fn alerts(service: &Running) -> Vec<Value> {
    service.get("/inbox").await["alerts"]
        .as_array()
        .cloned()
        .unwrap()
}

async fn wait_for_alert(service: &Running, rule: &str, except: Option<&str>) -> Value {
    wait_for(&format!("a {rule} alert"), || async {
        alerts(service)
            .await
            .into_iter()
            .find(|a| a["rule"] == rule && except.is_none_or(|id| a["id"] != id))
    })
    .await
}

async fn wait_for_no_alert(service: &Running) {
    wait_for("no alert", || async {
        alerts(service).await.is_empty().then_some(())
    })
    .await;
}

async fn put_stall_settings(service: &Running, stall: Value) -> (StatusCode, Value) {
    let mut settings = service.get("/settings").await["settings"].clone();
    settings["stall_alerts"] = stall;
    service.call(Method::PUT, "/settings", Some(settings)).await
}

fn task_journal(env: &Env, task: &str) -> String {
    std::fs::read_to_string(env.task_folder(task).events()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn long_action_alert_dismissal_reset_and_overdue() {
    let env = env_with_slow_check();
    let mut config = env.config_with_script(
        r#"
turns:
  - events:
      - { type: tool_call, id: c1, name: run_check, input: { check: slow } }
      - { type: tool_call, id: c2, name: run_check, input: { check: slow } }
      - { type: tool_call, id: w1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#,
    );
    // 25 minutes ahead: the check that runs is past the 20-minute threshold.
    let clock = Offset::install(&mut config, 25 * 60);
    let service = Running::start(config);
    let task = service.new_task("Greeting").await;
    let execution = service.run(&task).await;

    // The alert, with its execution, task and step.
    let alert = wait_for_alert(&service, "long_action", None).await;
    assert_eq!(alert["execution"], execution.as_str());
    assert_eq!(alert["project"], PROJECT);
    assert_eq!(alert["task"], task.as_str());
    assert_eq!(alert["task_title"], "Greeting");
    assert_eq!(alert["project_name"], "Demo");
    assert!(alert.get("parent").is_none());
    assert_eq!(alert["step"], "spec");
    assert!(alert["agent"].is_string());
    assert!(
        alert["since"]
            .as_str()
            .unwrap()
            .parse::<Timestamp>()
            .is_ok()
    );
    assert!(alert["details"]["minutes"].as_u64().unwrap() >= 20);
    assert_eq!(alert["details"]["action"], "run_check slow");
    assert_eq!(alert["details"].as_object().unwrap().len(), 2);

    // Dismissed (retried if an event came in between and changed the alert).
    let dismissed = wait_for("a dismissal", || async {
        let alert = alerts(&service)
            .await
            .into_iter()
            .find(|a| a["rule"] == "long_action")?;
        let id = alert["id"].as_str().unwrap().to_owned();
        let (status, _) = service
            .call(Method::POST, &format!("/alerts/{id}/dismiss"), None)
            .await;
        (status == StatusCode::NO_CONTENT).then_some(id)
    })
    .await;
    assert!(alerts(&service).await.iter().all(|a| a["id"] != dismissed));
    let journal = task_journal(&env, &task);
    assert!(journal.contains("stall_alert_dismissed"));
    assert!(journal.contains(&dismissed));
    // Gone: a second dismissal, or an unknown id, is a 404.
    for id in [dismissed.as_str(), "nope"] {
        let (status, error) = service
            .call(Method::POST, &format!("/alerts/{id}/dismiss"), None)
            .await;
        assert_eq!(status, StatusCode::NOT_FOUND);
        assert_eq!(error["error"]["code"], "unknown_alert");
    }

    // Another action is another situation: a new id, shown again.
    wait_for_alert(&service, "long_action", Some(&dismissed)).await;

    // The agent is done, the review gate waits: the alert goes away by itself.
    let item = service.wait_for_inbox().await;
    wait_for_no_alert(&service).await;
    assert_eq!(item["overdue"], false);

    // Five hours later, the gate is overdue (4 hours by default).
    clock.set(5 * 3600);
    let inbox = service.get("/inbox").await;
    assert_eq!(inbox["items"][0]["overdue"], true);
    assert_eq!(inbox["alerts"], json!([]));

    // A longer threshold, applied at once: no longer overdue.
    let (status, _) = put_stall_settings(
        &service,
        json!({ "enabled": true, "no_progress_minutes": 20, "repeated_error_count": 3,
                "loop_near_max": true, "human_wait_hours": 6 }),
    )
    .await;
    assert!(status.is_success());
    assert_eq!(service.get("/inbox").await["items"][0]["overdue"], false);

    // Turned off: no overdue flag either.
    clock.set(10 * 3600);
    assert_eq!(service.get("/inbox").await["items"][0]["overdue"], true);
    let (status, _) = put_stall_settings(
        &service,
        json!({ "enabled": false, "no_progress_minutes": 20, "repeated_error_count": 3,
                "loop_near_max": true, "human_wait_hours": 6 }),
    )
    .await;
    assert!(status.is_success());
    assert_eq!(service.get("/inbox").await["items"][0]["overdue"], false);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeated_error_alert_until_the_step_ends() {
    let env = env_with_slow_check();
    let config = env.config_with_script(
        r#"
turns:
  - events:
      - { type: tool_call, id: b1, name: Bash, input: { command: "cargo build" } }
      - { type: tool_result, id: b1, output: "error: could not find file src/a1.rs", is_error: true }
      - { type: tool_call, id: b2, name: Bash, input: { command: "cargo build" } }
      - { type: tool_result, id: b2, output: "error: could not find file src/a2.rs", is_error: true }
      - { type: tool_call, id: b3, name: Bash, input: { command: "ls" } }
      - { type: tool_result, id: b3, output: "src", is_error: false }
      - { type: tool_call, id: b4, name: Bash, input: { command: "cargo build" } }
      - { type: tool_result, id: b4, output: "error: could not find file src/a3.rs", is_error: true }
      - { type: tool_call, id: c1, name: run_check, input: { check: slow } }
      - { type: tool_call, id: w1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#,
    );
    let service = Running::start(config);
    let task = service.new_task("Greeting").await;
    let execution = service.run(&task).await;

    let alert = wait_for_alert(&service, "repeated_error", None).await;
    assert_eq!(alert["execution"], execution.as_str());
    assert_eq!(alert["step"], "spec");
    assert!(alert["agent"].is_string());
    assert_eq!(alert["details"]["count"], 3);
    let error = alert["details"]["error"].as_str().unwrap();
    assert!(error.contains("could not find file"), "{error}");
    assert!(alert["details"].get("minutes").is_none());
    // No other rule: nothing is late.
    assert_eq!(alerts(&service).await.len(), 1);

    service.wait_for_inbox().await;
    wait_for_no_alert(&service).await;
    service.shutdown();
}

async fn allow_the_command(service: &Running) {
    let item = service.wait_for_inbox().await;
    let request = item["request"].as_str().unwrap();
    let answer = json!({ "decision": "allow_once" });
    service
        .post(&format!("/inbox/{request}/answer"), answer)
        .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_that_goes_in_circles() {
    let mut script = String::from("turns:\n  - events:\n");
    let mut failures = 0..;
    // It stops for the human after three failures, three more, and a success.
    for request in ["p1", "p2"] {
        for n in failures.by_ref().take(3) {
            script.push_str(&format!(
                "      - {{ type: tool_call, id: t{n}, name: Bash, input: {{ command: cargo test }} }}\n      \
                 - {{ type: tool_result, id: t{n}, output: \"test result: FAILED. 3 passed; 2 failed\", is_error: true }}\n"
            ));
        }
        script.push_str(&format!(
            "      - {{ type: permission_requested, request_id: {request}, tool: Bash, input: {{ command: make }} }}\n"
        ));
    }
    script.push_str(
        "      - { type: tool_call, id: ok, name: Bash, input: { command: cargo test } }\n      \
         - { type: tool_result, id: ok, output: \"test result: ok. 5 passed; 0 failed\", is_error: false }\n      \
         - { type: permission_requested, request_id: p3, tool: Bash, input: { command: make } }\n",
    );
    let env = Env::new();
    let service = Running::start(env.config_with_script(&script));
    let task = service.new_task("Greeting").await;
    let execution = service.run(&task).await;

    let alert = wait_for_alert(&service, "goes_in_circles", None).await;
    assert_eq!(alert["execution"], execution.as_str());
    let details = &alert["details"];
    assert_eq!(details["cause"], "same_check");
    assert_eq!(details["subject"], "cargo test");
    assert_eq!(details["count"], 3);
    assert_eq!(details["attempts"].as_array().unwrap().len(), 3);
    // Not twice, as a repeated error too.
    assert_eq!(alerts(&service).await.len(), 1);

    let id = alert["id"].as_str().unwrap();
    let dismiss = format!("/alerts/{id}/dismiss");
    let (status, _) = service.call(Method::POST, &dismiss, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(alerts(&service).await.is_empty());

    // Back after three new failures, under another id; a check that passes ends it.
    allow_the_command(&service).await;
    let again = wait_for_alert(&service, "goes_in_circles", Some(id)).await;
    assert_eq!(again["details"]["count"], 6);
    allow_the_command(&service).await;
    wait_for_no_alert(&service).await;
    service.wait_for_inbox().await;
    assert!(alerts(&service).await.is_empty());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn loop_near_max_alert_on_the_last_iteration() {
    let env = env_with_slow_check();
    std::fs::write(env.root.join("orchestrations/loop-flow.yaml"), LOOP_FLOW).unwrap();
    let config = env.config_with_script(
        r#"
turns:
  - events:
      - { type: tool_call, id: c1, name: run_check, input: { check: slow } }
      - { type: tool_call, id: v1, name: submit_verdict, input: { verdict: changes_requested, points: ["p"] } }
"#,
    );
    let service = Running::start(config);
    let task = service.new_task("Greeting").await;
    let execution = service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": "loop-flow", "mode": "worktree" }),
        )
        .await["id"]
        .as_str()
        .unwrap()
        .to_owned();

    let alert = wait_for_alert(&service, "loop_near_max", None).await;
    assert_eq!(alert["execution"], execution.as_str());
    assert_eq!(alert["details"]["iteration"], 2);
    assert_eq!(alert["details"]["max_iterations"], 2);
    assert_eq!(alert["details"].as_object().unwrap().len(), 2);

    // At the maximum the loop asks the human: the alert gives way to that decision.
    let item = service.wait_for_inbox().await;
    assert_eq!(item["kind"], "loop_max");
    wait_for_no_alert(&service).await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stall_settings_round_trip_and_validation() {
    let env = Env::new();
    // A settings file written before the stall alerts.
    std::fs::create_dir_all(env.layout.root()).unwrap();
    std::fs::write(
        env.layout.settings_file(),
        r#"{"language":"en","notifications":{"review":false}}"#,
    )
    .unwrap();
    let service = env.start();
    let settings = service.get("/settings").await["settings"].clone();
    assert_eq!(settings["notifications"]["stalled"], true);
    assert_eq!(
        settings["stall_alerts"],
        json!({ "enabled": true, "no_progress_minutes": 20, "repeated_error_count": 3,
                "loop_near_max": true, "goes_in_circles": true, "human_wait_hours": 4 })
    );

    let custom = json!({ "enabled": false, "no_progress_minutes": 45,
                         "repeated_error_count": 5, "loop_near_max": false,
                         "goes_in_circles": false,
                         "human_wait_hours": 8 });
    let (status, _) = put_stall_settings(&service, custom.clone()).await;
    assert!(status.is_success());
    assert_eq!(
        service.get("/settings").await["settings"]["stall_alerts"],
        custom
    );
    assert_eq!(
        MachineSettings::load(&env.layout)
            .unwrap()
            .stall_alerts
            .no_progress_minutes,
        45
    );

    for field in [
        json!({ "no_progress_minutes": 0 }),
        json!({ "repeated_error_count": 1 }),
        json!({ "human_wait_hours": 0 }),
        json!({ "human_wait_hours": 1000 }),
    ] {
        let mut stall = custom.clone();
        for (key, value) in field.as_object().unwrap() {
            stall[key] = value.clone();
        }
        let (status, error) = put_stall_settings(&service, stall).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{error}");
        assert_eq!(error["error"]["code"], "invalid_stall_alerts");
    }
    service.shutdown();
}
