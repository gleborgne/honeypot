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
    /// No answer came in time.
    #[serde(default)]
    pub overdue: bool,
}

impl MailRecord {
    /// Its answer may still come.
    pub fn is_open(&self) -> bool {
        self.mail.needs_reply && matches!(self.outcome, None | Some(MailOutcome::Submitted))
    }

    /// Its answer should have come by now.
    fn is_late(&self) -> bool {
        self.overdue && self.is_open()
    }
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
    /// It has not answered them in time, received or not, and their author still works.
    #[serde(default)]
    pub overdue: usize,
}

/// How much the agents of a run talked to each other. Counts only: what a message cost is not
/// known, as a turn mixes work and messages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coordination {
    /// Messages sent, requests included.
    pub messages: u32,
    /// Those which needed an answer.
    pub requests: u32,
    pub answered: u32,
    /// Requests whose answer did not come in time, even if it came later.
    pub late: u32,
    /// Messages their reader never received.
    pub undelivered: u32,
    /// Times a sleeping agent was woken up.
    pub wakes: u32,
}

impl ExecutionState {
    pub(super) fn mail_sent(&mut self, mail: &AgentMailSent, sent_at: Timestamp) {
        if self.mail.iter().any(|m| m.mail.id == mail.id) {
            return;
        }
        self.coordination.messages += 1;
        self.coordination.requests += u32::from(mail.needs_reply);
        self.mail.push(MailRecord {
            mail: mail.clone(),
            sent_at,
            outcome: None,
            overdue: false,
        });
    }

    pub(super) fn mail_overdue(&mut self, id: &str) {
        if let Some(record) = self.mail.iter_mut().find(|m| m.mail.id == id) {
            self.coordination.late += u32::from(!record.overdue);
            record.overdue = true;
        }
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
        match outcome {
            MailOutcome::Submitted => {}
            MailOutcome::Answered => self.coordination.answered += 1,
            MailOutcome::Undelivered => self.coordination.undelivered += 1,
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
            overdue: self
                .mail
                .iter()
                .filter(|m| m.mail.to == agent && m.is_late() && self.may_wait(&m.mail.from))
                .count(),
        }
    }

    /// The author of a message can still use its answer. Nothing is known here of the agents of
    /// another run: they may.
    fn may_wait(&self, author: &str) -> bool {
        let known = self.agents.get(author);
        known.is_none_or(|agent| agent.status.is_live())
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
            deadline: None,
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
            ..RequestCount::default()
        };
        assert_eq!(state.requests_to("dev-1"), count);
        assert_eq!(state.requests_to("lead-2"), RequestCount::default());
    }

    #[test]
    fn what_the_agents_told_each_other_is_counted() {
        use crate::{AgentRole, AgentRunStatus};
        let status = |status| ExecutionEvent::AgentStatusChanged {
            step: "build".into(),
            agent: "lead-2".into(),
            status,
        };
        let late = || ExecutionEvent::AgentMailOverdue {
            message: "a".into(),
        };
        let state = state(vec![
            ExecutionEvent::AgentRegistered {
                step: "build".into(),
                agent: "lead-2".into(),
                name: "lead".into(),
                role: AgentRole::StepAgent,
                repo: None,
                parent: None,
                label: None,
                worktree: None,
                key: None,
                prompt: None,
                optional: false,
                early_result: false,
                worker: false,
                runs_on: Default::default(),
            },
            status(AgentRunStatus::Running),
            sent("news", false),
            sent("a", true),
            sent("b", true),
            settled("news", MailOutcome::Submitted),
            late(),
            late(),
            settled("a", MailOutcome::Submitted),
            status(AgentRunStatus::Asleep),
            settled("a", MailOutcome::Answered),
            settled("a", MailOutcome::Answered),
            // It waits for a slot, then works: woken up once.
            status(AgentRunStatus::Queued),
            status(AgentRunStatus::Running),
            settled("b", MailOutcome::Undelivered),
        ]);
        let expected = Coordination {
            messages: 3,
            requests: 2,
            answered: 1,
            late: 1,
            undelivered: 1,
            wakes: 1,
        };
        assert_eq!(state.coordination, expected);
    }

    #[test]
    fn a_late_request_is_a_blocker_until_its_answer_comes() {
        let late = |id: &str| ExecutionEvent::AgentMailOverdue { message: id.into() };
        let mut events = vec![
            sent("a", true),
            sent("b", true),
            late("a"),
            settled("b", MailOutcome::Submitted),
            late("b"),
        ];
        let overdue = |events: &[ExecutionEvent]| state(events.to_vec()).requests_to("dev-1");
        assert_eq!(overdue(&events).overdue, 2);
        assert_eq!(overdue(&events).waiting, 1);
        events.push(settled("b", MailOutcome::Answered));
        assert_eq!(overdue(&events).overdue, 1);
        events.push(settled("a", MailOutcome::Undelivered));
        let count = overdue(&events);
        assert_eq!((count.overdue, count.lost), (0, 1));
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
            lost: 1,
            ..RequestCount::default()
        };
        assert_eq!(over.requests_to("dev-1"), count);
        assert_eq!(over.mail.len(), 1);
    }
}
