//! Who answered a request: read from the journals, the phone included, however old they are.

use crate::common::*;
use honeypot_core::answered::DeviceRef;
use honeypot_core::{
    ChatId, ExecutionEvent, PermissionDecision, ProjectId, RequestId, SessionSettings,
};
use honeypot_store::EventLog;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

const ASKS: &str = "
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: rm -rf build } }
      - { type: message, text: Done. }
";

async fn new_chat(service: &Running) -> String {
    let path = format!("/projects/{PROJECT}/chats");
    let chat = service.post(&path, json!({ "harness": "fake" })).await;
    chat["id"].as_str().unwrap().to_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_old_answer_is_found_behind_many_newer_journals() {
    let env = Env::no_repo();
    let service = env.start();
    service.post("/projects", json!({ "id": PROJECT })).await;
    let project = ProjectId::from(PROJECT);
    let write = |chat: &str, event: ExecutionEvent| {
        let path = env.layout.chat_events(&project, &ChatId::from(chat));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let (mut log, _) = EventLog::open(path).unwrap();
        log.append(event).unwrap();
    };
    let answered = ExecutionEvent::PermissionAnswered {
        request: RequestId::from("old-request"),
        decision: PermissionDecision::AllowOnce,
        device: Some(DeviceRef {
            id: "d1".into(),
            name: "Pixel".into(),
        }),
    };
    write(&new_chat(&service).await, answered);
    // The files must not have the same time as the first one.
    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    for _ in 0..101 {
        let settings = ExecutionEvent::AgentSettingsChanged {
            step: "chat".into(),
            agent: "chat".into(),
            settings: SessionSettings::default(),
        };
        write(&new_chat(&service).await, settings);
    }
    let answer = service.get("/requests/old-request/answer").await;
    assert_eq!(answer["outcome"], "allowed", "{answer}");
    assert_eq!(answer["device"]["name"], "Pixel");
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_names_the_requests_that_still_wait() {
    let env = Env::no_repo();
    let service = Running::start(env.config_with_script(ASKS));
    service.post("/projects", json!({ "id": PROJECT })).await;
    let base = format!("/chats/{}", new_chat(&service).await);
    let view = service.get(&base).await;
    assert_eq!(view["waiting_requests"], json!([]), "{view}");
    let hi = json!({ "text": "Clean" });
    service.post(&format!("{base}/messages"), hi).await;
    let view = wait_for("the request of the chat", || async {
        let view = service.get(&base).await;
        (view["pending_permissions"] == 1).then_some(view)
    })
    .await;
    let request = view["waiting_requests"][0].as_str().unwrap().to_owned();
    let answer = format!("{base}/requests/{request}/answer");
    let body = json!({ "decision": "allow_once" });
    let (status, said) = service.call(Method::POST, &answer, Some(body)).await;
    assert_eq!(status, StatusCode::NO_CONTENT, "{said}");
    let view: Value = service.get(&base).await;
    assert_eq!(view["waiting_requests"], json!([]), "{view}");
    assert_eq!(view["pending_permissions"], 0);
    service.shutdown();
}
