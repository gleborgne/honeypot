//! The reminder held for a silent agent, and the news that make it useless. Whoever takes the
//! reminder delivers it: the answer of a HoneyPot tool or a message, never both.

use honeypot_core::ExecutionEvent;
use tokio::time::Instant;

use crate::tools::AgentId;

use super::ExecutionCtx;

/// A reminder is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Due {
    pub actions: u32,
    pub minutes: u64,
}

/// What an agent is about to be told, and what was done below it.
#[derive(Debug, Default)]
pub(crate) struct News {
    held: Option<Due>,
    /// When a plan, an item or a point of its own work last moved without a call of its own
    /// that says so: an agent below it advanced, or it handed items out.
    advanced: Option<Instant>,
}

impl ExecutionCtx {
    pub(crate) fn hold_reminder(&self, id: &AgentId, due: Due) {
        self.with_agent(id, |e| e.news.held = Some(due));
    }

    /// The held reminder, which nobody else can deliver any more.
    pub(crate) fn take_reminder(&self, id: &AgentId) -> Option<Due> {
        self.with_agent(id, |e| e.news.held.take()).flatten()
    }

    /// `id` said where it is: it needs no reminder, nor do those it works for.
    pub(crate) fn told_news(&self, id: &AgentId) {
        self.take_reminder(id);
        if let Some(above) = self.parent_of(id) {
            self.items_handed_out(&above);
        }
    }

    /// The work of `id`, and of those it works for, moved.
    pub(crate) fn items_handed_out(&self, id: &AgentId) {
        let now = Instant::now();
        let mut next = Some(id.clone());
        while let Some(id) = next {
            self.with_agent(&id, |e| {
                e.news.advanced = Some(now);
                e.news.held = None;
            });
            next = self.parent_of(&id);
        }
    }

    pub(crate) fn advanced_since(&self, id: &AgentId, since: Instant) -> bool {
        self.with_agent(id, |e| e.news.advanced.is_some_and(|at| at > since))
            .unwrap_or_default()
    }

    /// The agent that created it.
    pub(crate) fn parent_of(&self, id: &AgentId) -> Option<AgentId> {
        self.with_agent(id, |e| e.info.parent.clone()).flatten()
    }

    /// The held reminder, to end the answer of the HoneyPot tool the agent just called.
    pub(crate) fn reminder_to_attach(&self, id: &AgentId) -> Option<String> {
        let due = self.take_reminder(id)?;
        let step = self.with_agent(id, |e| e.info.step.clone())?;
        let text = self.news_prompt(id, due.actions, due.minutes)?;
        let reminded = ExecutionEvent::AgentReminded {
            step,
            agent: id.to_string(),
            actions: due.actions,
        };
        if let Err(e) = self.append(reminded) {
            tracing::warn!(agent = %id, error = %e, "cannot journal the reminder");
        }
        Some(text)
    }
}
