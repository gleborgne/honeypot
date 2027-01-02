//! What an agent is writing, before its message is complete. It lives in memory only: the journal
//! says the whole message once it is there.
//!
//! Shown by finished paragraphs, never by words: a text that grows under the eyes at each word is
//! hard to read, and a phone on a poor network would pay a whole packet for each of them.

use std::collections::HashMap;
use std::sync::Mutex;

use honeypot_harness::HarnessEvent;
use jiff::Timestamp;

use crate::sync::lock;

/// A list or a table without an empty line in it is cut at the end of a line from here on.
const LONG: usize = 600;

/// The paragraphs an agent finished of a message that is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The last event of the journal when the message began: one the agent said after that is this
    /// one, complete.
    pub after: u64,
    pub at: Timestamp,
    pub text: String,
}

/// The run or the chat, and its agent.
type Who = (String, String);

#[derive(Default)]
pub(crate) struct Typing(Mutex<HashMap<Who, Typist>>);

struct Typist {
    typed: Typed,
    /// What came after the last finished paragraph.
    rest: String,
}

impl Typing {
    /// A piece of text came. Gives the paragraphs it finished, if any.
    pub fn add(
        &self,
        place: &str,
        agent: &str,
        piece: &str,
        last_seq: impl FnOnce() -> u64,
    ) -> Option<String> {
        let mut all = lock(&self.0);
        let typist = (all.entry((place.to_owned(), agent.to_owned()))).or_insert_with(|| Typist {
            typed: Typed {
                after: last_seq(),
                at: Timestamp::now(),
                text: String::new(),
            },
            rest: String::new(),
        });
        typist.rest.push_str(piece);
        // Only the end of a line can finish something.
        if !piece.contains('\n') {
            return None;
        }
        let end = finished(&typist.rest);
        if end == 0 {
            return None;
        }
        let more = typist.rest[..end].to_owned();
        typist.rest.drain(..end);
        typist.typed.text.push_str(&more);
        Some(more)
    }

    pub fn read(&self, place: &str, agent: &str) -> Option<Typed> {
        let all = lock(&self.0);
        let typist = all.get(&(place.to_owned(), agent.to_owned()))?;
        (!typist.typed.text.trim().is_empty()).then(|| typist.typed.clone())
    }

    pub fn clear(&self, place: &str, agent: &str) {
        lock(&self.0).remove(&(place.to_owned(), agent.to_owned()));
    }

    /// Nothing is left of a message once the turn is over, however it ends.
    pub fn until_over(&self, place: &str, agent: &str) -> UntilOver<'_> {
        UntilOver(self, (place.to_owned(), agent.to_owned()))
    }
}

pub(crate) struct UntilOver<'a>(&'a Typing, Who);

impl Drop for UntilOver<'_> {
    fn drop(&mut self) {
        self.0.clear(&self.1.0, &self.1.1);
    }
}

/// Whether the message being written is over once this event is handled: it is in the journal, or
/// it never will be.
pub(crate) fn ends_message(event: &HarnessEvent) -> bool {
    match event {
        HarnessEvent::Message { .. }
        | HarnessEvent::ToolCall { .. }
        | HarnessEvent::TurnStopped { .. }
        | HarnessEvent::TurnCompleted { .. }
        | HarnessEvent::SignedOut { .. }
        | HarnessEvent::QuotaExhausted { .. }
        | HarnessEvent::Error { .. }
        | HarnessEvent::Exited { .. } => true,
        HarnessEvent::SessionStarted { .. }
        | HarnessEvent::MessageDelta { .. }
        | HarnessEvent::Image { .. }
        | HarnessEvent::ToolResult { .. }
        | HarnessEvent::Plan { .. }
        | HarnessEvent::PermissionRequested { .. }
        | HarnessEvent::ContextUse { .. }
        | HarnessEvent::Compacted { .. }
        | HarnessEvent::BackgroundCommand(_)
        | HarnessEvent::OnlyForGood { .. }
        | HarnessEvent::SettingsRefused { .. }
        | HarnessEvent::Limits { .. } => false,
    }
}

/// Where the last finished paragraph of a text ends: after an empty line, or after any line when
/// it is long. Never inside a block of code, which would be drawn as something else.
fn finished(text: &str) -> usize {
    let (mut end, mut at) = (0, 0);
    let mut fence: Option<&str> = None;
    for line in text.split_inclusive('\n') {
        if !line.ends_with('\n') {
            break;
        }
        at += line.len();
        let words = line.trim();
        let marks = |mark: char| words.len() - words.trim_start_matches(mark).len();
        let opens = ['`', '~'].into_iter().find(|mark| marks(*mark) >= 3);
        match (fence, opens) {
            (None, Some(mark)) => fence = Some(&words[..marks(mark)]),
            // Closed by at least as many marks, and nothing after them.
            (Some(open), Some(mark)) if words.starts_with(open) && marks(mark) == words.len() => {
                fence = None;
                end = at;
            }
            (None, None) if words.is_empty() || at - end >= LONG => end = at,
            _ => {}
        }
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cut(text: &str) -> (&str, &str) {
        text.split_at(finished(text))
    }

    #[test]
    fn a_paragraph_is_finished_by_an_empty_line() {
        assert_eq!(cut("One."), ("", "One."));
        assert_eq!(cut("One.\nStill one."), ("", "One.\nStill one."));
        assert_eq!(cut("One.\n\nTwo"), ("One.\n\n", "Two"));
        assert_eq!(cut("One.\n\nTwo.\n  \nThr"), ("One.\n\nTwo.\n  \n", "Thr"));
    }

    #[test]
    fn a_block_of_code_is_shown_whole() {
        let open = "See:\n\n```rust\nfn a() {}\n\nfn b() {}\n";
        assert_eq!(cut(open).1, "```rust\nfn a() {}\n\nfn b() {}\n");
        let closed = format!("{open}```\n");
        assert_eq!(cut(&closed).1, "");
        // Three marks inside a block opened by four do not close it.
        assert_eq!(cut("````\n```\n\n").0, "");
        assert_eq!(cut("````\n```\n\n````\n").1, "");
    }

    #[test]
    fn a_long_list_does_not_wait_for_its_end() {
        let list = "- an item of this list\n".repeat(60);
        let (shown, rest) = cut(&list);
        assert!(shown.len() >= LONG && shown.ends_with('\n'), "{rest}");
    }

    #[test]
    fn pieces_give_the_same_text_as_the_message() {
        let typing = Typing::default();
        let message = "First é.\n\nSecond 🙂.\n\n```\ncode\n\n```\nThe end.";
        let mut told = String::new();
        for piece in message.chars() {
            let more = typing.add("run", "dev", &piece.to_string(), || 7);
            told.extend(more);
        }
        assert_eq!(told, "First é.\n\nSecond 🙂.\n\n```\ncode\n\n```\n");
        let typed = typing.read("run", "dev").expect("typed");
        assert_eq!((typed.after, typed.text), (7, told));
        assert_eq!(typing.read("run", "other"), None);
        typing.clear("run", "dev");
        assert_eq!(typing.read("run", "dev"), None);
    }
}
