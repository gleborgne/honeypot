//! What the human sends to one agent: messages that wait, and "stop the turn".
//!
//! The API writes to the [`Mailbox`], the driver of the agent reads it. A message leaves it
//! under the same lock that edits and removes it, so a message is either changed before the
//! agent reads it or refused as already delivered, never both.

use std::sync::Mutex;

use honeypot_core::{Actor, Attachment, MessageDelivery};
use honeypot_harness::UserMessage;
use tokio::sync::{Notify, watch};

use crate::error::EngineError;
use crate::sync::lock;

/// A message on its way to an agent.
#[derive(Debug, Clone)]
pub(crate) struct InboxMessage {
    pub id: String,
    /// As the human wrote it (see [`crate::messages::for_agent`]).
    pub message: UserMessage,
    pub attachments: Vec<Attachment>,
    pub by: Actor,
    /// What the journal says of it.
    pub delivery: MessageDelivery,
    /// It waits for the end of a turn, whatever the harness could do.
    pub hold: bool,
    /// It can be changed until the agent really has it, also when the harness takes messages
    /// during a turn: its delivery is journaled then, not before.
    pub tracked: bool,
}

#[derive(Debug, Default)]
struct State {
    waiting: Vec<InboxMessage>,
    /// "Send now": this one goes alone, before the others.
    first: Option<String>,
    /// A turn runs, which the human can stop.
    turn: bool,
    closed: bool,
}

#[derive(Debug)]
pub(crate) struct Mailbox {
    agent: String,
    state: Mutex<State>,
    /// Something changed: one permit, for the driver.
    news: Notify,
    /// The human wants the running turn to stop.
    stop: watch::Sender<bool>,
}

impl Mailbox {
    pub fn new(agent: impl Into<String>) -> Self {
        Self {
            agent: agent.into(),
            state: Mutex::default(),
            news: Notify::new(),
            stop: watch::Sender::new(false),
        }
    }

    // -- The API ------------------------------------------------------------

    /// Adds a message, once `journal` has written it.
    pub fn push(
        &self,
        mut message: InboxMessage,
        journal: impl FnOnce() -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        {
            let mut state = lock(&self.state);
            if state.closed {
                return Err(EngineError::AgentNotRunning(self.agent.clone()));
            }
            journal()?;
            // The harness takes nothing during a turn: it waits like one the human holds.
            message.hold |= state.turn
                && message.delivery == MessageDelivery::NextTurn
                && !message.tracked
                && !self.is_stop_asked();
            state.waiting.push(message);
        }
        self.news.notify_one();
        Ok(())
    }

    /// A message the journal has already, and nobody read: it goes now, once.
    pub fn push_again(&self, message: InboxMessage) -> Result<(), EngineError> {
        {
            let mut state = lock(&self.state);
            if state.closed {
                return Err(EngineError::AgentNotRunning(self.agent.clone()));
            }
            match state.waiting.iter_mut().find(|m| m.id == message.id) {
                Some(known) => known.hold = message.hold,
                None => state.waiting.push(message),
            }
        }
        self.news.notify_one();
        Ok(())
    }

    /// Changes the text of a waiting message, once `journal` has written it.
    pub fn edit(
        &self,
        id: &str,
        text: String,
        journal: impl FnOnce() -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let mut state = lock(&self.state);
        let at = position(&state, id)?;
        let mut message = state.waiting[at].message.clone();
        message.text = text;
        crate::messages::validate(&message, true)?;
        journal()?;
        state.waiting[at].message = message;
        Ok(())
    }

    /// Takes a waiting message back, once `journal` has written it.
    pub fn remove(
        &self,
        id: &str,
        journal: impl FnOnce() -> Result<(), EngineError>,
    ) -> Result<(), EngineError> {
        let mut state = lock(&self.state);
        let at = position(&state, id)?;
        journal()?;
        state.waiting.remove(at);
        state.first.take_if(|first| first == id);
        Ok(())
    }

    /// "Send now": the message goes before the others, and the running turn stops for it.
    pub fn send_now(&self, id: &str) -> Result<(), EngineError> {
        {
            let mut state = lock(&self.state);
            position(&state, id)?;
            state.first = Some(id.to_owned());
            if state.turn {
                self.ask_stop(&mut state);
            }
        }
        self.news.notify_one();
        Ok(())
    }

    pub fn stop_turn(&self) -> Result<(), EngineError> {
        {
            let mut state = lock(&self.state);
            if !state.turn {
                return Err(EngineError::NoTurn(self.agent.clone()));
            }
            self.ask_stop(&mut state);
        }
        self.news.notify_one();
        Ok(())
    }

    /// What waits at that moment keeps waiting after the stop.
    fn ask_stop(&self, state: &mut State) {
        for message in &mut state.waiting {
            message.hold = true;
        }
        self.stop.send_replace(true);
    }

    pub fn turn_runs(&self) -> bool {
        lock(&self.state).turn
    }

    /// The agent is over: nobody reads it any more.
    pub fn is_closed(&self) -> bool {
        lock(&self.state).closed
    }

    /// Wakes the driver up: something it follows elsewhere (the settings) changed.
    pub fn nudge(&self) {
        self.news.notify_one();
    }

    // -- The driver ---------------------------------------------------------

    /// Resolves when something may have changed.
    pub async fn news(&self) {
        self.news.notified().await;
    }

    /// Resolves when the human wants the running turn to stop.
    pub async fn stop_asked(&self) {
        // The sender lives in `self`.
        let _ = self.stop.subscribe().wait_for(|stop| *stop).await;
    }

    pub fn is_stop_asked(&self) -> bool {
        *self.stop.borrow()
    }

    pub fn begin_turn(&self) {
        lock(&self.state).turn = true;
    }

    /// Returns whether the human had asked to stop the turn.
    pub fn end_turn(&self) -> bool {
        let mut state = lock(&self.state);
        state.turn = false;
        self.stop.send_replace(false)
    }

    pub fn has_messages(&self) -> bool {
        !lock(&self.state).waiting.is_empty()
    }

    /// Whether [`Self::take_call`] has something.
    pub fn is_called(&self) -> bool {
        let state = lock(&self.state);
        state.first.is_some() || state.waiting.iter().any(|m| !m.hold)
    }

    /// For the running turn: what does not have to wait for its end.
    pub fn take_mid_turn(&self) -> Vec<InboxMessage> {
        if self.is_stop_asked() {
            return Vec::new();
        }
        lock(&self.state)
            .waiting
            .extract_if(.., |m| !m.hold)
            .collect()
    }

    /// For the next turn: everything, or the message to send now alone.
    pub fn take_next(&self) -> Vec<InboxMessage> {
        let mut state = lock(&self.state);
        match take_first(&mut state) {
            Some(first) => vec![first],
            None => std::mem::take(&mut state.waiting),
        }
    }

    /// For an agent the human stopped: only what they sent since, or want sent now.
    pub fn take_call(&self) -> Vec<InboxMessage> {
        let mut state = lock(&self.state);
        match take_first(&mut state) {
            Some(first) => vec![first],
            None => state.waiting.extract_if(.., |m| !m.hold).collect(),
        }
    }

    /// These messages wait until the human calls the agent.
    pub fn hold(&self, ids: &[String]) {
        for message in &mut lock(&self.state).waiting {
            message.hold |= ids.contains(&message.id);
        }
    }

    /// Messages the agent did not read after all wait again, before the others.
    pub fn put_back(&self, messages: Vec<InboxMessage>) {
        lock(&self.state).waiting.splice(0..0, messages);
    }

    /// The human stopped the turn: the `unread` messages of it wait again. Returns the ids of
    /// the messages that wait although the journal says the agent got them.
    pub fn hold_unread(&self, mut unread: Vec<InboxMessage>) -> Vec<String> {
        for message in &mut unread {
            message.hold = true;
            message.delivery = MessageDelivery::Immediate;
        }
        self.put_back(unread);
        lock(&self.state)
            .waiting
            .iter_mut()
            .filter(|m| m.hold && m.delivery == MessageDelivery::Immediate)
            .map(|m| {
                m.delivery = MessageDelivery::NextTurn;
                m.id.clone()
            })
            .collect()
    }

    /// The agent is over, unless somebody just wrote to it. True when it is closed.
    pub fn close_if_empty(&self) -> bool {
        let mut state = lock(&self.state);
        state.closed |= state.waiting.is_empty();
        state.closed
    }

    /// The agent is over. Returns what it never read.
    pub fn close(&self) -> Vec<InboxMessage> {
        let mut state = lock(&self.state);
        state.closed = true;
        state.turn = false;
        std::mem::take(&mut state.waiting)
    }
}

fn position(state: &State, id: &str) -> Result<usize, EngineError> {
    state
        .waiting
        .iter()
        .position(|m| m.id == id)
        .ok_or_else(|| EngineError::MessageDelivered(id.to_owned()))
}

fn take_first(state: &mut State) -> Option<InboxMessage> {
    let first = state.first.take()?;
    let at = state.waiting.iter().position(|m| m.id == first)?;
    Some(state.waiting.remove(at))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn message(id: &str, hold: bool) -> InboxMessage {
        InboxMessage {
            id: id.to_owned(),
            message: UserMessage::text(id),
            attachments: Vec::new(),
            by: Actor::Human,
            delivery: MessageDelivery::NextTurn,
            hold,
            tracked: false,
        }
    }

    fn mailbox(messages: &[(&str, bool)]) -> Mailbox {
        let mailbox = Mailbox::new("dev-1");
        for (id, hold) in messages {
            mailbox.push(message(id, *hold), || Ok(())).unwrap();
        }
        mailbox
    }

    fn ids(messages: &[InboxMessage]) -> Vec<&str> {
        messages.iter().map(|m| m.id.as_str()).collect()
    }

    #[test]
    fn a_delivered_message_can_no_longer_change() {
        let mailbox = mailbox(&[("a", true)]);
        mailbox.edit("a", "better".into(), || Ok(())).unwrap();
        assert_eq!(mailbox.take_next()[0].message.text, "better");
        let unwritten = || panic!("not journaled");
        assert!(matches!(
            mailbox.edit("a", "late".into(), unwritten),
            Err(EngineError::MessageDelivered(id)) if id == "a"
        ));
        assert!(matches!(
            mailbox.remove("a", unwritten),
            Err(EngineError::MessageDelivered(_))
        ));
        assert!(matches!(
            mailbox.send_now("a"),
            Err(EngineError::MessageDelivered(_))
        ));
    }

    #[test]
    fn an_edit_that_cannot_be_journaled_changes_nothing() {
        let mailbox = mailbox(&[("a", true)]);
        let fail = || Err(EngineError::Invalid("disk".into()));
        assert!(mailbox.edit("a", "x".into(), fail).is_err());
        assert!(mailbox.remove("a", fail).is_err());
        assert!(mailbox.edit("a", "  ".into(), || Ok(())).is_err());
        assert_eq!(mailbox.take_next()[0].message.text, "a");
    }

    #[test]
    fn the_message_to_send_now_goes_alone() {
        let mailbox = mailbox(&[("a", true), ("b", true)]);
        mailbox.begin_turn();
        mailbox.send_now("b").unwrap();
        assert!(mailbox.is_stop_asked() && mailbox.is_called());
        assert!(mailbox.end_turn());
        assert!(!mailbox.is_stop_asked());
        assert_eq!(ids(&mailbox.take_call()), ["b"]);
        assert!(!mailbox.is_called(), "the other one still waits");
        assert_eq!(ids(&mailbox.take_next()), ["a"]);
    }

    #[test]
    fn a_stopped_agent_only_hears_what_is_new() {
        let mailbox = mailbox(&[("a", false)]);
        mailbox.begin_turn();
        mailbox.stop_turn().unwrap();
        mailbox.push(message("b", false), || Ok(())).unwrap();
        assert!(mailbox.take_mid_turn().is_empty(), "the turn is ending");
        mailbox.end_turn();
        assert!(matches!(mailbox.stop_turn(), Err(EngineError::NoTurn(_))));
        assert_eq!(ids(&mailbox.take_call()), ["b"]);
        assert_eq!(mailbox.hold_unread(vec![message("z", false)]), ["z"]);
        assert!(!mailbox.is_called());
        assert_eq!(ids(&mailbox.close()), ["z", "a"]);
        assert!(mailbox.push(message("c", false), || Ok(())).is_err());
    }

    #[test]
    fn a_tracked_message_goes_in_the_running_turn_and_can_be_changed_until_then() {
        let mailbox = mailbox(&[]);
        mailbox.begin_turn();
        mailbox.push(message("held", false), || Ok(())).unwrap();
        let tracked = InboxMessage {
            tracked: true,
            ..message("points", false)
        };
        mailbox.push(tracked, || Ok(())).unwrap();
        mailbox
            .edit("points", "other words".to_owned(), || Ok(()))
            .unwrap();
        let taken = mailbox.take_mid_turn();
        assert_eq!(ids(&taken), ["points"]);
        assert_eq!(taken[0].message.text, "other words");
        assert!(matches!(
            mailbox.remove("points", || Ok(())),
            Err(EngineError::MessageDelivered(_))
        ));
    }
}
