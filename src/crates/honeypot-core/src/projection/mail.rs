//! The messages between the agents of a run that still matter: those waiting for their reader,
//! and the requests, whatever became of them.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::{AgentMailSent, MailOutcome};

use super::ExecutionState;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MailRecord {
    /// Its text is dropped once it is settled: the journal has it.
    pub mail: AgentMailSent,
    pub sent_at: Timestamp,
    /// `None`: it waits.
    #[serde(default)]
    pub outcome: Option<MailOutcome>,
}

/// The requests other agents sent to one agent.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestCount {
    /// It has not received them yet.
    #[serde(default)]
    pub waiting: usize,
    /// It ended without having received them.
    #[serde(default)]
    pub lost: usize,
}

impl ExecutionState {
    pub(super) fn mail_sent(&mut self, mail: &AgentMailSent, sent_at: Timestamp) {
        if self.mail.iter().any(|m| m.mail.id == mail.id) {
            return;
        }
        self.mail.push(MailRecord {
            mail: mail.clone(),
            sent_at,
            outcome: None,
        });
    }

    pub(super) fn mail_settled(&mut self, id: &str, outcome: MailOutcome) {
        let Some(at) = self.mail.iter().position(|m| m.mail.id == id) else {
            return;
        };
        let record = &mut self.mail[at];
        // An outcome is final, except that what was handed over may be answered.
        match record.outcome {
            None => {}
            Some(MailOutcome::Submitted) if outcome == MailOutcome::Answered => {}
            Some(_) => return,
        }
        if record.mail.needs_reply {
            record.outcome = Some(outcome);
            record.mail.text.clear();
        } else {
            self.mail.remove(at);
        }
    }

    /// The run is over: nobody reads what still waits.
    pub(super) fn mail_over(&mut self) {
        let waiting: Vec<String> = self
            .mail
            .iter()
            .filter(|m| m.outcome.is_none())
            .map(|m| m.mail.id.clone())
            .collect();
        for id in waiting {
            self.mail_settled(&id, MailOutcome::Undelivered);
        }
    }

    /// The requests of other agents to `agent`.
    pub fn requests_to(&self, agent: &str) -> RequestCount {
        let count = |outcome| {
            self.mail
                .iter()
                .filter(|m| m.mail.to == agent && m.mail.needs_reply && m.outcome == outcome)
                .count()
        };
        RequestCount {
            waiting: count(None),
            lost: count(Some(MailOutcome::Undelivered)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ExecutionStatus;
    use crate::event::ExecutionEvent;
    use crate::projection::Projection;
    use crate::projection::test_util::envelopes;

    fn sent(id: &str, needs_reply: bool) -> ExecutionEvent {
        ExecutionEvent::AgentMailSent(AgentMailSent {
            id: id.into(),
            to: "dev-1".into(),
            from: "lead-2".into(),
            from_name: "lead".into(),
            text: "Which port?".into(),
            needs_reply,
            reply_to: None,
        })
    }

    fn settled(id: &str, outcome: MailOutcome) -> ExecutionEvent {
        ExecutionEvent::AgentMailSettled {
            message: id.into(),
            outcome,
        }
    }

    fn state(events: Vec<ExecutionEvent>) -> ExecutionState {
        ExecutionState::replay(&envelopes(events))
    }

    #[test]
    fn requests_are_followed_to_their_outcome_and_news_is_forgotten() {
        let state = state(vec![
            sent("news", false),
            sent("a", true),
            sent("b", true),
            settled("news", MailOutcome::Submitted),
            settled("a", MailOutcome::Submitted),
            settled("a", MailOutcome::Answered),
            // Too late, and unknown.
            settled("a", MailOutcome::Undelivered),
            settled("x", MailOutcome::Submitted),
        ]);
        let outcomes: Vec<_> = state
            .mail
            .iter()
            .map(|m| (&*m.mail.id, m.outcome))
            .collect();
        assert_eq!(outcomes, [("a", Some(MailOutcome::Answered)), ("b", None)]);
        assert_eq!(state.mail[1].mail.text, "Which port?");
        let count = RequestCount {
            waiting: 1,
            lost: 0,
        };
        assert_eq!(state.requests_to("dev-1"), count);
        assert_eq!(state.requests_to("lead-2"), RequestCount::default());
    }

    #[test]
    fn what_waits_is_lost_with_the_run_but_not_with_the_service() {
        let status = |status| ExecutionEvent::StatusChanged {
            status,
            reason: None,
        };
        let cut = state(vec![sent("a", true), status(ExecutionStatus::Interrupted)]);
        assert_eq!(cut.requests_to("dev-1").waiting, 1);
        let over = state(vec![
            sent("a", true),
            sent("news", false),
            status(ExecutionStatus::Failed),
        ]);
        let count = RequestCount {
            waiting: 0,
            lost: 1,
        };
        assert_eq!(over.requests_to("dev-1"), count);
        assert_eq!(over.mail.len(), 1);
    }
}
