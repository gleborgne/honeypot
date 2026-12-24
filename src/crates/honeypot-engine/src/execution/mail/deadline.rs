//! A request whose answer is late: the journal says so, the screen shows it, and its author
//! hears of it once. The request stays valid: a late answer is still an answer.

use std::time::Duration;

use honeypot_core::ExecutionEvent;
use jiff::Timestamp;

use crate::execution::ctx::ExecutionCtx;
use crate::tools::AgentId;

impl ExecutionCtx {
    /// The request `id` got no answer in time, unless it did meanwhile. True: it is news.
    pub fn mail_overdue(&self, id: &str) -> bool {
        let late = self.journal.with_state(|state| {
            let record = state.mail.iter().find(|m| m.mail.id == id);
            record.is_some_and(|m| m.is_open() && !m.overdue)
        });
        if late
            && let Err(e) = self.append(ExecutionEvent::AgentMailOverdue {
                message: id.to_owned(),
            })
        {
            tracing::warn!(message = %id, error = %e, "journaling a late answer");
        }
        late
    }

    /// Tells the author of the request `id` once `deadline` is over without an answer.
    pub(super) fn watch_deadline(&self, id: &str, deadline: Timestamp) {
        let Some(ctx) = self.services.execution(&self.id) else {
            return;
        };
        let left = deadline.duration_since(Timestamp::now());
        let left = Duration::try_from(left).unwrap_or_default();
        let (ctx, id) = (std::sync::Arc::downgrade(&ctx), id.to_owned());
        tokio::spawn(async move {
            tokio::time::sleep(left).await;
            if let Some(ctx) = ctx.upgrade() {
                ctx.deadline_over(&id);
            }
        });
    }

    fn deadline_over(&self, id: &str) {
        let request = self.journal.with_state(|state| {
            let record = state.mail.iter().find(|m| m.mail.id == id);
            record.map(|m| m.mail.clone())
        });
        if let Some(request) = request
            && !self.journal.with_state(|state| state.is_finished())
            && self.mail_overdue(id)
        {
            let reader = AgentId::from(request.to.as_str());
            self.tell_author(&reader, &request, |from, quote| {
                format!(
                    "{from} has not answered your request {id} in time{quote}. The answer may \
                     still come. Go on without it, or ask the human if only they can decide."
                )
            });
        }
    }

    /// The run goes on after a stop of the service: the deadlines count again.
    pub fn watch_deadlines(&self) {
        let open: Vec<_> = self.journal.with_state(|state| {
            let open = state.mail.iter().filter(|m| m.is_open() && !m.overdue);
            open.filter_map(|m| Some((m.mail.id.clone(), m.mail.deadline?)))
                .collect()
        });
        for (id, deadline) in open {
            self.watch_deadline(&id, deadline);
        }
    }
}
