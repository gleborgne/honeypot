use std::sync::Arc;

use honeypot_client::mock::MockClient;
use honeypot_client::{NewChat, ServiceClient};

use super::*;

fn message(text: &str) -> OutgoingMessage {
    OutgoingMessage {
        text: text.into(),
        ..OutgoingMessage::default()
    }
}

fn task() -> Place {
    Place::Task("t".into())
}

fn ids(known: &[&str]) -> HashSet<String> {
    known.iter().map(|id| (*id).to_owned()).collect()
}

fn words(outbox: &Outbox<()>, known: &[&str]) -> Vec<String> {
    let (place, known) = (task(), ids(known));
    let at = outbox.at(&place, &known);
    at.iter().map(|l| l.message.text.clone()).collect()
}

#[test]
fn a_message_shows_at_once_then_gives_its_place_to_the_real_one() {
    let mut outbox = Outbox::default();
    let (sent, _turn) = outbox.leave(task(), message("Hello"), ());
    let id = sent.id.unwrap();
    assert!(honeypot_core::sent::is_message_id(&id));
    assert_eq!(words(&outbox, &[]), ["Hello"]);
    let elsewhere = Place::Task("other".into());
    assert!(outbox.at(&elsewhere, &ids(&[])).is_empty());

    // The service has it, the conversation does not say it yet: no gap.
    outbox.taken(&id);
    outbox.settle(&task(), &ids(&[]), Instant::now());
    assert_eq!(words(&outbox, &[]), ["Hello"]);
    // The same draw that shows the real one does not show this one.
    assert!(words(&outbox, &[&id]).is_empty());
    outbox.settle(&task(), &ids(&[&id]), Instant::now());
    assert!(outbox.is_empty());
}

#[test]
fn the_real_message_may_come_before_the_answer() {
    let mut outbox = Outbox::default();
    let (sent, _turn) = outbox.leave(task(), message("Hello"), ());
    let id = sent.id.unwrap();
    outbox.settle(&task(), &ids(&[&id]), Instant::now());
    assert!(words(&outbox, &[]).is_empty());
    // The answer was lost, and the message is there: its words do not come back.
    assert!(!outbox.refused(&id));
    assert!(outbox.give_back(|_| true).is_empty());
    assert!(outbox.is_empty());
}

#[test]
fn nothing_is_kept_of_a_message_shown_before_its_answer() {
    let mut outbox = Outbox::default();
    let (sent, _turn) = outbox.leave(task(), message("Hello"), ());
    let id = sent.id.unwrap();
    outbox.settle(&task(), &ids(&[&id]), Instant::now());
    assert!(!outbox.is_empty(), "the answer may still be a refusal");
    outbox.taken(&id);
    assert!(outbox.is_empty());
}

#[test]
fn a_refused_message_gives_its_words_back_and_keeps_its_id() {
    let mut outbox = Outbox::default();
    let (sent, _turn) = outbox.leave(task(), message("Hello"), ());
    let id = sent.id.clone().unwrap();
    assert!(outbox.refused(&id));
    assert!(words(&outbox, &[]).is_empty(), "out of the conversation");
    // Its field is not there now: the words wait.
    assert!(outbox.give_back(|_| false).is_empty());
    assert!(!outbox.is_empty());
    let back = outbox.give_back(|_| true);
    assert_eq!(back[0].message.text, "Hello");

    // Another text is another message; the same one is the same.
    let (other, _turn) = outbox.leave(task(), message("Hello you"), ());
    assert_ne!(other.id, sent.id);
    let (again, _turn) = outbox.leave(task(), message("Hello"), ());
    assert_eq!(again.id, sent.id);
    let (third, _turn) = outbox.leave(task(), message("Hello"), ());
    assert_ne!(third.id, sent.id, "written a second time on purpose");
}

#[test]
fn a_service_that_does_not_know_the_ids_leaves_no_double_for_long() {
    let mut outbox = Outbox::default();
    let (sent, _turn) = outbox.leave(task(), message("Hello"), ());
    outbox.settle(&task(), &ids(&[]), Instant::now() + 2 * KEPT);
    assert_eq!(words(&outbox, &[]), ["Hello"], "no answer yet: it stays");
    outbox.taken(&sent.id.unwrap());
    outbox.settle(&task(), &ids(&[]), Instant::now() + 2 * KEPT);
    assert!(outbox.is_empty());
}

#[test]
fn messages_of_one_conversation_leave_in_order() {
    let mut outbox = Outbox::default();
    let (_, first) = outbox.leave(task(), message("One"), ());
    let (_, second) = outbox.leave(task(), message("Two"), ());
    let (_, elsewhere) = outbox.leave(Place::Project("p".into()), message("Three"), ());
    first.wait();
    elsewhere.wait();
    let (said, heard) = channel();
    std::thread::scope(|scope| {
        scope.spawn(move || {
            second.wait();
            said.send(()).unwrap();
        });
        assert!(heard.recv_timeout(Duration::from_millis(50)).is_err());
        drop(first);
        heard.recv_timeout(Duration::from_secs(5)).unwrap();
    });
}

#[test]
fn words_come_back_before_what_was_typed_since() {
    assert_eq!(words_back("Hello", ""), "Hello");
    assert_eq!(words_back("Hello", " \n"), "Hello");
    assert_eq!(words_back("Hello", "More"), "Hello\n\nMore");
    assert_eq!(words_back("", "More"), "More", "only pictures were sent");
}

#[test]
fn what_the_service_shows_is_found_by_its_id() {
    let client: Arc<dyn ServiceClient> = Arc::new(MockClient::new());
    let task = TaskId::from("t-mails");
    let id = honeypot_core::sent::new_message_id();
    let sent = OutgoingMessage {
        id: Some(id.clone()),
        ..message("One more thing")
    };
    client.write_to_task(&task, sent.clone(), None).unwrap();
    let thread = client.thread(&task).unwrap();
    assert_eq!(written(&thread).filter(|known| *known == id).count(), 1);
    let chat = (client.create_chat(&"honeypot".into(), NewChat::default())).unwrap();
    client.send_chat(&chat, sent).unwrap();
    let talk = client.chat(&chat).unwrap();
    assert_eq!(said(&talk.entries).filter(|known| *known == id).count(), 1);
}
