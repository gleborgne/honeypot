//! The rounds of a point: each time it was sent, and what came of it.
//!
//! A round ends with the opinion of the human. "To do again" closes it with their note; the next
//! sending opens another one, and the old answer stays with its proof.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::TaskPoint;
use crate::{Actor, AgentRef, ExecutionId, ItemStatus};

/// One sending of a point and what came of it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PointRound {
    /// The run it went to. `None` when nobody sent it: an agent took it by itself.
    pub execution: Option<ExecutionId>,
    /// The agent it was sent to, for a message.
    pub agent: Option<String>,
    /// The message that carries it.
    pub message: Option<String>,
    pub sent_at: Option<Timestamp>,
    /// When it was in something an agent read.
    pub received_at: Option<Timestamp>,
    /// The agent that works on it, as far as it is known.
    pub worker: Option<AgentRef>,
    /// When that agent said it had started.
    pub started_at: Option<Timestamp>,
    pub answer: Option<PointAnswer>,
    pub opinion: Option<PointOpinion>,
}

/// What an agent says it did. Its proof (pictures, commands) is in the text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointAnswer {
    pub at: Timestamp,
    pub by: Actor,
    pub status: ItemStatus,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Another agent looked at it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_by: Option<Actor>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointOpinion {
    pub at: Timestamp,
    pub good: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The version of the work the human had before them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen: Option<String>,
}

/// Where a point was before the human judged or dropped it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointUndo {
    pub status: ItemStatus,
    #[serde(default)]
    pub done_by: Option<Actor>,
    /// It was judged, not dropped.
    #[serde(default)]
    pub judged: bool,
}

/// What a sending put aside, until something reads it: taken back, it leaves no trace.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BeforeSending {
    pub undo: Vec<PointUndo>,
    /// The agent in charge.
    pub agent: Option<AgentRef>,
}

/// Where a sending goes.
#[derive(Debug, Clone, Copy)]
pub struct SentTo<'a> {
    pub execution: &'a ExecutionId,
    /// A message to an agent, with its id: nothing says yet that it was read. Without it the
    /// points are in the first words of the run: received as soon as sent.
    pub message: Option<(&'a str, &'a str)>,
}

impl TaskPoint {
    /// The round that is not judged yet.
    pub fn open_round(&self) -> Option<&PointRound> {
        self.rounds.last().filter(|round| round.opinion.is_none())
    }

    /// What the human thinks of the last answer.
    pub fn opinion(&self) -> Option<&PointOpinion> {
        self.rounds.last()?.opinion.as_ref()
    }

    /// Something an agent read holds it: it can no longer be as if it was never asked.
    pub fn was_received(&self) -> bool {
        self.rounds.iter().any(|round| round.received_at.is_some())
    }

    /// The message that carries it, while nothing read it.
    pub fn carried_by(&self) -> Option<(&ExecutionId, &str, &str)> {
        let round = self.open_round().filter(|r| r.received_at.is_none())?;
        Some((
            round.execution.as_ref()?,
            round.agent.as_deref()?,
            round.message.as_deref()?,
        ))
    }

    /// It goes out: a new round.
    pub fn send(&mut self, at: Timestamp, to: SentTo<'_>) {
        let before = BeforeSending {
            undo: std::mem::take(&mut self.undo),
            // It has the point no more: the one that reads this sending has it.
            agent: self.item.agent.take(),
        };
        self.before = to.message.is_some().then_some(before);
        self.promised = None;
        self.submitted = Some(to.execution.clone());
        if self.item.status == ItemStatus::Doing && !self.rounds.is_empty() {
            // Said by the agent of the round before.
            self.item.status = ItemStatus::Todo;
        }
        self.rounds.push(PointRound {
            execution: Some(to.execution.clone()),
            agent: to.message.map(|(agent, _)| agent.to_owned()),
            message: to.message.map(|(_, message)| message.to_owned()),
            sent_at: Some(at),
            received_at: to.message.is_none().then_some(at),
            ..PointRound::default()
        });
    }

    pub fn receive(&mut self, at: Timestamp, by: &AgentRef) {
        let Some(round) = self.rounds.last_mut().filter(|r| r.opinion.is_none()) else {
            return;
        };
        if round.received_at.is_none() {
            round.received_at = Some(at);
            round.worker = Some(by.clone());
            self.before = None;
        }
    }

    /// The sending was cancelled before anything read it.
    pub(super) fn take_back(&mut self) {
        let unread = self.open_round().is_some_and(|r| r.received_at.is_none());
        if unread {
            self.rounds.pop();
            self.submitted = None;
            if let Some(before) = self.before.take() {
                self.item.agent = before.agent;
                // What the human did since comes after.
                self.undo.splice(..0, before.undo);
            }
        }
    }

    /// What somebody says about it. An old journal holds the opinion of the human this way too.
    pub fn update(
        &mut self,
        at: Timestamp,
        by: &Actor,
        status: ItemStatus,
        note: Option<&String>,
        agent: Option<&AgentRef>,
    ) {
        if *by == Actor::Human {
            let answered = self.item.status.is_handled();
            match status {
                ItemStatus::Done | ItemStatus::Verified => {
                    return self.judge(at, true, note.cloned(), None);
                }
                ItemStatus::Todo if answered && self.item.status != ItemStatus::Dropped => {
                    return self.judge(at, false, note.cloned(), None);
                }
                ItemStatus::Dropped => return self.drop_it(at, note.cloned()),
                ItemStatus::Todo | ItemStatus::Doing => {}
            }
        } else {
            self.answered(at, by, status, note);
        }
        self.item.update(at, by, status, note, agent);
        if let (Some(agent), Some(round)) = (agent, self.rounds.last_mut()) {
            round.worker = Some(agent.clone());
        }
    }

    /// An agent, or the concierge, says where it is with the point.
    fn answered(&mut self, at: Timestamp, by: &Actor, status: ItemStatus, note: Option<&String>) {
        self.undo.clear();
        self.before = None;
        self.promised = None;
        let agent = by.agent();
        if self.open_round().is_none() {
            if agent.is_none() && !status.is_handled() {
                return;
            }
            self.rounds.push(PointRound {
                execution: agent.map(|a| a.execution.clone()),
                ..PointRound::default()
            });
        }
        let round = self.rounds.last_mut().expect("a round is open");
        round.received_at.get_or_insert(at);
        if let Some(agent) = agent {
            // The one that checks the work of another does not take its place.
            if status != ItemStatus::Verified || round.worker.is_none() {
                round.worker = Some(agent.clone());
            }
        }
        match status {
            ItemStatus::Doing => {
                round.started_at.get_or_insert(at);
            }
            ItemStatus::Verified if round.answer.is_some() => {
                let answer = round.answer.as_mut().expect("just seen");
                answer.status = status;
                answer.checked_by = Some(by.clone());
            }
            ItemStatus::Done | ItemStatus::Verified | ItemStatus::Dropped => {
                round.answer = Some(PointAnswer {
                    at,
                    by: by.clone(),
                    status,
                    text: note.cloned(),
                    checked_by: None,
                });
            }
            ItemStatus::Todo => {}
        }
    }

    pub fn judge(&mut self, at: Timestamp, good: bool, note: Option<String>, seen: Option<String>) {
        if self.opinion().is_none() {
            self.undo.push(PointUndo {
                status: self.item.status,
                done_by: self.item.done_by.clone(),
                judged: true,
            });
        }
        if self.rounds.is_empty() {
            self.rounds.push(PointRound::default());
        }
        let round = self.rounds.last_mut().expect("never empty");
        round.opinion = Some(PointOpinion {
            at,
            good,
            note: note.clone(),
            seen,
        });
        self.promised = None;
        let status = match good {
            true => ItemStatus::Verified,
            false => ItemStatus::Todo,
        };
        if !good {
            self.submitted = None;
        }
        self.item
            .update(at, &Actor::Human, status, note.as_ref(), None);
    }

    pub fn drop_it(&mut self, at: Timestamp, reason: Option<String>) {
        if self.item.status == ItemStatus::Dropped {
            return;
        }
        self.undo.push(PointUndo {
            status: self.item.status,
            done_by: self.item.done_by.clone(),
            judged: false,
        });
        self.promised = None;
        let dropped = ItemStatus::Dropped;
        self.item
            .update(at, &Actor::Human, dropped, reason.as_ref(), None);
    }

    /// Undoes the last drop or judgement. A point an agent dropped is to be done again.
    pub(super) fn restore(&mut self, at: Timestamp) {
        if self.moved_to.is_some() {
            return;
        }
        let dropped = self.item.status == ItemStatus::Dropped;
        let undo = self.undo.pop();
        if !dropped && undo.is_none() {
            return;
        }
        let judged = undo.as_ref().is_some_and(|u| u.judged);
        if judged && let Some(round) = self.rounds.last_mut() {
            round.opinion = None;
            self.submitted = round.execution.clone();
        }
        let (status, done_by) = match undo {
            Some(undo) => (undo.status, undo.done_by),
            None => (ItemStatus::Todo, None),
        };
        self.item.update(at, &Actor::Human, status, None, None);
        self.item.done_by = done_by;
    }
}

#[cfg(test)]
mod tests;
