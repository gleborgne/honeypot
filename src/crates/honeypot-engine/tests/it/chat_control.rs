//! What the human does with a free chat besides writing to it, whether it runs or not.

use std::time::Duration;

use crate::common::*;
use honeypot_core::projection::{TranscriptItem, agent_settings, transcript};
use honeypot_core::{
    AccessMode, ChatId, EventEnvelope, ExecutionEvent, HarnessKind, MessageDelivery, SettingsChange,
};
use honeypot_engine::chat::{CHAT_AGENT, ChatSpec, default_chat_agent};
use honeypot_engine::{Engine, EngineConfig, EngineError, HarnessRegistry};

const HANGS: &str = "
turns:
  - events: [{ type: message, text: Working. }]
    hang: true
  - events: [{ type: message, text: Second. }]
  - events: [{ type: message, text: Third. }]
";

struct Chat {
    f: Fixture,
    id: ChatId,
}

impl Chat {
    fn new(script: &str) -> Self {
        let f = Fixture::new(&[("dev", "")], &[], None);
        f.router.script(CHAT_AGENT, script);
        Self {
            f,
            id: ChatId::new(),
        }
    }

    fn spec(&self) -> ChatSpec {
        ChatSpec {
            read_only: false,
            project: self.f.project(),
            chat: self.id.clone(),
            home: self.f.config_root.join("projects").join(PROJECT),
            repos: vec![self.f.repo.clone()],
            agent: default_chat_agent(HarnessKind::Fake, Some("small".into())),
        }
    }

    async fn send(&self, text: &str, hold: bool) -> honeypot_engine::messages::SentMessage {
        self.f
            .engine
            .send_chat_message(self.spec(), text.into(), hold)
            .await
            .unwrap()
    }

    fn journal(&self) -> Vec<EventEnvelope<ExecutionEvent>> {
        let path = self.f.layout.chat_events(&self.f.project(), &self.id);
        honeypot_store::read_from(path, 1).unwrap()
    }

    async fn until(&self, what: &str, probe: impl Fn(&Self) -> bool) {
        let deadline = std::time::Instant::now() + TIMEOUT;
        while !probe(self) {
            assert!(std::time::Instant::now() < deadline, "never: {what}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    async fn said(&self, text: &str) {
        self.until(text, |c| {
            c.journal().iter().any(
                |e| matches!(&e.event, ExecutionEvent::AgentMessage { text: t, .. } if t == text),
            )
        })
        .await;
    }

    fn idle(&self) -> bool {
        self.f
            .engine
            .chat_session(&self.id)
            .is_some_and(|s| !s.busy)
    }

    async fn stop(&self) {
        assert!(self.f.engine.stop_chat(&self.id));
        self.until("the chat ends", |c| {
            c.f.engine.chat_session(&c.id).is_none()
        })
        .await;
    }

    /// The messages of each session.
    fn prompts(&self) -> Vec<Vec<String>> {
        let sessions = self.f.router.sessions_of(CHAT_AGENT);
        sessions.into_iter().map(|s| s.prompts).collect()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_turn_stops_and_the_chat_goes_on() {
    let chat = Chat::new(HANGS);
    let engine = &chat.f.engine;
    chat.send("Hi", false).await;
    chat.said("Working.").await;
    let a = chat.send("a", true).await;
    assert_eq!(a.delivery, MessageDelivery::NextTurn);
    let b = chat.send("b", true).await;
    engine.stop_chat_turn(&chat.id).unwrap();
    chat.until("the turn stops", Chat::idle).await;
    assert!(matches!(
        engine.stop_chat_turn(&chat.id),
        Err(EngineError::NoTurn(_))
    ));

    let project = chat.f.project();
    engine
        .edit_chat_message(&project, &chat.id, &a.id, "a2".into())
        .await
        .unwrap();
    engine
        .remove_chat_message(&project, &chat.id, &b.id)
        .await
        .unwrap();
    engine
        .send_chat_message_now(chat.spec(), &a.id)
        .await
        .unwrap();
    chat.said("Second.").await;
    assert_eq!(chat.prompts(), [["Hi", "a2"]]);
    for id in [&a.id, &b.id] {
        assert!(matches!(
            engine
                .edit_chat_message(&project, &chat.id, id, "late".into())
                .await,
            Err(EngineError::MessageDelivered(_))
        ));
    }
    let items: Vec<_> = transcript(&chat.journal(), CHAT_AGENT)
        .into_iter()
        .map(|e| e.item)
        .collect();
    assert!(items.contains(&TranscriptItem::TurnStopped));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_that_does_not_run_keeps_its_messages_and_settings() {
    let chat = Chat::new(HANGS);
    let engine = &chat.f.engine;
    chat.send("Hi", false).await;
    chat.said("Working.").await;
    let [a, b, c] = [
        chat.send("a", true).await,
        chat.send("b", true).await,
        chat.send("c", true).await,
    ];
    chat.stop().await;

    let project = chat.f.project();
    engine
        .edit_chat_message(&project, &chat.id, &a.id, "a2".into())
        .await
        .unwrap();
    engine
        .remove_chat_message(&project, &chat.id, &b.id)
        .await
        .unwrap();
    let change = SettingsChange {
        mode: Some(AccessMode::Full),
        model: Some("large".into()),
        effort: Some("high".into()),
    };
    engine
        .change_chat_settings(&chat.spec(), &change)
        .await
        .unwrap();
    assert!(engine.chat_session(&chat.id).is_none(), "nothing started");
    assert!(matches!(
        engine.send_chat_message_now(chat.spec(), &b.id).await,
        Err(EngineError::MessageDelivered(_))
    ));
    assert!(matches!(
        engine
            .remove_chat_message(&project, &ChatId::new(), "m")
            .await,
        Err(EngineError::UnknownChat(_))
    ));

    engine
        .send_chat_message_now(chat.spec(), &c.id)
        .await
        .unwrap();
    chat.until("the third message", |c| {
        c.prompts().get(1).is_some_and(|p| !p.is_empty())
    })
    .await;
    let session = &chat.f.router.sessions_of(CHAT_AGENT)[1];
    assert_eq!(session.prompts, ["c"]);
    assert_eq!(session.spec.model.as_deref(), Some("large"));
    assert_eq!(session.spec.effort.as_deref(), Some("high"));
    let info = engine.chat_session(&chat.id).unwrap();
    assert_eq!(info.settings.mode, AccessMode::Full);
    assert_eq!(
        agent_settings(&chat.journal(), CHAT_AGENT).model.as_deref(),
        Some("large")
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_chat_is_set_up_before_its_first_message() {
    let chat = Chat::new("turns: [{ events: [{ type: message, text: Hello. }] }]");
    let change = SettingsChange {
        mode: Some(AccessMode::AskAll),
        model: Some("large".into()),
        effort: None,
    };
    let engine = &chat.f.engine;
    engine
        .change_chat_settings(&chat.spec(), &change)
        .await
        .unwrap();
    chat.send("Hi", false).await;
    chat.said("Hello.").await;
    let info = engine.chat_session(&chat.id).unwrap();
    assert_eq!(info.settings.mode, AccessMode::AskAll);
    let session = &chat.f.router.sessions_of(CHAT_AGENT)[0];
    assert_eq!(session.spec.model.as_deref(), Some("large"));
}

const SIGNED_OUT: &str = "
turns:
  - events: [{ type: signed_out, message: Please sign in }]
resumed:
  - events: [{ type: message, text: Done. }]
  - events: [{ type: message, text: Again. }]
";

fn signed_out(chat: &Chat) -> bool {
    chat.f
        .engine
        .chat_session(&chat.id)
        .is_some_and(|s| s.signed_out)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_chat_answers_after_the_sign_in() {
    let chat = Chat::new(SIGNED_OUT);
    chat.send("Hi", false).await;
    chat.until("signed out", signed_out).await;
    let waiting = chat.send("And this?", false).await;
    assert_eq!(waiting.delivery, MessageDelivery::NextTurn);
    chat.f.engine.signed_in(HarnessKind::Fake);
    chat.said("Done.").await;
    chat.until("the turn ends", Chat::idle).await;
    assert_eq!(
        chat.prompts(),
        [vec!["Hi".to_owned()], vec!["Hi\n\nAnd this?".to_owned()]]
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signed_out_chat_goes_on_after_a_restart() {
    let chat = Chat::new(SIGNED_OUT);
    chat.send("Hi", false).await;
    chat.until("signed out", signed_out).await;
    // What a stop of the service leaves: the journal alone.
    chat.stop().await;
    let mut harnesses = HarnessRegistry::new();
    harnesses.register_bridged(
        HarnessKind::Fake,
        std::sync::Arc::new(chat.f.router.clone()),
    );
    let engine = Engine::new(EngineConfig::new(chat.f.layout.clone(), harnesses));
    assert!(engine.resume_signed_out_chat(chat.spec()).await.unwrap());
    chat.said("Done.").await;
    assert_eq!(
        chat.prompts(),
        [vec!["Hi".to_owned()], vec!["Hi".to_owned()]]
    );
    // Answered: nothing to resume any more.
    engine.stop_chats(Duration::from_secs(10)).await;
    assert!(!engine.resume_signed_out_chat(chat.spec()).await.unwrap());
}

/// Two paragraphs, and the start of a third one.
const TYPES: &str = r#"
turns:
  - events:
      - { type: message_delta, text: "First.\n" }
      - { type: message_delta, text: "\nSecond.\n\nThi" }
    hang: true
  - events:
      - { type: message, text: "First.\n\nSecond.\n\nThird." }
      - { type: message_delta, text: "After.\n\n" }
    hang: true
"#;

#[tokio::test]
async fn a_message_is_read_by_paragraphs_while_it_is_written() {
    let chat = Chat::new(TYPES);
    let typed = |c: &Chat| c.f.engine.chat_typed(&c.id);
    let mut heard = chat.f.engine.subscribe_chats_typed();
    chat.send("Go", false).await;
    chat.until("a paragraph", |c| {
        typed(c).is_some_and(|t| t.text.contains("Second."))
    })
    .await;
    let now = typed(&chat).unwrap();
    assert_eq!(now.text, "First.\n\nSecond.\n\n", "never half a paragraph");
    assert_eq!(heard.try_recv().unwrap().1, chat.id);
    assert!(!format!("{:?}", chat.journal()).contains("Second."));

    // The whole message takes its place, and the next one starts from nothing.
    chat.send("Go on", false).await;
    chat.until("the next message", |c| {
        typed(c).is_some_and(|t| t.text.starts_with("After."))
    })
    .await;
    assert!(typed(&chat).unwrap().after > now.after);

    chat.stop().await;
    assert_eq!(typed(&chat), None, "nothing is left of what was not said");
}
