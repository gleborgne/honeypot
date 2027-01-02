//! The messages the human sent and the conversation does not show yet. Each one is on screen at
//! once, and gives its place to the real one as soon as what the service says holds its id. One
//! that is refused gives its words back.

use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use honeypot_client::board::TaskThread;
use honeypot_client::{ConversationRef, OutgoingMessage, TranscriptEntry, TranscriptItem};
use honeypot_core::projection::ThreadItem;
use honeypot_core::{ProjectId, TaskId};

use crate::points::human_words;

/// A message the service has, but that never comes with its id (an older service on another
/// machine), leaves the screen after this.
const KEPT: Duration = Duration::from_secs(5);

/// The conversation a message is written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Talk(ConversationRef),
    /// A task, without naming an agent.
    Task(TaskId),
    /// The conversation of a project, which its first message opens.
    Project(ProjectId),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Stage {
    Sending,
    /// The service has it.
    Taken(Instant),
    /// The conversation shows it, whatever the answer will be.
    Shown,
}

/// A message on its way. `W`: what the screen keeps with it.
#[derive(Debug)]
pub struct Leaving<W> {
    pub place: Place,
    pub message: OutgoingMessage,
    pub with: W,
    stage: Stage,
}

impl<W> Leaving<W> {
    pub fn id(&self) -> &str {
        self.message.id.as_deref().unwrap_or_default()
    }

    /// What it says, as the conversation will show it.
    pub fn words(&self) -> String {
        human_words(&self.message.text)
    }
}

/// The turn of a message: those written before it in the same conversation go first.
pub struct Turn {
    before: Option<Receiver<()>>,
    _over: Sender<()>,
}

impl Turn {
    /// Blocks until the message before is over, sent or not. To keep until this one is over too.
    pub fn wait(&self) {
        if let Some(before) = &self.before {
            // Nothing is ever said: the other side goes away.
            let _ = before.recv();
        }
    }
}

#[derive(Debug)]
pub struct Outbox<W> {
    leaving: Vec<Leaving<W>>,
    /// Refused, and not back in a field yet.
    refused: Vec<Leaving<W>>,
    /// Given back: sent again as it was, a message keeps its id, and the service that had it
    /// after all does nothing twice.
    given: Vec<(Place, OutgoingMessage)>,
    last: Vec<(Place, Receiver<()>)>,
}

impl<W> Default for Outbox<W> {
    fn default() -> Self {
        Self {
            leaving: Vec::new(),
            refused: Vec::new(),
            given: Vec::new(),
            last: Vec::new(),
        }
    }
}

impl<W> Outbox<W> {
    /// The message as it goes, with its id, and its turn.
    pub fn leave(
        &mut self,
        place: Place,
        mut message: OutgoingMessage,
        with: W,
    ) -> (OutgoingMessage, Turn) {
        let known = self.given.iter().position(|(at, given)| {
            *at == place && given.text == message.text && given.images == message.images
        });
        message.id = match known {
            Some(ix) => self.given.remove(ix).1.id,
            None => Some(honeypot_core::sent::new_message_id()),
        };
        let (over, next) = channel();
        let before = self.last.iter().position(|(at, _)| *at == place);
        let before = before.map(|ix| self.last.swap_remove(ix).1);
        self.last.push((place.clone(), next));
        self.leaving.push(Leaving {
            place,
            message: message.clone(),
            with,
            stage: Stage::Sending,
        });
        (
            message,
            Turn {
                before,
                _over: over,
            },
        )
    }

    /// The service has it: it stays until the conversation shows it.
    pub fn taken(&mut self, id: &str) {
        self.leaving.retain_mut(|leaving| {
            if leaving.id() != id {
                return true;
            }
            if leaving.stage == Stage::Sending {
                leaving.stage = Stage::Taken(Instant::now());
            }
            leaving.stage != Stage::Shown
        });
    }

    /// Refused, or no answer came. `false`: the conversation shows it, so it went through.
    pub fn refused(&mut self, id: &str) -> bool {
        let Some(ix) = self.leaving.iter().position(|l| l.id() == id) else {
            return false;
        };
        let leaving = self.leaving.remove(ix);
        let lost = leaving.stage != Stage::Shown;
        if lost {
            self.refused.push(leaving);
        }
        lost
    }

    /// The refused messages whose words can go back in a field now.
    pub fn give_back(&mut self, can: impl Fn(&Leaving<W>) -> bool) -> Vec<Leaving<W>> {
        let (back, rest) = self.refused.drain(..).partition(can);
        self.refused = rest;
        for leaving in &back {
            let leaving: &Leaving<W> = leaving;
            let given = (leaving.place.clone(), leaving.message.clone());
            self.given.push(given);
        }
        // Only the last ones can still be as they were in their field.
        let extra = self.given.len().saturating_sub(8);
        self.given.drain(..extra);
        back
    }

    /// The conversations with a message on its way.
    pub fn places(&self) -> Vec<Place> {
        let mut places: Vec<Place> = Vec::new();
        for leaving in &self.leaving {
            if !places.contains(&leaving.place) {
                places.push(leaving.place.clone());
            }
        }
        places
    }

    pub fn is_empty(&self) -> bool {
        self.leaving.is_empty() && self.refused.is_empty()
    }

    /// What to draw after what this conversation says; `known`: the ids it holds.
    pub fn at<'a>(&'a self, place: &'a Place, known: &'a HashSet<String>) -> Vec<&'a Leaving<W>> {
        (self.leaving.iter())
            .filter(|l| l.place == *place && l.stage != Stage::Shown && !known.contains(l.id()))
            .collect()
    }

    /// Lets go what the conversation shows by itself.
    pub fn settle(&mut self, place: &Place, known: &HashSet<String>, now: Instant) {
        self.leaving.retain_mut(|leaving| {
            let shown = leaving.place == *place && known.contains(leaving.id());
            match leaving.stage {
                Stage::Taken(at) => !shown && now.duration_since(at) < KEPT,
                _ if shown => {
                    leaving.stage = Stage::Shown;
                    true
                }
                // It was shown, then taken back: it still waits for its answer.
                _ => true,
            }
        });
    }
}

/// The ids of what the human wrote to an agent or in a chat.
pub fn said(entries: &[TranscriptEntry]) -> impl Iterator<Item = &str> {
    entries.iter().filter_map(|entry| match &entry.item {
        TranscriptItem::HumanMessage { id, .. } => Some(id.as_str()),
        _ => None,
    })
}

/// The same for a task, where a message may have answered a question.
pub fn written(thread: &TaskThread) -> impl Iterator<Item = &str> {
    thread.entries.iter().filter_map(|entry| match &entry.item {
        ThreadItem::Message { message, .. } => message.as_deref(),
        ThreadItem::Question { answer, .. } => answer.as_ref()?.message.as_deref(),
        _ => None,
    })
}

/// The field once the words of a refused message are back: before what was typed since.
pub fn words_back(sent: &str, now: &str) -> String {
    match (sent.is_empty(), now.trim().is_empty()) {
        (_, true) => sent.to_owned(),
        (true, _) => now.to_owned(),
        _ => format!("{sent}\n\n{now}"),
    }
}

#[cfg(test)]
mod tests;
