//! What the screens do on a task without naming a project (§8): start, plan, order, close,
//! images, dependencies; and the live part of a task view.

use std::sync::Arc;

use crate::common::puppet::Puppets;
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: fake-analyst
"#;

fn puppet_service(env: &Env) -> (Running, Puppets) {
    std::fs::write(env.root.join("orchestrations/solo.yaml"), SOLO).unwrap();
    let puppets = Puppets::default();
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    (Running::start(config), puppets)
}

async fn new_task(service: &Running, title: &str, projects: Value) -> String {
    let task = service
        .post("/tasks", json!({ "title": title, "projects": projects }))
        .await;
    task["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_task_without_project_is_prepared_then_linked_and_started() {
    let env = Env::new();
    let (service, puppets) = puppet_service(&env);
    service.post("/projects", json!({ "id": PROJECT })).await;
    let task = new_task(&service, "Sort the sessions", json!([])).await;
    let other = new_task(&service, "Another one", json!([PROJECT])).await;
    let at = format!("/tasks/{task}");

    // Images, dependencies and the order of the list need no project.
    let image = reqwest::Client::new()
        .post(service.url(&format!("{at}/attachments?name=before.png")))
        .bearer_auth(&service.token)
        .header("Content-Type", "image/png")
        .body(vec![1, 2, 3])
        .send()
        .await
        .unwrap();
    assert_eq!(image.status(), StatusCode::CREATED);
    let images = service.get(&format!("{at}/attachments")).await;
    assert_eq!(images["attachments"][0]["file"], "before.png");
    let dependency = format!("{at}/dependencies/{other}");
    let (status, view) = service.call(Method::PUT, &dependency, None).await;
    assert_eq!((status, &view["blocked"]), (StatusCode::OK, &json!(true)));
    let (status, _) = service.call(Method::DELETE, &dependency, None).await;
    assert_eq!(status, StatusCode::OK);
    let order = json!({ "tasks": [task, other] });
    let (status, _) = service.call(Method::PUT, "/todo-order", Some(order)).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(service.get(&at).await["todo_rank"], 0);
    let bad = json!({ "tasks": ["nope"] });
    let (status, _) = service.call(Method::PUT, "/todo-order", Some(bad)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // A run needs the configuration of a project.
    let runs = format!("{at}/executions");
    let body = json!({ "orchestration": "solo" });
    let (_, refused) = service.call(Method::POST, &runs, Some(body.clone())).await;
    assert_eq!(refused["error"]["code"], "project_required");
    let link = json!({ "projects": [PROJECT] });
    service
        .call(Method::PUT, &format!("{at}/projects"), Some(link))
        .await;
    let run = service.post(&runs, body).await;
    let run = run["id"].as_str().unwrap();

    let agent = puppets.wait("fake-analyst", 0).await;
    assert!(!agent.prompts().is_empty());
    let view = service.get(&at).await;
    assert_eq!(
        (&view["agents"], &view["worktrees"], &view["doing"]),
        (&json!(1), &json!(1), &Value::Null)
    );
    // Its worktree, with who works there.
    let tree = &view["worktree_list"][0];
    assert_eq!(view["worktree_list"].as_array().unwrap().len(), 1);
    assert_eq!(tree["name"], Value::Null);
    assert_eq!(tree["branch"], json!(env.branch_of(run)));
    assert!(std::path::Path::new(tree["path"].as_str().unwrap()).is_dir());
    assert_eq!(tree["agents"].as_array().unwrap().len(), 1, "{tree}");
    agent
        .ok(
            "report_progress",
            json!({ "current": 2, "total": 4, "step": "Fix the order" }),
        )
        .await;
    let doing = service.get(&at).await["doing"].clone();
    assert_eq!(doing["text"], "Fix the order");
    assert_eq!(doing["execution"], run);

    agent.end_turn();
    service.wait_for_status(run, "succeeded").await;
    let view = service.get(&at).await;
    assert_eq!((&view["agents"], &view["doing"]), (&json!(0), &Value::Null));
    let closed = service.post(&format!("{at}/close"), json!({})).await;
    assert_eq!(closed["task"]["worktrees"], 0);
    assert_eq!(closed["task"]["worktree_list"], json!([]));
    // Its branch is still known, to find the task by.
    assert_eq!(closed["task"]["branches"], json!([env.branch_of(run)]));
    let opened = service.post(&format!("{at}/reopen"), json!({})).await;
    assert_eq!(opened["closed_at"], Value::Null);
}
