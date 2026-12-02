//! Task proposals from agents (`propose_task`): journaled, listed in the inbox, accepted
//! (with edits) or dismissed. Fake harness only.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const SCRIPT: &str = r#"
turns:
  - events:
      - { type: tool_call, id: p1, name: propose_task, input: { title: "Add a farewell", description: "Say goodbye.", success_criteria: ["bye is printed"] } }
      - { type: tool_call, id: p2, name: propose_task, input: { title: "Remove dead code" } }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
"#;

async fn proposals(service: &Running) -> Vec<Value> {
    service.get("/inbox").await["proposals"]
        .as_array()
        .unwrap()
        .clone()
}

/// Starts a run whose agent proposes two tasks; waits until both are listed.
async fn two_proposals(service: &Running) -> Vec<Value> {
    let task = service.new_task("Parent task").await;
    service.run(&task).await;
    wait_for("two proposals", || async {
        let list = proposals(service).await;
        (list.len() == 2).then_some(list)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proposals_are_listed_with_their_origin() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(SCRIPT));
    let list = two_proposals(&service).await;

    assert_eq!(list[0]["project"], PROJECT);
    assert_eq!(list[0]["proposal"]["title"], "Add a farewell");
    assert_eq!(list[0]["proposal"]["proposed_by"], "fake-analyst");
    assert_eq!(list[0]["proposal"]["step"], "spec");
    assert!(list[0]["execution"].is_string());
    assert_eq!(list[0]["task_title"], "Parent task");
    assert_eq!(list[0]["project_name"], "Demo");
    assert_eq!(list[1]["proposal"]["title"], "Remove dead code");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn accept_creates_the_task_and_dismiss_drops_the_proposal() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(SCRIPT));
    let list = two_proposals(&service).await;
    let first = list[0]["id"].as_str().unwrap().to_owned();
    let second = list[1]["id"].as_str().unwrap().to_owned();

    // Accept the first one, editing its title.
    let created = service
        .post(
            &format!("/proposals/{first}/accept"),
            json!({ "title": "Add a polite farewell" }),
        )
        .await;
    let task = created["task"].as_str().unwrap();
    let detail = service
        .get(&format!("/projects/{PROJECT}/tasks/{task}"))
        .await;
    assert_eq!(detail["title"], "Add a polite farewell");
    assert_eq!(detail["description"], "Say goodbye.");
    assert_eq!(detail["success_criteria"], json!(["bye is printed"]));

    // Dismiss the second one: no task is created.
    let (status, _) = service
        .call(Method::POST, &format!("/proposals/{second}/dismiss"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(proposals(&service).await.is_empty());

    // Both are gone: a second answer is refused.
    for path in [
        format!("/proposals/{first}/accept"),
        format!("/proposals/{second}/dismiss"),
    ] {
        let (status, error) = service.call(Method::POST, &path, None).await;
        assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
        assert_eq!(error["error"]["code"], "unknown_proposal");
    }
    let tasks = service.get(&format!("/projects/{PROJECT}/tasks")).await;
    let titles: Vec<&str> = tasks
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["title"].as_str().unwrap())
        .collect();
    assert!(titles.contains(&"Add a polite farewell"));
    assert!(!titles.contains(&"Remove dead code"));
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn proposals_survive_a_restart() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(SCRIPT));
    let list = two_proposals(&service).await;
    let first = list[0]["id"].as_str().unwrap().to_owned();
    service
        .post(&format!("/proposals/{first}/dismiss"), json!({}))
        .await;
    service.crash();

    let service = Running::start(env.config_with_script(SCRIPT));
    let list = proposals(&service).await;
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0]["proposal"]["title"], "Remove dead code");
    service.shutdown();
}
