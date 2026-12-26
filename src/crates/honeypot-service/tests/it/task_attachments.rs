//! Files attached to a task (spec §8): upload, list, download, delete.

use crate::common::*;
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
    let mut request = reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .post(url)
        .bearer_auth(&service.token)
        .body(body);
    if !content_type.is_empty() {
        request = request.header("content-type", content_type);
    }
    let response = request.send().await.unwrap();
    let status = response.status();
    let text = response.text().await.unwrap();
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn base(task: &str) -> String {
    format!("/projects/{PROJECT}/tasks/{task}/attachments")
}

async fn download(service: &Running, task: &str, file: &str) -> reqwest::Response {
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(service.url(&format!("{}/{file}", base(task))))
        .bearer_auth(&service.token)
        .send()
        .await
        .unwrap()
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
    let response = download(&service, &task, "capture-1.png").await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-type"], "image/png");
    assert!(!response.headers().contains_key("content-disposition"));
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

    // Without an image content type, a name is required, and it cannot be an image's.
    for (query, content_type) in [
        ("", "image/svg+xml"),
        ("", ""),
        ("?name=%20", "text/plain"),
        ("?name=a.png", "application/octet-stream"),
        ("?name=a.JPG", ""),
        ("?name=a.jpeg", "text/plain"),
        ("?name=a.gif", "text/plain"),
        ("?name=a.webp", "text/plain"),
        ("?name=.env", "text/plain"),
        ("?name=a..md", "text/plain"),
        ("?name=notes.", "text/plain"),
        ("?name=con", "text/plain"),
        ("?name=NUL.txt", "text/plain"),
        ("?name=prn.tar.gz", "text/plain"),
        ("?name=aux.md", "text/plain"),
        ("?name=com1", "text/plain"),
        ("?name=Lpt9.csv", "text/plain"),
        ("?name=con.png", "image/png"),
    ] {
        let (status, error) = upload(&service, &task, query, content_type, vec![1]).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{query}: {error}");
        assert_eq!(
            error["error"]["code"], "invalid_attachment_name",
            "{query} {content_type}"
        );
    }
    // Not device names.
    for name in ["console.md", "com0", "lpt10.txt"] {
        let query = format!("?name={name}");
        let (status, error) = upload(&service, &task, &query, "", vec![1]).await;
        assert_eq!(status, StatusCode::CREATED, "{name}: {error}");
    }
    // The same limits for any file.
    let (status, error) = upload(&service, &task, "?name=e.md", "text/markdown", vec![]).await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{error}");
    assert_eq!(error["error"]["code"], "empty_attachment");
    let too_big = vec![0u8; 20 * 1024 * 1024 + 1];
    let (status, error) = upload(&service, &task, "?name=big.pdf", "", too_big).await;
    assert_eq!(status, StatusCode::PAYLOAD_TOO_LARGE, "{error}");
    let (status, _) = upload(&service, &task, "?name=b.md", "", vec![1]).await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, error) = upload(&service, &task, "?name=b.md", "", vec![2]).await;
    assert_eq!(status, StatusCode::CONFLICT, "{error}");
    assert_eq!(error["error"]["code"], "attachment_exists");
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
    for file in [
        "..%2Fsecret.png",
        "..%5Csecret",
        "sub%2Fb.md",
        "a..b",
        ".hidden",
        "nul",
        "C%3Ab.md",
        "missing.md",
    ] {
        for method in [reqwest::Method::GET, reqwest::Method::DELETE] {
            let (status, error) = service
                .call(method.clone(), &format!("{}/{file}", base(&task)), None)
                .await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{method} {file}: {error}");
            assert_eq!(error["error"]["code"], "unknown_attachment", "{file}");
        }
    }
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn any_file_can_be_attached() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Specs").await;

    let cases = [
        ("spec.md", "text/markdown", "text/markdown"),
        ("notes.TXT", "text/plain", "text/plain"),
        ("data.csv", "", "text/csv"),
        ("conf.json", "application/json", "application/json"),
        ("doc.pdf", "application/pdf", "application/pdf"),
        (
            "brief.docx",
            "application/x-word",
            "application/octet-stream",
        ),
        ("page.html", "text/html", "application/octet-stream"),
        ("LICENSE", "", "application/octet-stream"),
    ];
    for (name, content_type, media_type) in cases {
        let query = format!("?name={name}");
        let (status, view) = upload(&service, &task, &query, content_type, b"<b>x".to_vec()).await;
        assert_eq!(status, StatusCode::CREATED, "{name}: {view}");
        assert_eq!(view["file"], name);
        assert_eq!(view["path"], format!("attachments/{name}"));
        assert_eq!(view["media_type"], media_type, "{name}");

        let response = download(&service, &task, name).await;
        assert_eq!(response.status(), StatusCode::OK, "{name}");
        assert_eq!(response.headers()["content-type"], media_type, "{name}");
        assert_eq!(response.headers()["x-content-type-options"], "nosniff");
        assert_eq!(response.headers()["content-disposition"], "attachment");
        assert_eq!(response.bytes().await.unwrap().as_ref(), b"<b>x");
    }
    // The name is cleaned as for images.
    let (status, view) = upload(
        &service,
        &task,
        "?name=..%2Fsub%2Fmy%20spec.md",
        "",
        vec![1],
    )
    .await;
    assert_eq!(status, StatusCode::CREATED, "{view}");
    assert_eq!(view["file"], "my-spec.md");

    let list = service.get(&base(&task)).await;
    let listed = list["attachments"].as_array().unwrap();
    assert_eq!(listed.len(), cases.len() + 1, "{list}");
    for (name, _, media_type) in cases {
        assert!(
            listed
                .iter()
                .any(|a| a["file"] == name && a["media_type"] == media_type),
            "{name}: {list}"
        );
    }

    // Every listed file can be deleted.
    for attachment in listed {
        let file = attachment["file"].as_str().unwrap();
        let (status, error) = service
            .call(
                reqwest::Method::DELETE,
                &format!("{}/{file}", base(&task)),
                None,
            )
            .await;
        assert_eq!(status, StatusCode::NO_CONTENT, "{file}: {error}");
    }
    let list = service.get(&base(&task)).await;
    assert!(list["attachments"].as_array().unwrap().is_empty(), "{list}");
    service.shutdown();
}

/// A picture that something the human wrote shows, wherever that is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_file_that_something_shows_stays() {
    let env = Env::new();
    let service = env.start();
    let task = service.new_task("Pictures").await;
    let at = format!("/tasks/{task}");
    let shows = |file: &str| format!("Like ![this](attachments/{file} \"title\")");
    for file in ["point", "back", "mine", "draft", "comment", "note", "alone"] {
        let name = format!("?name={file}.png");
        let (status, _) = upload(&service, &task, &name, "image/png", PNG.to_vec()).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    let point = |file| json!({ "text": shows(file) });
    service
        .post(&format!("{at}/points"), point("point.png"))
        .await;
    let back = service
        .post(&format!("{at}/points"), point("back.png"))
        .await;
    let back = format!("{at}/points/{}", back["id"]);
    let (status, _) = service.call(reqwest::Method::DELETE, &back, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let private = format!("{at}/private-points");
    let mine = service.post(&private, point("mine.png")).await;
    let mine = mine["id"].as_str().unwrap().to_owned();
    let draft = json!({
        "revision": 0, "message": shows("draft.png"),
        "comments": [{ "path": "a.rs", "text": shows("comment.png") }],
    });
    let path = format!("{at}/review-draft");
    let (status, error) = service.call(reqwest::Method::PUT, &path, Some(draft)).await;
    assert_eq!(status, StatusCode::OK, "{error}");

    let delete = async |file: &str| {
        let path = format!("{at}/attachments/{file}.png");
        service.call(reqwest::Method::DELETE, &path, None).await
    };
    for file in ["point", "back", "mine", "draft", "comment"] {
        let (status, error) = delete(file).await;
        assert_eq!(status, StatusCode::CONFLICT, "{file}: {error}");
        assert_eq!(error["error"]["code"], "attachment_in_point", "{file}");
    }
    let listed = service.get(&format!("{at}/attachments")).await;
    for file in listed["attachments"].as_array().unwrap() {
        let used = !["note", "alone"].contains(&file["id"].as_str().unwrap());
        assert_eq!(file["referenced"], used, "{file}");
    }
    assert_eq!(delete("alone").await.0, StatusCode::NO_CONTENT);
    let mine = format!("{at}/private-points/{mine}");
    let (status, _) = service.call(reqwest::Method::DELETE, &mine, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(delete("mine").await.0, StatusCode::NO_CONTENT);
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
