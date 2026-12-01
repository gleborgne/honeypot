//! Human messages to running agents (§6 "Mode chat"), with the fake harness.

#![allow(clippy::unwrap_used)]

mod common;

use common::*;
use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionStatus, MessageDelivery, PermissionDecision, RequestId,
    projection::TranscriptItem,
};
use honeypot_engine::{EngineError, EngineEvent, WorkspaceMode};
use honeypot_harness::{ImageInput, UserMessage};
use tokio::sync::broadcast;

const SOLO: &str = r#"
name: solo
steps:
  - id: work
    type: agent
    agent: dev
"#;

/// The agent asks a permission (the turn blocks there), then answers whatever comes next.
fn script(extra: &str) -> String {
    format!(
        r#"
turns:
  - events:
      - {{ type: permission_requested, request_id: p1, tool: Bash, input: {{ command: "npm test" }} }}
      - {{ type: message, text: "Tests pass." }}
  - events:
      - {{ type: message, text: "Got your message." }}
{extra}"#
    )
}

fn png() -> ImageInput {
    ImageInput {
        media_type: "image/png".into(),
        data: vec![0x89, b'P', b'N', b'G', 1, 2, 3],
    }
}

/// Starts `solo` and waits for the permission request; returns the execution, the agent
/// id and the request.
async fn started(
    f: &Fixture,
    rx: &mut broadcast::Receiver<EngineEvent>,
) -> (
    honeypot_engine::ExecutionHandle,
    ExecutionId,
    String,
    RequestId,
) {
    let handle = f.start("solo", WorkspaceMode::CurrentBranch);
    let id = handle.id().clone();
    let agent = next_journal(rx, &id, |e| match e {
        ExecutionEvent::AgentSessionStarted { agent, name, .. } if name == "dev" => {
            Some(agent.clone())
        }
        _ => None,
    })
    .await;
    let request = next_journal(rx, &id, |e| match e {
        ExecutionEvent::PermissionRequested { request, .. } => Some(request.clone()),
        _ => None,
    })
    .await;
    (handle, id, agent, request)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_with_an_image_reaches_the_running_agent() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", &script(""));
    let mut rx = f.engine.subscribe();
    let (handle, id, agent, request) = started(&f, &mut rx).await;

    let live = f.engine.agent_session(&id, &agent).unwrap();
    assert!(live.accepts_images && !live.queues_mid_turn);
    let sent = f
        .engine
        .send_message(
            &id,
            &agent,
            UserMessage {
                text: "Look at this screenshot.".into(),
                images: vec![png()],
            },
        )
        .unwrap();
    assert_eq!(sent.delivery, MessageDelivery::Immediate);
    assert_eq!(sent.attachments.len(), 1);
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // The image is in the data folder, referenced from the journal.
    let file = f
        .layout
        .execution_attachments(&f.project(), &id)
        .join(&sent.attachments[0].file);
    assert_eq!(std::fs::read(file).unwrap(), png().data);
    // The harness got the text and the image.
    let session = &f.router.sessions_of("dev")[0];
    assert_eq!(session.messages.len(), 2);
    assert_eq!(session.messages[1].text, "Look at this screenshot.");
    assert_eq!(session.messages[1].images, vec![png()]);

    // The transcript reads as a chat.
    let journal = f.journal(&id);
    let items: Vec<TranscriptItem> = honeypot_core::projection::transcript(&journal, &agent)
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert!(matches!(items[0], TranscriptItem::SessionStarted { .. }));
    assert!(items.iter().any(|i| matches!(
        i,
        TranscriptItem::HumanMessage { attachments, delivered: true, .. } if attachments.len() == 1
    )));
    assert!(items.iter().any(
        |i| matches!(i, TranscriptItem::AgentMessage { text } if text == "Got your message.")
    ));
    assert!(matches!(items.last(), Some(TranscriptItem::TurnCompleted)));
    // One turn: the message was read inside it.
    assert_eq!(
        items
            .iter()
            .filter(|i| matches!(i, TranscriptItem::TurnCompleted))
            .count(),
        1
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_harness_without_mid_turn_input_gets_the_message_at_the_turn_end() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", &script("queue_mid_turn: true\n"));
    let mut rx = f.engine.subscribe();
    let (handle, id, agent, request) = started(&f, &mut rx).await;

    let first = f
        .engine
        .send_message(&id, &agent, "Also update the README.".into())
        .unwrap();
    let second = f
        .engine
        .send_message(&id, &agent, "And the changelog.".into())
        .unwrap();
    assert_eq!(first.delivery, MessageDelivery::NextTurn);
    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);

    // Both messages went together, as a new turn.
    let session = &f.router.sessions_of("dev")[0];
    assert_eq!(session.messages.len(), 2);
    assert_eq!(
        session.messages[1].text,
        "Also update the README.\n\nAnd the changelog."
    );
    let journal = f.journal(&id);
    let position = |pick: &dyn Fn(&ExecutionEvent) -> bool| {
        journal.iter().position(|e| pick(&e.event)).unwrap()
    };
    let turn_end = position(&|e| matches!(e, ExecutionEvent::AgentTurnCompleted { .. }));
    let delivered = position(
        &|e| matches!(e, ExecutionEvent::HumanMessageDelivered { message, .. } if *message == second.id),
    );
    assert!(turn_end < delivered);
    let items = honeypot_core::projection::transcript(&journal, &agent);
    assert!(items.iter().all(|e| match &e.item {
        TranscriptItem::HumanMessage { delivered, .. } => *delivered,
        _ => true,
    }));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn messages_that_cannot_be_delivered_are_refused() {
    let f = Fixture::new(&[("dev", "")], &[("solo", SOLO)], None);
    f.router.script("dev", &script("refuse_images: true\n"));
    let mut rx = f.engine.subscribe();
    let (handle, id, agent, request) = started(&f, &mut rx).await;

    assert!(matches!(
        f.engine.send_message(&id, "nobody-9", "hi".into()),
        Err(EngineError::UnknownAgent(_))
    ));
    assert!(matches!(
        f.engine.send_message(&id, &agent, "   ".into()),
        Err(EngineError::EmptyMessage)
    ));
    let image = UserMessage {
        text: "see".into(),
        images: vec![png()],
    };
    assert!(matches!(
        f.engine.send_message(&id, &agent, image),
        Err(EngineError::ImagesUnsupported)
    ));
    let too_big = UserMessage {
        text: "see".into(),
        images: vec![ImageInput {
            media_type: "image/png".into(),
            data: vec![0; honeypot_engine::messages::MAX_IMAGE_BYTES + 1],
        }],
    };
    assert!(matches!(
        f.engine.send_message(&id, &agent, too_big),
        Err(EngineError::ImageTooLarge { .. })
    ));
    // Nothing refused was journaled nor stored.
    assert!(
        !f.journal(&id)
            .iter()
            .any(|e| matches!(e.event, ExecutionEvent::HumanMessage { .. }))
    );
    assert!(!f.layout.execution_attachments(&f.project(), &id).exists());

    f.engine
        .answer_permission(&id, &request, PermissionDecision::AllowOnce)
        .unwrap();
    let state = finish(handle).await;
    assert_finished(&state, ExecutionStatus::Succeeded);
    // The execution is over: no live session.
    assert!(f.engine.send_message(&id, &agent, "late".into()).is_err());
}
