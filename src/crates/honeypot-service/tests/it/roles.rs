//! The model of each role (spec §4): chosen once for the machine, used by the review, and left
//! aside, out loud, when its account cannot work.

use std::sync::Arc;

use crate::common::puppet::Puppets;
use crate::common::*;
use honeypot_core::HarnessKind;
use honeypot_engine::HarnessRegistry;
use honeypot_service::HarnessSetup;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const FLOW: &str = r#"
name: worked
steps:
  - { id: build, type: agent, agent: fake-analyst }
  - { id: look, type: human_gate, kind: review }
"#;

fn role<'a>(view: &'a Value, name: &str) -> &'a Value {
    let mut roles = view["roles"].as_array().unwrap().iter();
    roles.find(|r| r["role"] == name).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_role_is_saved_checked_and_kept_by_the_other_settings() {
    let env = Env::new();
    let service = env.start();
    let view = service.get("/roles").await;
    assert_eq!(view["roles"].as_array().unwrap().len(), 4);
    assert_eq!(role(&view, "reviewer")["choice"], Value::Null);

    // An account this machine does not have: kept, and said.
    let opus = json!({ "harness": "claude", "model": "opus" });
    let path = "/roles/reviewer";
    let (status, view) = service.call(Method::PUT, path, Some(opus.clone())).await;
    assert_eq!(status, StatusCode::OK, "{view}");
    let reviewer = role(&view, "reviewer");
    assert_eq!(reviewer["choice"], opus);
    assert_eq!(reviewer["fallback"]["reason"], "no_account", "{view}");
    let wrong = json!({ "harness": "claude", "model": "two words;" });
    let (status, error) = service.call(Method::PUT, path, Some(wrong)).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(error["error"]["code"], "invalid_role_model");

    // An app that knows nothing of the roles saves its settings.
    let mut settings = service.get("/settings").await["settings"].clone();
    settings.as_object_mut().unwrap().remove("roles");
    let (status, _) = service.call(Method::PUT, "/settings", Some(settings)).await;
    assert_eq!(status, StatusCode::OK);
    let view = service.get("/roles").await;
    assert_eq!(role(&view, "reviewer")["choice"], opus);
    let (_, view) = service.call(Method::PUT, path, Some(Value::Null)).await;
    assert_eq!(role(&view, "reviewer")["choice"], Value::Null);
    service.shutdown();
}

/// The limits on the tools of an agent file mean nothing on another harness: neither the role nor
/// a choice by hand takes them away.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_limits_of_a_reviewer_hold_whatever_the_human_chooses() {
    let env = Env::new();
    std::fs::write(env.root.join("orchestrations/worked.yaml"), FLOW).unwrap();
    let reviewer = "name: reviewer\nharness: fake\ntools: { allow: [] }\n";
    std::fs::write(env.root.join("agents/reviewer.yaml"), reviewer).unwrap();
    let puppets = Puppets::default();
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    registry.register(HarnessKind::Codex, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    let service = Running::start(config);
    let task = service.new_task("Greeting").await;
    let runs = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let run = service.post(&runs, json!({ "orchestration": "worked" }));
    let run = run.await["id"].as_str().unwrap().to_owned();
    let agent = puppets.wait("fake-analyst", 0).await;
    std::fs::write(env.worktree_of(&run).join("hello.txt"), "hello\n").unwrap();
    agent.end_turn();
    service.wait_for_status(&run, "waiting_review").await;
    let path = format!("/tasks/{task}/agent-review");

    let codex = json!({ "harness": "codex" });
    let (status, _) = service
        .call(Method::PUT, "/roles/reviewer", Some(codex.clone()))
        .await;
    assert_eq!(status, StatusCode::OK);
    let offer = service.get(&path).await;
    assert_eq!(offer["reviewer"]["harness"], "fake", "{offer}");
    assert_eq!(offer["fallback"]["reason"], "tool_limits");
    let models = offer["models"].as_array().unwrap();
    assert!(models.iter().all(|m| m["harness"] != "codex"), "{offer}");

    let asked = json!({ "model": codex });
    let (status, error) = service.call(Method::POST, &path, Some(asked)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "reviewer_tools");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_reviewer_can_be_of_another_provider_and_falls_back() {
    let env = Env::new();
    std::fs::write(env.root.join("orchestrations/worked.yaml"), FLOW).unwrap();
    let puppets = Puppets::default();
    let mut config = env.config();
    let mut registry = HarnessRegistry::new();
    registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
    registry.register(HarnessKind::Codex, Arc::new(puppets.clone()));
    config.harnesses = HarnessSetup::Custom(registry);
    let service = Running::start(config);
    let task = service.new_task("Greeting").await;
    let runs = format!("/projects/{PROJECT}/tasks/{task}/executions");
    let run = service.post(&runs, json!({ "orchestration": "worked" }));
    let run = run.await["id"].as_str().unwrap().to_owned();
    let agent = puppets.wait("fake-analyst", 0).await;
    std::fs::write(env.worktree_of(&run).join("hello.txt"), "hello\n").unwrap();
    agent.end_turn();
    service.wait_for_status(&run, "waiting_review").await;
    let path = format!("/tasks/{task}/agent-review");

    // The role is on an account that is not there: like the agent file, which is on Codex.
    let choice = json!({ "harness": "claude", "model": "opus" });
    let (_, view) = service
        .call(Method::PUT, "/roles/reviewer", Some(choice.clone()))
        .await;
    assert_eq!(role(&view, "reviewer")["fallback"]["reason"], "no_account");
    let offer = service.get(&path).await;
    assert_eq!(offer["reviewer"]["harness"], "codex", "{offer}");
    assert_eq!(offer["fallback"]["wanted"], choice);
    let review = service.post(&path, json!({})).await;
    assert_eq!(review["agent"]["harness"], "codex", "{review}");
    assert_eq!(review["fallback"]["wanted"], choice);
    puppets.wait("reviewer", 0).await;
    let (status, _) = service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::OK);

    // What the human asks for now wins over the role, and is refused rather than replaced.
    let asked = json!({ "model": { "harness": "codex", "model": "gpt-5" } });
    let review = service.post(&path, asked).await;
    assert_eq!(review["agent"]["model"], "gpt-5", "{review}");
    assert_eq!(review.get("fallback").unwrap_or(&Value::Null), &Value::Null);
    let (status, _) = service.call(Method::DELETE, &path, None).await;
    assert_eq!(status, StatusCode::OK);
    let asked = json!({ "model": choice });
    let (status, error) = service.call(Method::POST, &path, Some(asked)).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "no_reviewer");
    service.shutdown();
}
