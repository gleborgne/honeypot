//! An agent that waits for the answer to what it asked another agent, for a short time and
//! never in a circle.

use std::time::Duration;

use crate::execution::ctx::ExecutionCtx;
use crate::tools::{AgentId, AgentMail, ToolError};

/// Longest wait for an answer.
pub(crate) const MAX_WAIT: Duration = Duration::from_secs(120);

/// What an agent waits for in `send_message`.
#[derive(Debug, Clone)]
pub(crate) struct Asked {
    /// The agent that has to answer.
    reader: AgentId,
    /// Its message, once it has left.
    question: Option<String>,
}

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

fn answers(mail: &AgentMail, question: &str) -> bool {
    mail.mail.reply_to.as_deref() == Some(question)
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
                    e.asks = Some(Asked {
                        reader: reader.clone(),
                        question: None,
                    });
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
            let step = self.with_agent(&id, |e| {
                let asks = e.asks.as_ref()?;
                // It has its answer: it is about to go on.
                let answered = asks.question.is_some()
                    && (e.mailbox.iter()).any(|m| m.mail.reply_to == asks.question);
                (!answered).then(|| asks.reader.clone())
            });
            next = step.flatten();
            seen.push(id);
        }
        Ok(asking)
    }

    /// Until the answer to the message `id` of `asking` is there, or `limit` is over. It only
    /// looks: the call may still be cut before its agent works again, and what was taken would
    /// be lost.
    pub async fn answer_comes(&self, asking: Asking<'_>, id: &str, limit: Duration) {
        self.with_agent(&asking.agent, |e| {
            if let Some(asks) = &mut e.asks {
                asks.question = Some(id.to_owned());
            }
        });
        let wait = self.mail_comes(&asking.agent, |m| answers(m, id));
        let _ = tokio::time::timeout(limit.min(MAX_WAIT), wait).await;
    }

    /// The answer to the message `id` of `agent`, handed over now. `None`: it did not come.
    pub fn take_answer(&self, agent: &AgentId, id: &str) -> Option<AgentMail> {
        self.take_mail_that(agent, |m| answers(m, id))
            .into_iter()
            .next()
    }

    /// Until another agent asks something of `agent`. It only looks, like `answer_comes`.
    pub async fn request_comes(&self, agent: &AgentId) {
        self.mail_comes(agent, |m| m.mail.needs_reply).await;
    }

    /// The requests of other agents to `agent`, handed over now.
    pub fn take_requests(&self, agent: &AgentId) -> Vec<AgentMail> {
        self.take_mail_that(agent, |m| m.mail.needs_reply)
    }

    /// Until some mail of `agent` is `wanted`.
    async fn mail_comes(&self, agent: &AgentId, wanted: impl Fn(&AgentMail) -> bool) {
        let Some(mut changes) = self.with_agent(agent, |e| e.team.changes()) else {
            return std::future::pending().await;
        };
        loop {
            changes.mark_unchanged();
            let there = self.with_agent(agent, |e| e.mailbox.iter().any(&wanted));
            if there == Some(true) {
                return;
            }
            if changes.changed().await.is_err() {
                return std::future::pending().await;
            }
        }
    }
}
