//! Free chats (§9), with the fake harness.

use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::{TranscriptItem, transcript};
use honeypot_core::{
    ChatId, ExecutionEvent, HarnessKind, MessageDelivery, PermissionDecision, RequestId,
};
use honeypot_engine::chat::{CHAT_AGENT, ChatEvent, ChatSpec, default_chat_agent};
use honeypot_harness::{ImageInput, UserMessage};
use tokio::sync::broadcast;

fn spec(f: &Fixture, chat: &ChatId) -> ChatSpec {
    ChatSpec {
        read_only: false,
        project: f.project(),
        chat: chat.clone(),
        home: f.config_root.join("projects").join(PROJECT),
        repos: vec![f.repo.clone()],
        agent: default_chat_agent(HarnessKind::Fake, Some("fake-model".into())),
    }
}

async fn next_chat<T>(
    rx: &mut broadcast::Receiver<ChatEvent>,
    mut pick: impl FnMut(&ExecutionEvent) -> Option<T>,
) -> T {
    tokio::time::timeout(Duration::from_secs(10), async {
        loop {
            match rx.recv().await {
                Ok(event) => {
                    if let Some(found) = pick(&event.envelope.event) {
                        return found;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => panic!("chat channel closed"),
            }
        }
    })
    .await
    .expect("expected chat event in time")
}

async fn turn_end(rx: &mut broadcast::Receiver<ChatEvent>) {
    next_chat(rx, |e| {
        matches!(e, ExecutionEvent::AgentTurnCompleted { .. }).then_some(())
    })
    .await
}

fn journal(f: &Fixture, chat: &ChatId) -> Vec<honeypot_core::EventEnvelope<ExecutionEvent>> {
    honeypot_store::read_from(f.layout.chat_events(&f.project(), chat), 1).unwrap()
}

fn png() -> ImageInput {
    ImageInput {
        media_type: "image/png".into(),
        data: vec![0x89, b'P', b'N', b'G', 9],
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pictures_of_the_agent_are_files_of_the_chat() {
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    // Far over what the journal keeps of a tool result.
    data.resize(100_000, 7);
    let drawn = ImageInput {
        media_type: "image/png".into(),
        data,
    };
    let script = serde_json::json!({"turns": [{"events": [
        {"type": "tool_call", "id": "c1", "name": "generate_image"},
        {"type": "tool_result", "id": "c1", "output": [
            {"type": "text", "text": "Done"},
            {"type": "image", "mimeType": "image/png", "data": drawn.base64()}]},
        {"type": "image", "image": drawn},
        {"type": "message", "text": "Here it is."}]}]});
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(CHAT_AGENT, &script.to_string());
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();
    f.engine
        .send_chat_message(spec(&f, &chat), "Draw a fox".into(), false)
        .await
        .unwrap();
    turn_end(&mut rx).await;

    let mut files = Vec::new();
    for entry in transcript(&journal(&f, &chat), CHAT_AGENT) {
        match entry.item {
            TranscriptItem::ToolCall {
                output,
                attachments,
                ..
            } => {
                let text = serde_json::json!([{"type": "text", "text": "Done"}]);
                assert_eq!(output, Some(text));
                files.extend(attachments);
            }
            TranscriptItem::AgentImages { attachments } => files.extend(attachments),
            _ => {}
        }
    }
    assert_eq!(files.len(), 2);
    let folder = f.layout.chat_attachments(&f.project(), &chat);
    for file in files {
        assert_eq!(std::fs::read(folder.join(file.file)).unwrap(), drawn.data);
    }
}

const TWO_TURNS: &str = r#"
turns:
  - events:
      - { type: message, text: "Hello, what do we build?" }
  - events:
      - { type: message, text: "Nice screenshot." }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_session_starts_in_the_home_folder_and_lives_across_turns() {
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(CHAT_AGENT, TWO_TURNS);
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();

    let first = f
        .engine
        .send_chat_message(spec(&f, &chat), "Hi".into(), false)
        .await
        .unwrap();
    assert_eq!(first.delivery, MessageDelivery::Immediate);
    turn_end(&mut rx).await;
    assert!(!f.engine.chat_session(&chat).unwrap().busy);

    let second = f
        .engine
        .send_chat_message(
            spec(&f, &chat),
            UserMessage {
                text: "Look".into(),
                images: vec![png()],
            },
            false,
        )
        .await
        .unwrap();
    turn_end(&mut rx).await;

    // One harness session, in the home folder, with the repository beside it.
    let sessions = f.router.sessions_of(CHAT_AGENT);
    assert_eq!(sessions.len(), 1);
    let session = &sessions[0];
    assert_eq!(
        session.spec.workdir,
        f.config_root.join("projects").join(PROJECT)
    );
    assert_eq!(session.additional_dirs, vec![f.repo.clone()]);
    assert_eq!(session.spec.model.as_deref(), Some("fake-model"));
    assert_eq!(session.messages.len(), 2);
    assert_eq!(session.messages[1].images, vec![png()]);
    // Live state stays in the data folder.
    let image = f
        .layout
        .chat_attachments(&f.project(), &chat)
        .join(&second.attachments[0].file);
    assert_eq!(std::fs::read(image).unwrap(), png().data);

    let events = journal(&f, &chat);
    let items: Vec<TranscriptItem> = transcript(&events, CHAT_AGENT)
        .into_iter()
        .map(|e| e.item)
        .collect();
    let texts: Vec<&str> = items
        .iter()
        .filter_map(|i| match i {
            TranscriptItem::HumanMessage { text, .. } | TranscriptItem::AgentMessage { text } => {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        ["Hi", "Hello, what do we build?", "Look", "Nice screenshot."]
    );
    assert!(items.iter().all(|i| match i {
        TranscriptItem::HumanMessage { delivered, .. } => *delivered,
        _ => true,
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_permission_waits_for_the_human() {
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(
        CHAT_AGENT,
        r#"
turns:
  - events:
      - { type: permission_requested, request_id: p1, tool: Bash, input: { command: "rm -rf build" } }
      - { type: message, text: "Done." }
  - events:
      - { type: message, text: "Cache cleaned too." }
"#,
    );
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();
    f.engine
        .send_chat_message(spec(&f, &chat), "Clean the build".into(), false)
        .await
        .unwrap();
    let request: RequestId = next_chat(&mut rx, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    assert!(f.engine.chat_session(&chat).unwrap().busy);
    assert_eq!(f.engine.chat_waiting(&chat), std::slice::from_ref(&request));
    // A message written meanwhile is delivered in the running turn (fake: mid-turn input).
    let during = f
        .engine
        .send_chat_message(spec(&f, &chat), "and the cache".into(), false)
        .await
        .unwrap();
    assert_eq!(during.delivery, MessageDelivery::Immediate);
    f.engine
        .answer_chat_permission(&chat, &request, PermissionDecision::AllowOnce)
        .unwrap();
    assert!(f.engine.chat_waiting(&chat).is_empty());
    turn_end(&mut rx).await;
    assert!(
        f.engine
            .answer_chat_permission(&chat, &request, PermissionDecision::Deny)
            .is_err()
    );
    let events = journal(&f, &chat);
    assert!(events.iter().any(|e| matches!(
        &e.event,
        ExecutionEvent::PermissionAnswered { request: r, decision: PermissionDecision::AllowOnce, .. } if *r == request
    )));
}

/// Windows only: there a locked file refuses the writes of the others.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_permission_still_waits_when_the_answer_cannot_be_written() {
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(
        CHAT_AGENT,
        "turns: [{ events: [{ type: permission_requested, request_id: p1, tool: Bash, input: { command: rm -rf build } }] }]",
    );
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();
    f.engine
        .send_chat_message(spec(&f, &chat), "Clean the build".into(), false)
        .await
        .unwrap();
    let request: RequestId = next_chat(&mut rx, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    let allow = || {
        f.engine
            .answer_chat_permission(&chat, &request, PermissionDecision::AllowOnce)
    };
    let path = f.layout.chat_events(&spec(&f, &chat).project, &chat);
    let file = std::fs::File::options()
        .read(true)
        .write(true)
        .open(path)
        .unwrap();
    file.lock().unwrap();
    assert!(allow().is_err());
    file.unlock().unwrap();
    assert_eq!(f.engine.chat_waiting(&chat), std::slice::from_ref(&request));
    allow().unwrap();
    turn_end(&mut rx).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stopped_chat_resumes_its_harness_session() {
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(CHAT_AGENT, TWO_TURNS);
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();
    f.engine
        .send_chat_message(spec(&f, &chat), "Hi".into(), false)
        .await
        .unwrap();
    turn_end(&mut rx).await;
    let session_id = f.router.sessions_of(CHAT_AGENT)[0].spec.resume.clone();
    assert_eq!(session_id, None);

    assert!(f.engine.stop_chat(&chat));
    tokio::time::timeout(Duration::from_secs(10), async {
        while f.engine.chat_session(&chat).is_some() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    f.engine
        .send_chat_message(spec(&f, &chat), "Again".into(), false)
        .await
        .unwrap();
    turn_end(&mut rx).await;
    let sessions = f.router.sessions_of(CHAT_AGENT);
    assert_eq!(sessions.len(), 2);
    let journaled = journal(&f, &chat)
        .iter()
        .find_map(|e| match &e.event {
            ExecutionEvent::HarnessSessionId { session_id, .. } => Some(session_id.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(sessions[1].spec.resume.as_deref(), Some(journaled.as_str()));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_proposes_an_answer_until_the_human_writes() {
    let script = serde_json::json!({"turns": [
        {"events": [{"type": "message", "text": "Done."}], "suggestion": "Push it."},
        {"events": [{"type": "message", "text": "Pushed."}]}]});
    let f = Fixture::new(&[("dev", "")], &[], None);
    f.router.script(CHAT_AGENT, &script.to_string());
    let mut rx = f.engine.subscribe_chats();
    let chat = ChatId::new();
    let send = |text: &str| {
        f.engine
            .send_chat_message(spec(&f, &chat), text.into(), false)
    };
    let proposed = || honeypot_core::projection::reply_suggestion(&journal(&f, &chat), CHAT_AGENT);

    send("Fix it").await.unwrap();
    next_chat(&mut rx, |e| {
        matches!(e, ExecutionEvent::ReplySuggested(_)).then_some(())
    })
    .await;
    assert_eq!(proposed().as_deref(), Some("Push it."));
    send("Push it.").await.unwrap();
    turn_end(&mut rx).await;
    assert_eq!(proposed(), None);
}
