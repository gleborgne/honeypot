//! What the documents ask the human to try: one list over all the tasks, and the answers.

use crate::common::*;
use crate::documents::{Setup, audit, start};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

fn trying(tries: Value) -> Value {
    let mut document = audit();
    document["tries"] = tries;
    document
}

fn slide(text: &str) -> Value {
    json!([
        { "id": "t1", "place": "phone", "text": text },
        { "id": "t2", "place": "computer", "text": "Open a long conversation: it is fast" },
    ])
}

async fn open(s: &Setup) -> Vec<String> {
    let all = s.service.get("/tries").await;
    let all = all.as_array().unwrap().iter();
    let mut ids: Vec<String> = all.map(|t| t["id"].as_str().unwrap().into()).collect();
    ids.sort();
    ids
}

async fn answer(s: &Setup, id: &str, body: Value) -> (StatusCode, Value) {
    let path = format!("{}/audit/tries/{id}/answer", s.documents);
    s.service.call(Method::POST, &path, Some(body)).await
}

async fn answered(s: &Setup, id: &str, body: Value) -> Value {
    let (status, said) = answer(s, id, body).await;
    assert_eq!(status, StatusCode::OK, "{said}");
    said
}

async fn points(s: &Setup) -> Vec<String> {
    let all = s.service.get(&format!("/tasks/{}/points", s.task)).await;
    let all = all.as_array().unwrap().iter();
    all.map(|p| p["text"].as_str().unwrap().into()).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_tries_of_a_document_are_listed_answered_and_undone() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    let many: Vec<Value> = (0..7)
        .map(|n| json!({ "id": format!("t{n}"), "place": "other", "text": "x" }))
        .collect();
    lead.refused("publish_document", trying(json!(many))).await;
    lead.ok("publish_document", trying(slide("Slide the tab")))
        .await;

    let all = s.service.get("/tries").await;
    let first = &all[0];
    assert_eq!(first["task"], json!(s.task), "{all}");
    assert_eq!(first["document"], "audit");
    assert!(first["task_title"].is_string() && first["asked_at"].is_string());

    // Fine, undone, then wrong: a point says what.
    answered(&s, "t1", json!({ "verdict": "ok" })).await;
    assert_eq!(open(&s).await, ["t2"]);
    answered(&s, "t1", json!({ "verdict": null })).await;
    assert_eq!(open(&s).await, ["t1", "t2"]);
    let wrong = json!({ "verdict": "ko", "note": " It jumps ", "text": "Slide the tab" });
    let said = answered(&s, "t1", wrong.clone()).await;
    assert_eq!(said["point"], 1);
    assert_eq!(answered(&s, "t1", wrong).await["point"], 1, "said twice");
    let made = points(&s).await;
    assert_eq!(made.len(), 1);
    assert!(
        made[0].contains("Slide the tab") && made[0].ends_with("\n\nIt jumps"),
        "{made:?}"
    );
    assert_eq!(open(&s).await, ["t2"]);
    answered(&s, "t1", json!({})).await;
    assert!(points(&s).await.is_empty(), "the point leaves with it");

    let (status, error) = answer(&s, "t9", json!({ "verdict": "ok" })).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(error["error"]["code"], "unknown_try");
    let other = json!({ "verdict": "ok", "text": "Press the tab" });
    let (status, error) = answer(&s, "t1", other).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "try_changed");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_new_version_keeps_what_was_tried_and_a_closed_task_its_tries() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", trying(slide("Slide the tab")))
        .await;
    answered(&s, "t1", json!({ "verdict": "ok" })).await;

    // Not said: they stay. Said in the same words: the answer stays. In others: to try again.
    let mut again = audit();
    again["content"] = json!("# Audit\n\n## F1 - Slow query\n\nMore.\n");
    lead.ok("publish_document", again).await;
    assert_eq!(open(&s).await, ["t2"]);
    lead.ok("publish_document", trying(slide("Slide the tab")))
        .await;
    assert_eq!(open(&s).await, ["t2"]);
    lead.ok("publish_document", trying(slide("Slide it twice")))
        .await;
    assert_eq!(open(&s).await, ["t1", "t2"]);

    let run = format!("/executions/{}/cancel", s.run);
    s.service.call(Method::POST, &run, None).await;
    let task = format!("/tasks/{}", s.task);
    wait_for("closed", || async {
        let close = format!("{task}/close");
        let (status, _) = s.service.call(Method::POST, &close, Some(json!({}))).await;
        status.is_success().then_some(())
    })
    .await;
    assert_eq!(open(&s).await, ["t1", "t2"]);
    answered(&s, "t2", json!({ "verdict": "ko" })).await;
    assert_eq!(points(&s).await.len(), 1);

    let (status, deleted) = s.service.call(Method::DELETE, &task, None).await;
    if !status.is_success() {
        let token = s.service.get(&format!("{task}/deletion")).await;
        let path = format!("{task}?confirm={}", token["token"].as_str().unwrap());
        let (status, error) = s.service.call(Method::DELETE, &path, None).await;
        assert!(status.is_success(), "{deleted} {error}");
    }
    assert!(open(&s).await.is_empty());
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_empty_list_takes_the_tries_back() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", trying(slide("Slide the tab")))
        .await;
    lead.ok("publish_document", trying(json!([]))).await;
    assert!(open(&s).await.is_empty());
    s.service.shutdown();
}
