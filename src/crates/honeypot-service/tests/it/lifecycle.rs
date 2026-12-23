//! Lifecycle of an execution seen from the cockpit: resume an interrupted execution,
//! retry a paused quota, and what the execution view tells about its agents.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// Every agent turn exhausts the quota of the fake harness.
const QUOTA_SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "Starting." }
      - { type: quota_exhausted }
"#;

fn code(error: &Value) -> &str {
    error["error"]["code"].as_str().unwrap_or_default()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_run_that_waited_for_a_review_asks_again_after_a_restart() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Resumes after a crash").await;
    let execution = service.run(&task).await;
    let before = service.wait_for_inbox().await;
    service.crash();

    let service = env.start();
    let view = service.get(&format!("/executions/{execution}")).await;
    assert_eq!(view["live"], true, "{view}");
    assert_ne!(view["status"], "interrupted");
    // Each step says who works on it, with which harness and model.
    assert_eq!(view["step_agents"]["spec"][0]["name"], "fake-analyst");
    assert_eq!(view["step_agents"]["spec"][0]["harness"], "fake");
    assert_eq!(view["step_agents"]["spec"][0]["role"], "step");
    assert!(view["queue"].as_array().unwrap().is_empty());

    // `spec` succeeded before the crash: only the review gate starts again, with a new
    // request (the old one was withdrawn).
    let item = service.wait_for_inbox().await;
    assert_eq!(item["execution"], execution.as_str());
    assert_ne!(item["request"], before["request"]);
    let view = service.wait_for_status(&execution, "waiting_review").await;
    assert_eq!(view["steps"]["spec"]["state"], "succeeded");
    let agents = service
        .get(&format!("/executions/{execution}/agents"))
        .await;
    assert_eq!(agents["agents"].as_array().unwrap().len(), 1, "{agents}");

    // Already running: nothing to resume, and resuming is idempotent.
    service
        .post(&format!("/executions/{execution}/resume"), json!({}))
        .await;
    service
        .post(&format!("/executions/{execution}/cancel"), json!({}))
        .await;
    service.wait_for_status(&execution, "cancelled").await;
    let (status, error) = service
        .call(
            Method::POST,
            &format!("/executions/{execution}/resume"),
            Some(json!({})),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(code(&error), "not_running");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_asked_again_after_two_restarts_ends_the_run() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Restarted twice").await;
    let execution = service.run(&task).await;
    service.wait_for_status(&execution, "waiting_review").await;
    service.crash();
    env.start().shutdown();

    let service = env.start();
    service.wait_for_status(&execution, "waiting_review").await;
    let request = service.wait_for_inbox().await["request"].clone();
    service
        .post(
            &format!("/inbox/{}/answer", request.as_str().unwrap()),
            json!({ "kind": "approve" }),
        )
        .await;
    service.wait_for_status(&execution, "succeeded").await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn retry_now_restores_a_paused_quota() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(QUOTA_SCRIPT));
    let task = service.new_task("Out of quota").await;
    let execution = service.run(&task).await;
    let view = service.wait_for_status(&execution, "paused_quota").await;
    assert!(view["reason"].as_str().unwrap().contains("quota"), "{view}");

    let fake = |harnesses: &Value| {
        harnesses["harnesses"]
            .as_array()
            .unwrap()
            .iter()
            .find(|h| h["quota"] == "fake")
            .cloned()
            .unwrap()
    };
    assert_eq!(fake(&service.get("/harnesses").await)["paused"], true);

    let harnesses = service.post("/harnesses/fake/retry", json!({})).await;
    assert!(harnesses["harnesses"].is_array(), "{harnesses}");
    // The agent tried again: a second session started (and hit the quota again).
    wait_for("a second agent session", || async {
        let sessions = service
            .get(&format!("/executions/{execution}/sessions"))
            .await;
        let events = service
            .get(&format!("/executions/{execution}/events"))
            .await;
        let pauses = events
            .as_array()
            .or_else(|| events["events"].as_array())
            .map(|e| {
                e.iter()
                    .filter(|e| e.to_string().contains("paused_quota"))
                    .count()
            })
            .unwrap_or_default();
        (pauses >= 2 || sessions.as_array().is_some_and(|s| s.len() >= 2)).then_some(())
    })
    .await;

    let (status, error) = service
        .call(Method::POST, "/harnesses/nope/retry", Some(json!({})))
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(code(&error), "unknown_harness");
    service.shutdown();
}
