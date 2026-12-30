//! Human messages to running agents and free chats, through the API (§6 "Mode chat", §9).

use crate::common::*;
use futures_util::StreamExt;
use honeypot_harness::ImageInput;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};
use tokio_tungstenite::connect_async;
use tokio_tungstenite::tungstenite::Message;

/// The agent (and the chat) asks to run a command, then writes the plan; a message gets
/// the second turn.
const SCRIPT: &str = r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "npm test" } }
      - { type: message, text: "Plan written." }
      - { type: tool_call, id: t1, name: write_artifact, input: { name: plan.md, content: "1. Print hello" } }
  - events:
      - { type: message, text: "Got your message." }
"#;

const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

fn image(media_type: &str, data: &[u8]) -> Value {
    let image = ImageInput {
        media_type: media_type.into(),
        data: data.to_vec(),
    };
    json!({ "media_type": media_type, "data": image.base64() })
}

async fn raw_get(service: &Running, path: &str) -> (StatusCode, String, Vec<u8>) {
    let response = reqwest::Client::new()
        .get(service.url(path))
        .bearer_auth(&service.token)
        .send()
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get("content-type")
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    (
        status,
        content_type,
        response.bytes().await.unwrap().to_vec(),
    )
}

async fn expect_error(service: &Running, path: &str, body: Value, status: StatusCode, code: &str) {
    let (got, error) = service.call(Method::POST, path, Some(body)).await;
    assert_eq!(got, status, "{path}: {error}");
    assert_eq!(error["error"]["code"], code, "{error}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_running_agent_reads_the_human_and_reads_as_a_chat() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(SCRIPT));
    let task = service.new_task("Chat with the agent").await;
    let execution = service.run(&task).await;
    let item = service.wait_for_inbox().await;
    assert_eq!(item["kind"], "permission");

    let sessions = service
        .get(&format!("/executions/{execution}/sessions"))
        .await;
    let session = &sessions[0];
    let agent = session["agent"].as_str().unwrap().to_owned();
    assert_eq!(session["name"], "fake-analyst");
    assert_eq!(session["live"]["accepts_images"], true);
    assert_eq!(session["live"]["queues_mid_turn"], false);

    let path = format!("/executions/{execution}/sessions/{agent}/messages");
    let sent = service
        .post(
            &path,
            json!({ "text": "See the screenshot.", "images": [image("image/png", PNG)] }),
        )
        .await;
    assert_eq!(sent["delivery"], "immediate");
    let file = sent["attachments"][0]["file"].as_str().unwrap().to_owned();
    let (status, content_type, bytes) = raw_get(
        &service,
        &format!("/executions/{execution}/attachments/{file}"),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(content_type, "image/png");
    assert_eq!(bytes, PNG);
    let (status, _, _) = raw_get(
        &service,
        &format!("/executions/{execution}/attachments/..%2Fevents.jsonl"),
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Refused messages: nothing is journaled.
    expect_error(
        &service,
        &path,
        json!({ "text": "  " }),
        StatusCode::UNPROCESSABLE_ENTITY,
        "empty_message",
    )
    .await;
    expect_error(
        &service,
        &path,
        json!({ "text": "x", "images": [image("image/bmp", PNG)] }),
        StatusCode::UNSUPPORTED_MEDIA_TYPE,
        "image_type_unsupported",
    )
    .await;
    let big = vec![0u8; honeypot_engine::messages::MAX_IMAGE_BYTES + 1];
    expect_error(
        &service,
        &path,
        json!({ "text": "x", "images": [image("image/png", &big)] }),
        StatusCode::PAYLOAD_TOO_LARGE,
        "image_too_large",
    )
    .await;
    expect_error(
        &service,
        &format!("/executions/{execution}/sessions/nobody-9/messages"),
        json!({ "text": "hi" }),
        StatusCode::NOT_FOUND,
        "unknown_agent",
    )
    .await;
    let unauthenticated = reqwest::Client::new()
        .post(service.url(&path))
        .json(&json!({ "text": "hi" }))
        .send()
        .await
        .unwrap();
    assert_eq!(unauthenticated.status(), StatusCode::UNAUTHORIZED);

    let request = item["request"].as_str().unwrap();
    service
        .post(
            &format!("/inbox/{request}/answer"),
            json!({ "decision": "allow_once" }),
        )
        .await;
    let review = service.wait_for_inbox().await;
    assert_eq!(review["kind"], "review");

    let transcript = service
        .get(&format!(
            "/executions/{execution}/sessions/{agent}/transcript"
        ))
        .await;
    assert!(transcript["live"].is_null());
    let entries = transcript["entries"].as_array().unwrap();
    let recent = service
        .get(&format!(
            "/executions/{execution}/sessions/{agent}/transcript?limit=1"
        ))
        .await;
    assert_eq!(recent["has_older"], true);
    let tail = recent["entries"].as_array().unwrap();
    assert!(!tail.is_empty() && tail.len() < entries.len());
    assert_eq!(tail, &entries[entries.len() - tail.len()..]);
    assert_eq!(recent["live"], transcript["live"]);
    let revision = recent["revision"].as_str().unwrap();
    let revalidated = service
        .get(&format!(
            "/executions/{execution}/sessions/{agent}/transcript?limit=1&known={revision}"
        ))
        .await;
    assert_eq!(revalidated["unchanged"], true);
    assert_eq!(revalidated["entries"], json!([]));
    assert_eq!(revalidated["live"], recent["live"]);
    assert_eq!(revalidated["has_older"], true);
    let kinds: Vec<&str> = entries
        .iter()
        .map(|e| e["kind"].as_str().unwrap())
        .collect();
    assert_eq!(kinds[0], "session_started");
    assert!(kinds.contains(&"permission"));
    let human = entries
        .iter()
        .find(|e| e["kind"] == "human_message")
        .unwrap();
    assert_eq!(human["text"], "See the screenshot.");
    assert_eq!(human["delivered"], true);
    assert_eq!(human["attachments"].as_array().unwrap().len(), 1);
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "agent_message" && e["text"] == "Got your message.")
    );
    assert_eq!(
        entries
            .iter()
            .filter(|e| e["kind"] == "human_message")
            .count(),
        1,
        "refused messages are not journaled"
    );

    // The agent is done: it takes the conversation up again, and its run stays over.
    let sent = service.post(&path, json!({ "text": "late" })).await;
    assert!(sent["id"].is_string(), "{sent}");
    wait_for("the late message read", || async {
        let session = service
            .get(&format!(
                "/executions/{execution}/sessions/{agent}/transcript"
            ))
            .await;
        let entries = session["entries"].as_array().unwrap();
        entries
            .iter()
            .any(|e| e["text"] == "late" && e["delivered"] == true)
            .then_some(())
    })
    .await;
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_free_chat_runs_in_the_project_home_folder() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(SCRIPT));
    service.new_task("Add the project").await;

    // No `chat` agent in the root folder: the harness must be chosen.
    let chats = format!("/projects/{PROJECT}/chats");
    expect_error(
        &service,
        &chats,
        json!({}),
        StatusCode::UNPROCESSABLE_ENTITY,
        "harness_required",
    )
    .await;
    let (status, chat) = service
        .call(
            Method::POST,
            &chats,
            Some(json!({ "harness": "fake", "model": "m1", "title": "Ideas" })),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{chat}");
    let id = chat["id"].as_str().unwrap().to_owned();
    assert_eq!(chat["agent"], "chat");
    assert!(chat["live"].is_null());
    assert_eq!(service.get(&chats).await[0]["messages"], 0);

    let url = format!(
        "ws://{}/api/v1/events?chat={id}&token={}",
        service.addr, service.token
    );
    let (mut socket, _) = connect_async(url).await.unwrap();

    let sent = service
        .post(
            &format!("/chats/{id}/messages"),
            json!({ "text": "Run the tests", "images": [image("image/png", PNG)] }),
        )
        .await;
    assert_eq!(sent["delivery"], "immediate");

    // The permission comes on the WebSocket; answer it through the chat route.
    let request = tokio::time::timeout(TIMEOUT, async {
        while let Some(message) = socket.next().await {
            let Message::Text(text) = message.unwrap() else {
                continue;
            };
            let frame: Value = serde_json::from_str(text.as_str()).unwrap();
            if frame["type"] == "chat_event" {
                assert_eq!(frame["chat"], id.as_str());
                let event = &frame["envelope"]["event"];
                if event["type"] == "permission_requested" {
                    return event["request"].as_str().unwrap().to_owned();
                }
            }
        }
        panic!("the stream closed early");
    })
    .await
    .unwrap();
    let (status, _) = service
        .call(
            Method::POST,
            &format!("/chats/{id}/requests/{request}/answer"),
            Some(json!({ "decision": "allow_once" })),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // The last lines of the turn may be written between two reads: wait until both tell the same.
    let (detail, listed) = wait_for("the chat turn end", || async {
        let detail = service.get(&format!("/chats/{id}")).await;
        let listed = service.get(&chats).await[0].clone();
        let settled = detail["live"]["busy"] == false
            && detail["last_activity"] == listed["last_activity"]
            && detail["messages"] == listed["messages"];
        settled.then_some((detail, listed))
    })
    .await;
    assert_eq!(detail["title"], "Ideas");
    // The list follows what was written since it was last read.
    assert_ne!(listed["messages"], 0);
    for field in ["settings", "context", "quota"] {
        assert_eq!(listed[field], detail[field], "{field}");
    }
    assert_eq!(detail["harness"], "fake");
    assert!(detail["home"].as_str().unwrap().ends_with(PROJECT));
    let entries = detail["entries"].as_array().unwrap();
    assert!(
        entries
            .iter()
            .any(|e| e["kind"] == "agent_message" && e["text"] == "Plan written.")
    );
    let file = entries
        .iter()
        .find(|e| e["kind"] == "human_message")
        .unwrap()["attachments"][0]["file"]
        .as_str()
        .unwrap()
        .to_owned();
    let (status, content_type, bytes) =
        raw_get(&service, &format!("/chats/{id}/attachments/{file}")).await;
    assert_eq!(
        (status, content_type.as_str()),
        (StatusCode::OK, "image/png")
    );
    assert_eq!(bytes, PNG);

    let list = service.get(&chats).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    assert_eq!(list[0]["messages"], 2);

    // Stopped, the chat resumes on the next message.
    let (status, _) = service
        .call(Method::POST, &format!("/chats/{id}/stop"), None)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    wait_for("the chat to stop", || async {
        service.get(&format!("/chats/{id}")).await["live"]
            .is_null()
            .then_some(())
    })
    .await;
    expect_error(
        &service,
        "/chats/nope/messages",
        json!({ "text": "hi" }),
        StatusCode::NOT_FOUND,
        "unknown_chat",
    )
    .await;
    service.shutdown();
}
