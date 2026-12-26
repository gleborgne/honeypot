//! Lifecycle of an execution seen from the cockpit: resume an interrupted execution,
//! retry a paused quota, and what the execution view tells about its agents.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

/// Every agent turn exhausts the quota of the fake harness.
pub const QUOTA_SCRIPT: &str = r#"
turns:
  - events:
      - { type: message, text: "Starting." }
      - { type: quota_exhausted }
"#;

/// Writes the plan and ends; written to again, it works until it is stopped.
const WORKS_AGAIN_SCRIPT: &str = r#"
turns:
  - events:
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
resumed:
  - events: [{ type: message, text: "On it." }]
    hang: true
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
    // What the task changed last is that end, not its launch.
    wait_for("the end of the run in the task", || async {
        let run = service.get(&format!("/executions/{execution}")).await;
        let view = service.get(&format!("/tasks/{task}")).await;
        (view["updated_at"] == run["updated_at"]).then_some(())
    })
    .await;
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

/// The pending request of `execution`.
async fn request_of(service: &Running, execution: &str) -> String {
    wait_for("the request of the run", || async {
        let inbox = service.get("/inbox").await;
        let items = inbox["items"].as_array().unwrap();
        let item = items.iter().find(|i| i["execution"] == execution)?;
        Some(item["request"].as_str().unwrap().to_owned())
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_runs_work_side_by_side_in_a_task() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Two at once").await;
    let first = service.run(&task).await;
    service.wait_for_status(&first, "waiting_review").await;
    // The first one is not over: the second one starts all the same, in its own worktree.
    let second = service.run(&task).await;
    service.wait_for_status(&second, "waiting_review").await;
    assert_ne!(env.worktree_of(&first), env.worktree_of(&second));
    assert!(env.worktree_of(&first).is_dir() && env.worktree_of(&second).is_dir());

    // Both ask again after a restart.
    service.crash();
    let service = env.start();
    service.wait_for_status(&first, "waiting_review").await;
    service.wait_for_status(&second, "waiting_review").await;

    let detail = format!("/projects/{PROJECT}/tasks/{task}");
    assert_eq!(
        service.get(&detail).await["latest_execution"],
        second.as_str()
    );
    let approve = async |execution: &str| {
        let request = request_of(&service, execution).await;
        service
            .post(
                &format!("/inbox/{request}/answer"),
                json!({ "kind": "approve" }),
            )
            .await;
        service.wait_for_status(execution, "succeeded").await;
    };
    // The most recent one is over, the other still waits: so does the task.
    approve(&second).await;
    let view = service.get(&detail).await;
    assert_eq!(view["status"], "waiting_review", "{view}");
    assert_eq!(view["latest_execution"], first.as_str());
    let (status, error) = service
        .call(Method::POST, &format!("{detail}/close"), None)
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");

    approve(&first).await;
    let view = service.get(&detail).await;
    assert_eq!(view["column"], "done", "{view}");
    service.post(&format!("{detail}/close"), json!({})).await;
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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_review_is_held_while_its_agent_works_again() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(WORKS_AGAIN_SCRIPT));
    let task = service.new_task("Go on").await;
    let execution = service.run(&task).await;
    service.wait_for_status(&execution, "waiting_review").await;
    let asked = service.wait_for_inbox().await;
    assert_eq!(asked.get("agent_at_work"), None, "{asked}");

    let sessions = service
        .get(&format!("/executions/{execution}/sessions"))
        .await;
    let agent = sessions[0]["agent"].as_str().unwrap().to_owned();
    let session = format!("/executions/{execution}/sessions/{agent}");
    service
        .post(&format!("{session}/messages"), json!({ "text": "go on" }))
        .await;
    service.wait_for_status(&execution, "running").await;
    let held = service.wait_for_inbox().await;
    assert_eq!(held["request"], asked["request"], "the same request");
    assert_eq!(held["agent_at_work"], true, "{held}");
    let view = service.get(&format!("/tasks/{task}")).await;
    assert_eq!(view["column"], "in_progress", "{view}");

    // The human stops it: the review is for them again.
    wait_for("the turn to stop", || async {
        let path = format!("{session}/turn/stop");
        let (status, _) = service.call(Method::POST, &path, Some(json!({}))).await;
        status.is_success().then_some(())
    })
    .await;
    service.wait_for_status(&execution, "waiting_review").await;
    let again = service.wait_for_inbox().await;
    assert_eq!(again.get("agent_at_work"), None, "{again}");
    service.shutdown();
}
