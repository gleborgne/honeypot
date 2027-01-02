//! What the human does with a conversation through the API: the messages that wait, the running
//! turn, the settings. The rules themselves are tested in the engine.

use crate::common::*;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const SCRIPT: &str = "
turns:
  - events:
      - { type: message, text: Working. }
      - { type: context_use, tokens: 1200, window: 200000 }
      - { type: compacted, tokens_before: 150000, tokens_after: 9000 }
    hang: true
  - events: [{ type: message, text: Second. }]
    hang: true
commands:
  - { name: review, description: Reviews., hint: <branch> }
  - { name: compact }
";

async fn offers_commands(service: &Running, base: &str) {
    assert_eq!(
        service.get(&format!("{base}/commands")).await,
        json!([
            { "name": "review", "description": "Reviews.", "hint": "<branch>" },
            { "name": "compact" }
        ])
    );
}

/// The items of a conversation, oldest first.
async fn entries(service: &Running, read: &str) -> Vec<Value> {
    let view = service.get(read).await;
    view["entries"].as_array().unwrap().clone()
}

async fn said(service: &Running, read: &str, text: &str) {
    wait_for(text, || async {
        entries(service, read)
            .await
            .iter()
            .any(|e| e["text"] == text)
            .then_some(())
    })
    .await;
}

async fn kind_shows(service: &Running, read: &str, kind: &str) -> Value {
    wait_for(kind, || async {
        let entries = entries(service, read).await;
        entries.into_iter().find(|e| e["kind"] == kind)
    })
    .await
}

async fn send(service: &Running, base: &str, text: &str, hold: bool) -> String {
    let body = json!({ "text": text, "hold": hold });
    let sent = service.post(&format!("{base}/messages"), body).await;
    assert_eq!(
        sent["delivery"],
        if hold { "next_turn" } else { "immediate" }
    );
    sent["id"].as_str().unwrap().to_owned()
}

async fn ok(service: &Running, method: Method, path: &str, body: Option<Value>) {
    let (status, answer) = service.call(method, path, body).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{path}: {answer}");
}

async fn refused(
    service: &Running,
    method: Method,
    path: &str,
    body: Option<Value>,
    code: (StatusCode, &str),
) {
    let (status, answer) = service.call(method, path, body).await;
    assert_eq!(
        (status, answer["error"]["code"].as_str().unwrap()),
        code,
        "{path}"
    );
}

/// The human names the agent, while it works.
async fn renamed(service: &Running, task: &str, base: &str) {
    let path = format!("{base}/name");
    let name = |name: &str| Some(json!({ "name": name }));
    let (status, kept) = service
        .call(Method::PUT, &path, name(" Front  door "))
        .await;
    assert_eq!(
        (status, &kept),
        (StatusCode::OK, &json!({ "name": "Front door" }))
    );
    let runs = service.get(&format!("/tasks/{task}/agents")).await;
    assert!(
        runs.to_string().contains("\"label\":\"Front door\""),
        "{runs}"
    );
    refused(
        service,
        Method::PUT,
        &path,
        name("  "),
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_setting"),
    )
    .await;
}

/// The whole journey, the same for an agent and for a chat whose first turn runs. `read` is
/// where the conversation is read, `base` where its commands go.
async fn control(service: &Running, read: &str, base: &str) {
    said(service, read, "Working.").await;
    let compacted = kind_shows(service, read, "compacted").await;
    assert_eq!(compacted["tokens_before"], 150_000);
    assert_eq!(compacted["tokens_after"], 9000);
    let view = service.get(read).await;
    assert_eq!(view["controls"]["stop_turn"], true);
    assert_eq!(view["settings"], json!({}), "nothing chosen yet");
    assert_eq!(view["context"]["window"], 200_000);
    assert_eq!(view["live"]["busy"], true);
    assert_eq!(view["live"]["signed_out"], false);

    let a = send(service, base, "a", true).await;
    let b = send(service, base, "b", true).await;
    let at = |id: &str| format!("{base}/messages/{id}");
    let text = |text: &str| Some(json!({ "text": text }));
    ok(service, Method::PATCH, &at(&a), text("a2")).await;
    ok(service, Method::DELETE, &at(&b), None).await;
    let waiting: Vec<Value> = entries(service, read)
        .await
        .into_iter()
        .filter(|e| e["kind"] == "human_message" && e["delivered"] == false)
        .map(|e| e["text"].clone())
        .collect();
    assert_eq!(waiting, ["a2"]);

    ok(
        service,
        Method::POST,
        &format!("{base}/turn/stop"),
        Some(json!({})),
    )
    .await;
    kind_shows(service, read, "turn_stopped").await;
    refused(
        service,
        Method::POST,
        &format!("{base}/turn/stop"),
        Some(json!({})),
        (StatusCode::CONFLICT, "no_turn"),
    )
    .await;

    let change = json!({ "mode": "ask_all", "model": "large", "effort": "high" });
    let settings = format!("{base}/settings");
    let (status, chosen) = service
        .call(Method::PATCH, &settings, Some(change.clone()))
        .await;
    assert_eq!((status, &chosen), (StatusCode::OK, &change));
    refused(
        service,
        Method::PATCH,
        &settings,
        Some(json!({ "effort": "a lot" })),
        (StatusCode::UNPROCESSABLE_ENTITY, "invalid_setting"),
    )
    .await;

    ok(
        service,
        Method::POST,
        &format!("{}/now", at(&a)),
        Some(json!({})),
    )
    .await;
    said(service, read, "Second.").await;
    for id in [&a, &b] {
        refused(
            service,
            Method::PATCH,
            &at(id),
            text("late"),
            (StatusCode::CONFLICT, "message_delivered"),
        )
        .await;
    }
    let view = service.get(read).await;
    assert_eq!(view["settings"], change);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_is_controlled_and_keeps_its_settings() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(SCRIPT));
    service.new_task("Any").await;
    let chat = service
        .post(
            &format!("/projects/{PROJECT}/chats"),
            json!({ "harness": "fake" }),
        )
        .await;
    assert_eq!(chat["controls"]["access_mode"], true);
    let base = format!("/chats/{}", chat["id"].as_str().unwrap());
    // Before the first message already.
    offers_commands(&service, &base).await;
    send(&service, &base, "Hi", false).await;
    control(&service, &base, &base).await;
    service.shutdown();

    let service = env.start();
    let view = service.get(&base).await;
    assert_eq!(view["live"], Value::Null);
    assert_eq!(view["settings"]["mode"], "ask_all");
    assert_eq!(view["settings"]["model"], "large");
    let missing = "/chats/nope/turn/stop";
    refused(
        &service,
        Method::POST,
        missing,
        Some(json!({})),
        (StatusCode::NOT_FOUND, "unknown_chat"),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_is_controlled() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(SCRIPT));
    let task = service.new_task("Control the agent").await;
    let execution = service.run(&task).await;
    let sessions = format!("/executions/{execution}/sessions");
    let agent = wait_for("the session", || async {
        let sessions = service.get(&sessions).await;
        sessions[0]["agent"].as_str().map(str::to_owned)
    })
    .await;
    let base = format!("{sessions}/{agent}");
    renamed(&service, &task, &base).await;
    control(&service, &format!("{base}/transcript"), &base).await;
    offers_commands(&service, &base).await;
    refused(
        &service,
        Method::DELETE,
        "/executions/nope/sessions/a/messages/m",
        None,
        (StatusCode::NOT_FOUND, "unknown_execution"),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_with_full_access_says_so_without_a_choice() {
    for (delete, full) in [("allow", true), ("ask", false)] {
        let env = Env::no_repo();
        let agent = format!(
            "name: fake-analyst\nharness: fake\npermissions:\n  edit_files: allow\n  \
             run_commands: allow\n  network: allow\n  delete_files: {delete}\n  \
             git_push: allow\n"
        );
        std::fs::write(env.root.join("agents/fake-analyst.yaml"), agent).unwrap();
        let service = Running::start(env.config_with_script(SCRIPT));
        let task = service.new_task("Full access").await;
        let execution = service.run(&task).await;
        let path = format!("/executions/{execution}/sessions");
        let session = wait_for("the session", || async {
            service.get(&path).await.get(0).cloned()
        })
        .await;
        assert_eq!(session["full_access"], full);
        assert_eq!(session["settings"], json!({}));
        let agent = session["agent"].as_str().unwrap();
        let transcript = service.get(&format!("{path}/{agent}/transcript")).await;
        assert_eq!(transcript["full_access"], full);

        // Nobody works any more: its rights, its model and its effort are still there.
        service.shutdown();
        let service = env.start();
        let read = format!("{path}/{agent}/transcript");
        let rest = service.get(&read).await;
        assert_eq!(rest["live"], Value::Null);
        assert_eq!(rest["full_access"], full, "{rest}");
        assert_eq!(rest["next"], json!({ "model": null, "effort": null }));
        let change = json!({ "mode": "ask_all", "model": "large", "effort": "high" });
        let settings = format!("{path}/{agent}/settings");
        let (status, chosen) = service
            .call(Method::PATCH, &settings, Some(change.clone()))
            .await;
        assert_eq!((status, &chosen), (StatusCode::OK, &change));
        let rest = service.get(&read).await;
        assert_eq!(rest["settings"], change);
        assert_eq!(rest["next"], json!({ "model": "large", "effort": "high" }));
        service.shutdown();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_is_deleted_while_its_agent_works() {
    let env = Env::new();
    let service = Running::start(env.config_with_script(SCRIPT));
    service.new_task("Any").await;
    let chats = format!("/projects/{PROJECT}/chats");
    let chat = service.post(&chats, json!({ "harness": "fake" })).await;
    let id = chat["id"].as_str().unwrap().to_owned();
    let base = format!("/chats/{id}");
    send(&service, &base, "Hi", false).await;
    said(&service, &base, "Working.").await;
    let (status, _) = service.call(Method::DELETE, &base, None).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gone = (StatusCode::NOT_FOUND, "unknown_chat");
    refused(&service, Method::DELETE, &base, None, gone).await;
    service.shutdown();

    // It does not come back with the service.
    let service = env.start();
    let left = service.get(&chats).await;
    let left = left.as_array().unwrap();
    assert!(
        left.iter().all(|chat| chat["id"] != id.as_str()),
        "{left:?}"
    );
}

const TYPES: &str = r#"
turns:
  - events:
      - { type: message, text: "Ready." }
      - { type: message_delta, text: "A paragraph.\n\nHalf of" }
    hang: true
  - events:
      - { type: message, text: "A paragraph.\n\nHalf of another." }
    hang: true
"#;

/// The text of the agent, as a client reads it.
async fn agent_says(service: &Running, read: &str) -> Vec<(u64, String)> {
    let all = entries(service, read).await;
    let said = all.iter().filter(|e| e["kind"] == "agent_message");
    said.map(|e| {
        (
            e["seq"].as_u64().unwrap(),
            e["text"].as_str().unwrap().to_owned(),
        )
    })
    .collect()
}

/// The paragraph is the last entry, then the whole message takes its place.
async fn is_read_as_it_is_written(service: &Running, base: &str, read: &str) {
    let paragraph = wait_for("the paragraph", || async {
        let said = agent_says(service, read).await;
        (said.len() == 2).then(|| said[1].clone())
    })
    .await;
    assert_eq!(paragraph.1, "A paragraph.\n\n");
    let all = entries(service, read).await;
    let last = all.iter().map(|e| e["seq"].as_u64().unwrap()).max();
    assert_eq!(last, Some(paragraph.0));
    send(service, base, "Go on", false).await;
    said(service, read, "A paragraph.\n\nHalf of another.").await;
    assert_eq!(agent_says(service, read).await.len(), 2, "said once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn what_an_agent_writes_is_read_by_paragraphs() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(TYPES));
    let task = service.new_task("Write").await;
    let chat = service
        .post(
            &format!("/projects/{PROJECT}/chats"),
            json!({ "harness": "fake" }),
        )
        .await;
    let base = format!("/chats/{}", chat["id"].as_str().unwrap());
    send(&service, &base, "Go", false).await;
    is_read_as_it_is_written(&service, &base, &base).await;

    let execution = service.run(&task).await;
    let sessions = format!("/executions/{execution}/sessions");
    let agent = wait_for("the agent", || async {
        let sessions = service.get(&sessions).await;
        sessions[0]["agent"].as_str().map(str::to_owned)
    })
    .await;
    let base = format!("{sessions}/{agent}");
    let read = format!("{base}/transcript");
    wait_for("the paragraph of the run", || async {
        let transcript = service.get(&read).await;
        (transcript["typed"]["text"] == "A paragraph.\n\n"
            || transcript["typed"]["item"]["text"] == "A paragraph.\n\n")
            .then_some(())
    })
    .await;
    send(&service, &base, "Go on", false).await;
    said(&service, &read, "A paragraph.\n\nHalf of another.").await;
    assert!(service.get(&read).await["typed"].is_null());
    service.shutdown();
}
