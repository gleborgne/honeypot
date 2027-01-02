//! What a gesture makes out of date: what it touches, and nothing else.

use super::*;
use crate::conversation::ConversationRef;
use crate::points::PointsClient;
use honeypot_core::AgentRef;

/// A cache nobody reads for: what is stale and what waits stay as the write left them.
fn still(keys: &[&Key]) -> CachedClient {
    still_over(MockClient::new(), keys)
}

fn still_over(mock: MockClient, keys: &[&Key]) -> CachedClient {
    let cached = CachedClient {
        inner: Arc::new(mock),
        shared: Arc::default(),
    };
    for key in keys {
        let entry = Entry {
            generation: 0,
            stale: false,
            asked: 0,
            used: Instant::now(),
            fetched: Instant::now(),
            value: Arc::new(Ok(Value::Kanban(Vec::new()))),
        };
        cached.shared.state().entries.insert((*key).clone(), entry);
    }
    cached
}

fn stale(cached: &CachedClient, key: &Key) -> bool {
    let state = cached.shared.state();
    let entry = &state.entries[key];
    entry.stale || entry.generation < state.generation
}

fn message(text: &str) -> OutgoingMessage {
    OutgoingMessage {
        text: text.into(),
        ..OutgoingMessage::default()
    }
}

#[test]
fn a_message_to_a_task_leaves_the_other_tasks_and_the_settings_alone() {
    let (task, other) = (TaskId::from("t-mails"), TaskId::from("t-theme"));
    let (thread, board) = (Key::Thread(task.clone()), Key::Kanban);
    let kept = [
        Key::Thread(other.clone()),
        Key::Documents(other),
        Key::Transcript("another-run".into(), "dev-1".into()),
        Key::Places(task.clone()),
        Key::Agents(None),
        Key::Groups,
        Key::Accounts,
    ];
    let mut keys: Vec<&Key> = kept.iter().collect();
    keys.extend([&thread, &board]);
    let cached = still(&keys);
    let events = cached.subscribe();
    cached.shared.state().queue.push_back(Key::Accounts);

    cached.write_to_task(&task, message("Hello"), None).unwrap();

    assert!(stale(&cached, &thread) && stale(&cached, &board));
    for key in &kept {
        assert!(!stale(&cached, key), "{key:?}");
    }
    // The conversation is read before what waited already.
    assert_eq!(cached.shared.state().queue.front(), Some(&thread));
    assert!(matches!(events.try_recv(), Ok(ServiceEvent::Touched(_))));
}

#[test]
fn a_message_in_a_chat_touches_no_task() {
    let mock = MockClient::new();
    let project = ProjectId::from("honeypot");
    let chat = mock.create_chat(&project, NewChat::default()).unwrap();
    let (talk, thread) = (
        Key::Chat(chat.clone()),
        Key::Transcript("r".into(), "a".into()),
    );
    let cached = still_over(mock, &[&talk, &thread]);
    cached.send_chat(&chat, message("Hello")).unwrap();
    assert!(stale(&cached, &talk));
    assert!(!stale(&cached, &thread));
}

/// The message is sent: the screen knows at once, even when the conversation is long to read.
#[test]
fn a_sent_message_does_not_wait_for_its_conversation() {
    let cached = CachedClient::new(Arc::new(MockClient::new()));
    let events = cached.subscribe();
    let task = TaskId::from("t-mails");
    while cached.thread(&task) == Err(ClientError::Loading) {
        wait_changed(&events);
    }
    let id = honeypot_core::sent::new_message_id();
    let sent = OutgoingMessage {
        id: Some(id.clone()),
        ..message("One more thing")
    };
    cached.write_to_task(&task, sent, None).unwrap();
    // Nobody asks for it, and it comes.
    let shows = |cached: &CachedClient| {
        let state = cached.shared.state();
        let entry = &state.entries[&Key::Thread(task.clone())];
        format!("{:?}", entry.value).contains(&id)
    };
    while !shows(&cached) {
        wait_changed(&events);
    }
}

#[test]
fn a_gesture_on_a_task_or_a_conversation_reads_only_that_again() {
    let (task, other) = (TaskId::from("t-mails"), TaskId::from("t-theme"));
    let here = Key::BoardTask(task.clone());
    let (elsewhere, accounts) = (Key::BoardTask(other), Key::Accounts);
    let keys = [&here, &elsewhere, &accounts];

    let cached = still(&keys);
    cached.pin_task(&task, true).unwrap();
    assert!(stale(&cached, &here));
    assert!(!stale(&cached, &elsewhere) && !stale(&cached, &accounts));

    let cached = still(&keys);
    cached.add_private_point(&task, "Look at it", None).unwrap();
    assert!(stale(&cached, &here));
    assert!(!stale(&cached, &elsewhere) && !stale(&cached, &accounts));

    // Refused, it says what is out of date: the turn was over.
    let (run, beside) = (ExecutionId::from("run"), ExecutionId::from("beside"));
    let talk = Key::Transcript(run.clone(), "a".into());
    let aside = Key::Transcript(beside, "a".into());
    let cached = still(&[&talk, &aside]);
    let agent = ConversationRef::Agent(AgentRef {
        execution: run,
        agent: "a".into(),
    });
    let over = ClientError::Api {
        code: "no_turn".into(),
        message: String::new(),
    };
    assert!(cached.commanded(&agent, Err::<(), _>(over)).is_err());
    assert!(stale(&cached, &talk) && !stale(&cached, &aside));
}
