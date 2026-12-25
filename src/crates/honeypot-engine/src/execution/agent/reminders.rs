//! When a silent agent is reminded. The reminder first waits for a call of a HoneyPot tool,
//! whose answer it ends; when none comes soon, it is sent to the running turn.

use std::time::Duration;

use honeypot_core::{ExecutionEvent, PlanStep};
use honeypot_harness::MidTurn;
use tokio::time::Instant;

use crate::error::EngineError;
use crate::execution::ctx::Due;
use crate::turns::Outgoing;

use super::turn::Player;

/// Calls a held reminder lets pass…
const HOLD_ACTIONS: u32 = 3;
/// …and the time it waits at most.
const HOLD: Duration = Duration::from_secs(60);

impl Player<'_> {
    /// The to-do list of its harness.
    pub(super) fn planned(&mut self, steps: Vec<PlanStep>) -> Result<(), EngineError> {
        let (ctx, id) = (self.ctx, &self.run.id);
        self.silence.broken(Instant::now());
        ctx.take_reminder(id);
        let before = ctx.with_agent(id, |e| e.info.progress.clone()).flatten();
        ctx.set_agent_plan(id, steps)?;
        if before != ctx.with_agent(id, |e| e.info.progress.clone()).flatten() {
            ctx.told_news(id);
        }
        Ok(())
    }

    /// A call has its result. `due`: it has been silent for too long.
    pub(super) async fn after_call(&mut self, due: Option<Due>) -> Result<(), EngineError> {
        match due {
            Some(due) => self.remind(due).await,
            None => {
                let over = self.held_until.is_some_and(|until| Instant::now() >= until);
                if over || self.silence.actions() >= HOLD_ACTIONS {
                    self.send_held().await
                } else {
                    Ok(())
                }
            }
        }
    }

    async fn remind(&mut self, due: Due) -> Result<(), EngineError> {
        let (ctx, run) = (self.ctx, self.run);
        // One that only answers the human has no work to follow, and a new message would
        // hide that the turn is being stopped.
        if run.epilogue || self.stopping.is_some() || ctx.services.document_host().is_none() {
            return Ok(());
        }
        if ctx.advanced_since(&run.id, self.silence.last_sign()) {
            self.silence.broken(Instant::now());
            return Ok(());
        }
        self.silence.asked(Instant::now());
        // Tools asked in the event stream have no answer the agent reads.
        if self.bridged {
            return self.send_reminder(due).await;
        }
        ctx.hold_reminder(&run.id, due);
        self.held_until = Some(Instant::now() + HOLD);
        Ok(())
    }

    /// No HoneyPot tool took the reminder: it goes as a message.
    pub(super) async fn send_held(&mut self) -> Result<(), EngineError> {
        if self.held_until.take().is_none() {
            return Ok(());
        }
        match self.ctx.take_reminder(&self.run.id) {
            Some(due) => self.send_reminder(due).await,
            None => Ok(()),
        }
    }

    /// The turn is over: what was held is of no use.
    pub(super) fn drop_reminder(&mut self) {
        self.held_until = None;
        self.ctx.take_reminder(&self.run.id);
    }

    /// Asks in the running turn, when the harness takes messages there.
    async fn send_reminder(&mut self, due: Due) -> Result<(), EngineError> {
        let (ctx, run) = (self.ctx, self.run);
        if self.stopping.is_some() || self.session.mid_turn() != MidTurn::Deliver {
            return Ok(());
        }
        let Some(text) = ctx.news_prompt(&run.id, due.actions, due.minutes) else {
            return Ok(());
        };
        let sent = Outgoing::text(text);
        if let Err(e) = self.session.send(sent.message()).await {
            // The end of the process comes as an event.
            tracing::debug!(agent = %run.id, error = %e, "cannot ask for news");
            return Ok(());
        }
        self.asked.push(sent);
        ctx.append(ExecutionEvent::AgentReminded {
            step: run.step.clone(),
            agent: run.id.to_string(),
            actions: due.actions,
        })
    }
}
