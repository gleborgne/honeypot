//! Images pasted into a task description (spec §8): upload, list, download, delete.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use reqwest::StatusCode;
use serde_json::{Value, json};

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

async fn upload(
    service: &Running,
    task: &str,
    query: &str,
    content_type: &str,
    body: Vec<u8>,
) -> (StatusCode, Value) {
    let url = service.url(&format!(
        "/projects/{PROJECT}/tasks/{task}/attachments{query}"
    ));
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(url)
        .bearer_auth(&service.token)
        .header("content-type", content_type)
        .body(body)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn base(task: &str) -> String {
    format!("/projects/{PROJECT}/tasks/{task}/attachments")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn upload_list_get_delete() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Review feedback").await;

    // Default names: capture-<n>.<ext>, the next free n.
    let (status, first) = upload(&service, &task, "", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::CREATED, "{first}");
    assert_eq!(first["file"], "capture-1.png");
    assert_eq!(first["path"], "attachments/capture-1.png");
    assert_eq!(first["media_type"], "image/png");
    assert_eq!(first["size"], PNG.len());
    assert!(first["id"].is_string());
    let (_, second) = upload(&service, &task, "", "image/png", PNG.to_vec()).await;
    assert_eq!(second["file"], "capture-2.png");
    // A chosen name: the base name only.
    let (status, named) = upload(
        &service,
        &task,
        "?name=..%2Fsub%2Fheader.JPG",
        "image/jpeg",
        vec![1, 2],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{named}");
    assert_eq!(named["file"], "header.JPG");
    assert_eq!(named["media_type"], "image/jpeg");

    // Listing, with the referenced flag.
    service
        .call(
            reqwest::Method::PATCH,
            &format!("/projects/{PROJECT}/tasks/{task}"),
            Some(json!({ "description": "Look: ![capture 1](attachments/capture-1.png)" })),
        )
        .await;
    let list = service.get(&base(&task)).await;
    let files: Vec<(&str, bool)> = list["attachments"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| {
            (
                a["file"].as_str().unwrap(),
                a["referenced"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        files,
        vec![
            ("capture-1.png", true),
            ("capture-2.png", false),
            ("header.JPG", false)
        ]
    );

    // The bytes come back with their content type.
    let response = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(service.url(&format!("{}/capture-1.png", base(&task))))
        .bearer_auth(&service.token)
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/png");
    assert_eq!(response.bytes().await.unwrap().as_ref(), PNG);

    // Delete.
    let delete = format!("{}/capture-2.png", base(&task));
    let (status, _) = service.call(reqwest::Method::DELETE, &delete, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, error) = service.call(reqwest::Method::DELETE, &delete, None).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    assert_eq!(
        service.get(&base(&task)).await["attachments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    // The free number is reused.
    let (_, again) = upload(&service, &task, "", "image/png", PNG.to_vec()).await;
    assert_eq!(again["file"], "capture-2.png");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn refusals() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Refusals").await;

    let (status, _) = upload(&service, &task, "?name=a.png", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, error) = upload(&service, &task, "?name=a.png", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(error["error"]["code"], "attachment_exists");

    let (status, error) = upload(&service, &task, "", "image/svg+xml", vec![1]).await;
    assert_eq!(status, StatusCode::UNSUPPORTED_MEDIA_TYPE, "{error}");
    let (status, error) = upload(&service, &task, "?name=a.gif", "image/png", vec![1]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error["error"]["code"], "invalid_attachment_name");
    let (status, _) = upload(&service, &task, "?name=.png", "image/png", vec![1]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let too_big = vec![0u8; 20 * 1024 * 1024 + 1];
    let (status, error) = upload(&service, &task, "", "image/png", too_big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{error}");

    let (status, error) = upload(&service, "nope", "", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::NOT_FOUND, "{error}");
    let (status, _) = service
        .call(reqwest::Method::GET, &base("nope"), None)
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _) = service
        .call(
            reqwest::Method::GET,
            &format!("{}/..%2Fsecret.png", base(&task)),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_closed_task_refuses_uploads_and_deletes() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Closed").await;
    let (status, _) = upload(&service, &task, "", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::CREATED);
    service
        .post(
            &format!("/projects/{PROJECT}/tasks/{task}/close"),
            json!({}),
        )
        .await;

    let (status, error) = upload(&service, &task, "", "image/png", PNG.to_vec()).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "task_closed");
    let (status, error) = service
        .call(
            reqwest::Method::DELETE,
            &format!("{}/capture-1.png", base(&task)),
            None,
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "task_closed");
    // Reading still works.
    assert_eq!(
        service.get(&base(&task)).await["attachments"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    service.shutdown();
}
