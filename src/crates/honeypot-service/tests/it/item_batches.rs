//! `update_items`: several items in one call, each with the rules of `update_item`.

use crate::common::*;
use crate::documents::{audit, start};
use serde_json::{Value, json};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn several_items_are_updated_at_once_and_each_refusal_is_said() {
    let env = Env::no_repo();
    let s = start(&env).await;
    let lead = s.puppets.wait("lead", 0).await;
    lead.ok("publish_document", audit()).await;
    let points = format!("/tasks/{}/points", s.task);
    let body = json!({ "text": "The menu is slow", "review": false, "replaces": null });
    s.service.post(&points, body).await;
    let path = format!("/tasks/{}", s.task);
    let point = s.service.get(&path).await["points"][0]["id"]
        .as_u64()
        .unwrap();
    let send = json!({ "ids": [point] });
    s.service.post(&format!("{points}/send"), send).await;
    crate::points_sending::wait_state(&s, point, "doing").await;
    let point = format!("task-points#{point}");

    let changes = json!({ "items": [
        { "id": "audit#F1", "status": "done", "note": "Index added." },
        { "id": "audit#F9", "status": "doing" },
        { "id": "F2", "status": "doing" },
        // A done item needs its proof.
        { "id": "audit#F2", "status": "done" },
        { "id": "audit#f2", "status": "doing" },
        { "id": point, "status": "doing" },
    ] });
    let answer = lead.ok("update_items", changes).await;
    assert_eq!(
        answer["updated"],
        json!(["audit#F1", "audit#f2", point]),
        "{answer}"
    );
    let refused: Vec<&str> = answer["refused"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            assert!(!r["reason"].as_str().unwrap().is_empty(), "{answer}");
            r["id"].as_str().unwrap()
        })
        .collect();
    assert_eq!(refused, ["audit#F9", "F2", "audit#F2"]);

    let document = s.service.get(&format!("{}/audit", s.documents)).await;
    assert_eq!(document["items"][0]["status"], "done", "{document}");
    assert_eq!(document["items"][1]["status"], "doing", "{document}");
    let task = s.service.get(&path).await;
    assert_eq!(task["points"][0]["item"]["status"], "doing", "{task}");

    lead.refused("update_items", json!({ "items": [] })).await;
    let change = json!({ "id": "audit#F1", "status": "doing" });
    let many: Vec<Value> = vec![change; 51];
    let error = lead.refused("update_items", json!({ "items": many })).await;
    assert!(error.contains("50"), "{error}");
    s.service.shutdown();
}
