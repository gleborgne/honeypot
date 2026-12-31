//! The remarks on a document: written one by one, sent to its author in one message.

use crate::common::*;
use crate::document_answers::{again, heard};
use crate::documents::{Setup, audit, start};
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

async fn call(s: &Setup, method: Method, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    s.service.call(method, path, body).await
}

async fn add(s: &Setup, quote: &str, text: &str) -> Value {
    let body = json!({
        "version": 1, "quote": quote, "text": text,
        "places": [{ "block": 1, "start": 0, "text": quote }],
    });
    let path = format!("{}/audit/remarks", s.documents);
    let (status, remark) = call(s, Method::POST, &path, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED, "{remark}");
    remark
}

async fn list(service: &Running, task: &str) -> Vec<Value> {
    let remarks = service.get(&format!("/tasks/{task}/remarks")).await;
    remarks.as_array().unwrap().clone()
}

async fn send(s: &Setup, ids: &[&Value], message: Option<&str>) -> (StatusCode, Value) {
    let path = format!("{}/audit/remarks/send", s.documents);
    let body = json!({ "ids": ids, "message": message });
    call(s, Method::POST, &path, Some(body)).await
}

fn code(error: &Value) -> &str {
    error["error"]["code"].as_str().unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remarks_wait_then_leave_in_one_message() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;

    let one = add(&s, "An index is missing.", "  Which table?  ").await;
    let two = add(&s, "Compress them.", "Not the logo.").await;
    let gone = add(&s, "Audit", "Useless words.").await;
    assert_eq!(one["text"], "Which table?");
    assert_eq!(one["places"][0]["block"], 1);

    let path = |id: &Value| format!("/tasks/{}/remarks/{}", s.task, id.as_str().unwrap());
    let body = Some(json!({ "text": "Which tables?" }));
    let (status, edited) = call(&s, Method::PUT, &path(&one["id"]), body).await;
    assert_eq!(
        (status, &edited["text"]),
        (StatusCode::OK, &json!("Which tables?"))
    );
    let (status, _) = call(&s, Method::DELETE, &path(&gone["id"]), None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, error) = call(&s, Method::DELETE, &path(&gone["id"]), None).await;
    assert_eq!(
        (status, code(&error)),
        (StatusCode::NOT_FOUND, "unknown_remark")
    );

    // Nothing left yet, and no agent reads them.
    assert_eq!(heard(&lead, "Which tables?"), 0);
    let read = lead.ok("read_document", json!({ "name": "audit" })).await;
    assert!(!read.to_string().contains("Which tables?"), "{read}");

    let ids = [&two["id"], &one["id"]];
    let (status, sent) = send(&s, &ids, Some("Good work.")).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    assert!(sent["to"].is_object(), "{sent}");
    assert!(list(&s.service, &s.task).await.is_empty());
    lead.end_turn();
    wait_for("the remarks reach the author", || async {
        (heard(&lead, "Which tables?") == 1).then_some(())
    })
    .await;
    let prompts = lead.prompts();
    let got = prompts
        .iter()
        .find(|p| p.contains("Which tables?"))
        .unwrap();
    // The order the human reads them in, each with its passage.
    let words = [
        "Good work.",
        "> Compress them.",
        "Not the logo.",
        "> An index is missing.",
        "Which tables?",
    ];
    let at: Vec<usize> = words.iter().map(|w| got.find(w).expect(w)).collect();
    assert!(at.is_sorted(), "{got}");
    assert!(!got.contains("Useless words."));

    // Pressed twice: they leave once.
    let (status, error) = send(&s, &ids, None).await;
    assert_eq!(
        (status, code(&error)),
        (StatusCode::CONFLICT, "remarks_changed")
    );
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_remark_needs_words_a_passage_and_a_version() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let path = format!("{}/audit/remarks", s.documents);
    for (version, quote, text) in [
        (1, "Compress them.", "  "),
        (1, " ", "Why?"),
        (7, "Compress them.", "Why?"),
        (0, "Compress them.", "Why?"),
    ] {
        let body = json!({ "version": version, "quote": quote, "text": text, "places": [] });
        let (status, error) = call(&s, Method::POST, &path, Some(body)).await;
        assert!(status.is_client_error(), "{status} {error}");
    }
    assert!(list(&s.service, &s.task).await.is_empty());
    let (status, error) = send(&s, &[], None).await;
    assert!(status.is_client_error());
    assert_eq!(code(&error), "invalid_remark");
    s.service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn remarks_outlive_a_stop_and_wake_a_finished_author() {
    let env = Env::no_repo();
    let mut s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    lead.ok("complete_step", json!({ "summary": "All good." }))
        .await;
    lead.end_turn();
    s.service.wait_for_status(&s.run, "succeeded").await;
    let remark = add(&s, "Compress them.", "Not the logo.").await;

    s.service.shutdown();
    s.service = again(&env, &s.puppets);
    assert_eq!(
        list(&s.service, &s.task).await,
        std::slice::from_ref(&remark)
    );

    let (status, sent) = send(&s, &[&remark["id"]], None).await;
    assert_eq!(status, StatusCode::OK, "{sent}");
    wait_for("the author wakes up", || async {
        let heard = |p: &String| p.contains("Not the logo.");
        s.puppets.all_prompts().iter().any(heard).then_some(())
    })
    .await;
    assert!(list(&s.service, &s.task).await.is_empty());
    s.service.shutdown();
}
