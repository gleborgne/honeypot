//! An agent that waits for the answer to what it asked another agent, for a short time and
//! never in a circle.

use std::time::Duration;

use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentId, AgentMail, ToolError};

/// Longest wait for an answer.
pub(crate) const MAX_WAIT: Duration = Duration::from_secs(120);

/// `agent` waits for an answer, as long as this exists.
pub(crate) struct Asking<'a> {
    ctx: &'a ExecutionCtx,
    agent: AgentId,
}

impl Drop for Asking<'_> {
    fn drop(&mut self) {
        self.ctx.with_agent(&self.agent, |e| e.asks = None);
    }
}

impl ExecutionCtx {
    /// `agent` is about to wait for an answer of `reader`. Refused when it already waits for
    /// one, or when `reader` waits for `agent`, directly or through others.
    pub fn asking<'a>(
        &'a self,
        agent: &AgentId,
        reader: &AgentId,
    ) -> Result<Asking<'a>, ToolError> {
        let free = self
            .with_agent(agent, |e| {
                let free = e.asks.is_none();
                if free {
                    e.asks = Some(reader.clone());
                }
                free
            })
            .unwrap_or(false);
        if !free {
            return Err(ToolError::invalid(
                "you already wait for an answer: one question at a time",
            ));
        }
        // Written down before looking: of two agents that ask each other at the same time, one
        // at least sees the other.
        let asking = Asking {
            ctx: self,
            agent: agent.clone(),
        };
        let mut next = Some(reader.clone());
        let mut seen = Vec::new();
        while let Some(id) = next.filter(|id| !seen.contains(id)) {
            if id == *agent {
                return Err(ToolError::invalid(format!(
                    "{reader} waits for an answer of yours, directly or through others: answer \
                     first, or send your message without waiting"
                )));
            }
            next = self.with_agent(&id, |e| e.asks.clone()).flatten();
            seen.push(id);
        }
        Ok(asking)
    }

    /// The answer to the message `id` of `agent`. `None`: it did not come in time.
    pub async fn answer_to(&self, agent: &AgentId, id: &str, limit: Duration) -> Option<AgentMail> {
        let answers = |m: &AgentMail| m.mail.reply_to.as_deref() == Some(id);
        let wait = self.mail_that(agent, answers);
        let mail = tokio::time::timeout(limit.min(MAX_WAIT), wait).await.ok()?;
        mail.into_iter().next()
    }

    /// The requests of other agents to `agent`, as soon as there is one.
    pub async fn requests(&self, agent: &AgentId) -> Vec<AgentMail> {
        self.mail_that(agent, |m| m.mail.needs_reply).await
    }

    /// Hands over the mail of `agent` that is `wanted`, once there is some.
    async fn mail_that(
        &self,
        agent: &AgentId,
        wanted: impl Fn(&AgentMail) -> bool,
    ) -> Vec<AgentMail> {
        let Some(mut changes) = self.with_agent(agent, |e| e.team.changes()) else {
            return std::future::pending().await;
        };
        loop {
            changes.mark_unchanged();
            let mail = self.take_mail_that(agent, &wanted);
            if !mail.is_empty() {
                return mail;
            }
            if changes.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }
}
