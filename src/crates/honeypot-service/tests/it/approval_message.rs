//! Words and pictures sent with a review, through the local API and the fake harness.

use honeypot_core::{Actor, ExecutionEvent};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::*;

fn messages(env: &Env, run: &str) -> Vec<(String, usize)> {
    let path = env.folder_of(run).run_events(&run.into());
    honeypot_store::read_from::<ExecutionEvent>(path, 1)
        .unwrap()
        .into_iter()
        .filter_map(|line| match line.event {
            ExecutionEvent::HumanMessage {
                text,
                attachments,
                by: Actor::Human,
                ..
            } => Some((text, attachments.len())),
            _ => None,
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_final_approval_is_a_single_message_even_after_a_retry_and_restart() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Approve and write to the agent").await;
    let run = service.run(&task).await;
    let item = service.wait_for_inbox().await;
    let request = item["request"].as_str().unwrap();
    let body = json!({
        "kind": "approve",
        "comment": "Please write a changelog.",
        "images": [{ "media_type": "image/png", "data": "iVBORw0KGgo=" }]
    });
    let path = format!("/inbox/{request}/answer");
    let (status, error) = service.call(Method::POST, &path, Some(body.clone())).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{error}");
    let expected = vec![("Please write a changelog.".to_owned(), 1)];
    assert_eq!(messages(&env, &run), expected);
    let (_, retry) = service.call(Method::POST, &path, Some(body.clone())).await;
    assert_eq!(retry["error"]["code"], "already_answered");
    service.shutdown();

    let service = env.start();
    let (_, retry) = service.call(Method::POST, &path, Some(body)).await;
    assert_eq!(retry["error"]["code"], "already_answered");
    assert_eq!(messages(&env, &run), expected);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_blank_comment_leaves_the_conversation_alone() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Plain approval").await;
    let run = service.run(&task).await;
    let item = service.wait_for_inbox().await;
    let request = item["request"].as_str().unwrap();
    service
        .post(
            &format!("/executions/{run}/requests/{request}/answer"),
            json!({ "kind": "approve", "comment": " \n\t" }),
        )
        .await;
    service.wait_for_status(&run, "succeeded").await;
    assert!(messages(&env, &run).is_empty());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn approving_and_closing_reports_the_unsent_message_and_leaves_the_task_closed() {
    let env = Env::no_repo();
    let service = env.start();
    let task = service.new_task("Approve and close").await;
    let run = service.run(&task).await;
    let item = service.wait_for_inbox().await;
    let path = format!("/tasks/{task}/approve-and-close");
    let (status, error) = service
        .call(
            Method::POST,
            &path,
            Some(json!({ "request": item["request"], "message": "Thanks." })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "closed_review_message_unsent");
    assert!(messages(&env, &run).is_empty());
    assert!(service.get(&format!("/tasks/{task}")).await["closed_at"].is_string());
    service.shutdown();
}

const TWO_REVIEWS: &str = r#"
name: two-reviews
steps:
  - id: spec
    type: agent
    agent: fake-analyst
    input: task.md
    output: plan.md
  - { id: first, type: human_gate, kind: review, show: plan.md }
  - { id: last, type: human_gate, kind: review, show: human_feedback.md }
"#;

async fn launch(env: &Env, name: &str, recipe: &str) -> (Running, String, String, Value) {
    std::fs::write(env.root.join(format!("orchestrations/{name}.yaml")), recipe).unwrap();
    let service = env.start();
    let task = service.new_task(name).await;
    service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/executions"),
            json!({ "orchestration": name, "mode": "worktree" }),
        )
        .await;
    let item = service.wait_for_inbox().await;
    let run = item["execution"].as_str().unwrap().to_owned();
    (service, task, run, item)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_intermediate_approval_passes_the_feedback_to_the_next_step() {
    let env = Env::no_repo();
    let (service, _, run, item) = launch(&env, "two-reviews", TWO_REVIEWS).await;
    let request = item["request"].as_str().unwrap();
    service
        .post(
            &format!("/inbox/{request}/answer"),
            json!({ "kind": "approve", "message": "Keep the original title." }),
        )
        .await;
    let next = service.wait_for_inbox().await;
    assert_eq!(next["step"], "last", "{next}");
    assert!(next.get("missing").is_none(), "{next}");
    let path = env
        .folder_of(&run)
        .run_artifacts(&run.as_str().into())
        .join("human_feedback.md");
    assert_eq!(
        std::fs::read_to_string(path).unwrap(),
        "# Human feedback\n\nKeep the original title.\n"
    );
    assert!(messages(&env, &run).is_empty());
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn when_no_agent_can_receive_the_message_the_approval_holds() {
    let env = Env::no_repo();
    let recipe = "name: review-only\nsteps:\n  - { id: last, type: human_gate, kind: review }\n";
    let (service, _, run, item) = launch(&env, "review-only", recipe).await;
    let request = item["request"].as_str().unwrap();
    let (status, error) = service
        .call(
            Method::POST,
            &format!("/inbox/{request}/answer"),
            Some(json!({ "kind": "approve", "comment": "Nobody can read this." })),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "approval_message_unsent");
    service.wait_for_status(&run, "succeeded").await;
    assert!(messages(&env, &run).is_empty());
    service.shutdown();
}
