//! A message with an id is done once: sent again, at the same time or after a crash, it gets the
//! same answer and does nothing more.

use std::path::Path;
use std::sync::Arc;

use honeypot_core::{
    Actor, Attachment, ChatId, EventEnvelope, ExecutionEvent, HarnessKind, MessageDelivery,
};
use honeypot_engine::HarnessRegistry;
use honeypot_harness::ImageInput;
use honeypot_service::HarnessSetup;
use honeypot_store::EventLog;
use reqwest::{Method, StatusCode};
use serde_json::{Value, json};

use crate::common::puppet::Puppets;
use crate::common::*;

const KEY: &str = "0123456789abcdef0123456789abcdef";
const PNG: &[u8] = &[0x89, b'P', b'N', b'G', 1, 2, 3];

fn picture(bytes: &[u8]) -> Value {
    let image = ImageInput {
        media_type: "image/png".into(),
        data: bytes.to_vec(),
    };
    json!({ "media_type": "image/png", "data": image.base64() })
}

/// The ids and the texts of what the human wrote.
fn written(journal: &Path) -> Vec<(String, String)> {
    let events = honeypot_store::read_from::<ExecutionEvent>(journal, 1).unwrap();
    let messages = events.into_iter().filter_map(|e| match e.event {
        ExecutionEvent::HumanMessage { id, text, .. } => Some((id, text)),
        _ => None,
    });
    messages.collect()
}

fn one(id: &str, text: &str) -> Vec<(String, String)> {
    vec![(id.to_owned(), text.to_owned())]
}

fn events(journal: &Path) -> Vec<EventEnvelope<ExecutionEvent>> {
    honeypot_store::read_from(journal, 1).unwrap()
}

/// What a service killed right after it wrote a message leaves behind.
fn left_by_a_crash(
    journal: &Path,
    (step, agent): (&str, &str),
    (id, text): (&str, &str),
    attachments: Vec<Attachment>,
    delivery: MessageDelivery,
) {
    let (mut log, _) = EventLog::<ExecutionEvent>::open(journal).unwrap();
    log.append(ExecutionEvent::HumanMessage {
        step: step.into(),
        agent: agent.into(),
        id: id.into(),
        text: text.into(),
        attachments,
        delivery,
        by: Actor::Human,
    })
    .unwrap();
}

/// A task whose only agent did its work: the run waits for the review.
async fn at_rest(service: &Running) -> (String, String) {
    let task = service.new_task("Written once").await;
    let run = service.run(&task).await;
    service.wait_for_status(&run, "waiting_review").await;
    (task, run)
}

async fn refused(service: &Running, path: &str, body: Value) -> (StatusCode, Value) {
    let (status, error) = service.call(Method::POST, path, Some(body)).await;
    (status, error["error"]["code"].clone())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_again_gets_the_same_answer_also_after_a_crash() {
    let env = Env::no_repo();
    let service = env.start();
    let (task, run) = at_rest(&service).await;
    let journal = env.folder_of(&run).run_events(&run.as_str().into());
    let to_agent = format!("/executions/{run}/sessions/fake-analyst-1/messages");
    let to_task = format!("/tasks/{task}/messages");

    let body = json!({ "text": "And the docs?", "images": [picture(PNG)], "id": KEY });
    let (a, b, c) = tokio::join!(
        service.post(&to_agent, body.clone()),
        service.post(&to_agent, body.clone()),
        service.post(&to_agent, body.clone()),
    );
    assert_eq!((&a, &a), (&b, &c));
    assert_eq!(a["id"], KEY);
    assert_eq!(written(&journal), one(KEY, "And the docs?"));
    // The other way to the same agent knows it too.
    let by_task = service.post(&to_task, body.clone()).await;
    assert_eq!(by_task["to"]["agent"], "fake-analyst-1");
    assert_eq!(by_task["attachments"], a["attachments"]);

    let reused = (StatusCode::CONFLICT, json!("key_reused"));
    for other in [
        json!({ "text": "Something else", "images": [picture(PNG)], "id": KEY }),
        json!({ "text": "And the docs?", "id": KEY }),
        json!({ "text": "And the docs?", "images": [picture(&[0x89, 9, 9, 9, 1, 2, 3])], "id": KEY }),
    ] {
        assert_eq!(refused(&service, &to_agent, other.clone()).await, reused);
        assert_eq!(refused(&service, &to_task, other).await, reused);
    }
    let bad = json!({ "text": "x", "id": "../../secret-0123456789" });
    let invalid = (
        StatusCode::UNPROCESSABLE_ENTITY,
        json!("invalid_message_id"),
    );
    assert_eq!(refused(&service, &to_agent, bad).await, invalid);

    service.crash();
    let service = env.start();
    assert_eq!(service.post(&to_agent, body.clone()).await, a);
    assert_eq!(service.post(&to_task, body).await, by_task);
    assert_eq!(written(&journal), one(KEY, "And the docs?"));

    // An old client gives no id: each call is a message.
    for _ in 0..2 {
        service.post(&to_agent, json!({ "text": "Hello" })).await;
    }
    assert_eq!(written(&journal).len(), 3);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_cut_right_after_it_was_written_reaches_its_agent_once() {
    let env = Env::no_repo();
    let service = env.start();
    let (_, run) = at_rest(&service).await;
    let journal = env.folder_of(&run).run_events(&run.as_str().into());
    service.crash();
    left_by_a_crash(
        &journal,
        ("spec", "fake-analyst-1"),
        (KEY, "Are you there?"),
        Vec::new(),
        MessageDelivery::NextTurn,
    );

    let service = env.start();
    service.wait_for_status(&run, "waiting_review").await;
    let path = format!("/executions/{run}/sessions/fake-analyst-1/messages");
    let body = json!({ "text": "Are you there?", "id": KEY });
    let sent = service.post(&path, body.clone()).await;
    assert_eq!(sent["id"], KEY);
    wait_for("the message at its agent", || async {
        let delivered = |e: &EventEnvelope<ExecutionEvent>| {
            matches!(&e.event, ExecutionEvent::HumanMessageDelivered { message, .. } if message == KEY)
        };
        events(&journal).iter().any(delivered).then_some(())
    })
    .await;
    assert_eq!(service.post(&path, body).await, sent);
    assert_eq!(written(&journal), one(KEY, "Are you there?"));
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_words_follow_pictures_that_left_before_a_crash() {
    let env = Env::no_repo();
    let service = env.start();
    let (task, run) = at_rest(&service).await;
    let folder = env.folder_of(&run);
    let journal = folder.run_events(&run.as_str().into());
    service.crash();
    let pictures = format!("{KEY}-pictures");
    let file = format!("{pictures}-0.png");
    let dir = folder.run_attachments(&run.as_str().into());
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join(&file), PNG).unwrap();
    let kept = Attachment {
        id: format!("{pictures}-0"),
        media_type: "image/png".into(),
        size: PNG.len() as u64,
        file: file.clone(),
    };
    left_by_a_crash(
        &journal,
        ("spec", "fake-analyst-1"),
        (&pictures, ""),
        vec![kept],
        MessageDelivery::Immediate,
    );

    let service = env.start();
    service.wait_for_status(&run, "waiting_review").await;
    let path = format!("/tasks/{task}/messages");
    let body = json!({ "text": "See this", "images": [picture(PNG)], "id": KEY });
    let sent = service.post(&path, body.clone()).await;
    assert_eq!(sent["attachments"][0]["file"], file.as_str());
    assert_eq!(service.post(&path, body).await, sent);
    let all = [one(&pictures, ""), one(KEY, "See this")].concat();
    assert_eq!(written(&journal), all);
    service.shutdown();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_answer_to_a_question_is_known_by_its_message() {
    let env = Env::no_repo();
    let puppets = Puppets::default();
    let config = || {
        let mut config = env.config();
        let mut registry = HarnessRegistry::new();
        registry.register(HarnessKind::Fake, Arc::new(puppets.clone()));
        config.harnesses = HarnessSetup::Custom(registry);
        config
    };
    let service = Running::start(config());
    let task = service.new_task("Ask me").await;
    let run = service.run(&task).await;
    let agent = puppets.wait("fake-analyst", 0).await;
    let asking = tokio::spawn(async move {
        agent
            .ok("ask_human", json!({ "question": "Which cache?" }))
            .await
    });
    let asked = service.wait_for_inbox().await["request"].clone();

    let path = format!("/tasks/{task}/messages");
    let body = json!({ "text": "Redis", "images": [picture(PNG)], "id": KEY });
    let (a, b) = tokio::join!(
        service.post(&path, body.clone()),
        service.post(&path, body.clone()),
    );
    assert_eq!(a, b);
    assert_eq!(a["answered"], asked);
    assert!(asking.await.unwrap().to_string().contains("Redis"));
    let other = json!({ "text": "Memory", "images": [picture(PNG)], "id": KEY });
    let reused = (StatusCode::CONFLICT, json!("key_reused"));
    assert_eq!(refused(&service, &path, other).await, reused);

    service.crash();
    let service = Running::start(config());
    assert_eq!(service.post(&path, body).await, a);
    let journal = env.folder_of(&run).run_events(&run.as_str().into());
    assert_eq!(written(&journal), one(&format!("{KEY}-pictures"), ""));
    service.crash();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_takes_a_message_once() {
    let env = Env::no_repo();
    let service = env.start();
    service.new_task("Add the project").await;
    let chats = format!("/projects/{PROJECT}/chats");
    let new_chat = async |service: &Running| {
        let chat = service.post(&chats, json!({ "harness": "fake" })).await;
        chat["id"].as_str().unwrap().to_owned()
    };
    let chat = new_chat(&service).await;
    let silent = new_chat(&service).await;
    let journal = |chat: &str| {
        let chat = ChatId::from(chat);
        env.layout.chat_events(&PROJECT.into(), &chat)
    };
    let path = format!("/chats/{chat}/messages");
    let body = json!({ "text": "Hello", "id": KEY });
    let (a, b) = tokio::join!(
        service.post(&path, body.clone()),
        service.post(&path, body.clone()),
    );
    assert_eq!(a, b);
    let replied = async |chat: &str| {
        wait_for("the answer of the chat", || async {
            let said = |e: &EventEnvelope<ExecutionEvent>| {
                matches!(e.event, ExecutionEvent::AgentTurnCompleted { .. })
            };
            events(&journal(chat)).iter().any(said).then_some(())
        })
        .await;
    };
    replied(&chat).await;
    let reused = (StatusCode::CONFLICT, json!("key_reused"));
    let other = json!({ "text": "Bye", "id": KEY });
    assert_eq!(refused(&service, &path, other.clone()).await, reused);

    service.crash();
    left_by_a_crash(
        &journal(&silent),
        ("chat", "chat"),
        (KEY, "Anybody?"),
        Vec::new(),
        MessageDelivery::Immediate,
    );
    let service = env.start();
    assert_eq!(service.post(&path, body).await, a);
    assert_eq!(refused(&service, &path, other).await, reused);
    assert_eq!(written(&journal(&chat)), one(KEY, "Hello"));

    // The service stopped before the agent had this one: sent again, it is answered.
    let path = format!("/chats/{silent}/messages");
    let body = json!({ "text": "Anybody?", "id": KEY });
    let sent = service.post(&path, body.clone()).await;
    replied(&silent).await;
    assert_eq!(service.post(&path, body).await, sent);
    assert_eq!(written(&journal(&silent)), one(KEY, "Anybody?"));
    service.shutdown();
}

/// The phone sends its message again only after the person wrote another one from the PC.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_cut_before_its_agent_is_not_lost_when_another_one_opens_the_chat() {
    let env = Env::no_repo();
    let service = env.start();
    service.new_task("Add the project").await;
    let chats = format!("/projects/{PROJECT}/chats");
    let chat = service.post(&chats, json!({ "harness": "fake" })).await;
    let chat = chat["id"].as_str().unwrap().to_owned();
    let journal = (env.layout).chat_events(&PROJECT.into(), &ChatId::from(chat.as_str()));
    service.crash();
    left_by_a_crash(
        &journal,
        ("chat", "chat"),
        (KEY, "First"),
        Vec::new(),
        MessageDelivery::Immediate,
    );

    let service = env.start();
    let path = format!("/chats/{chat}/messages");
    service.post(&path, json!({ "text": "Second" })).await;
    let again = service.post(&path, json!({ "text": "First", "id": KEY }));
    assert_eq!(again.await["id"], KEY);
    let given = || {
        let all = events(&journal);
        let delivered = all.iter().filter(|e| {
            matches!(&e.event, ExecutionEvent::HumanMessageDelivered { message, .. } if message == KEY)
        });
        delivered.count()
    };
    wait_for("the first message at the agent", || async {
        (given() > 0).then_some(())
    })
    .await;
    service.post(&path, json!({ "text": "Third" })).await;
    assert_eq!(given(), 1);
    assert_eq!(written(&journal).len(), 3);
    service.shutdown();
}
