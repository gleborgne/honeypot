//! Messages between agents. Each one is journaled before it waits for its reader, and so is
//! what becomes of it: handed over, answered, or never received.

use honeypot_core::{AgentMailSent, ExecutionEvent, MailOutcome};

use crate::messages::new_message_id;
use crate::tools::{AgentId, AgentInfo, AgentMail, ToolError, ToolErrorCode};

use super::ctx::ExecutionCtx;

/// Longest start of a lost message quoted to its author.
const MAX_QUOTE_CHARS: usize = 200;

/// A message to deliver.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewMail {
    pub text: String,
    /// The author expects an answer or an action.
    pub needs_reply: bool,
    /// The message it answers.
    pub reply_to: Option<String>,
}

impl ExecutionCtx {
    /// Delivers a message to the live agent whose id is `to`, or whose name is `to` when it is
    /// the only one with this name. Returns the readers: empty, nobody was found.
    pub fn deliver(
        &self,
        from: &AgentInfo,
        to: &str,
        mail: &NewMail,
    ) -> Result<Vec<AgentId>, ToolError> {
        let live: Vec<AgentInfo> = self
            .agents()
            .into_iter()
            .filter(|a| a.status.is_live() && a.id != from.id)
            .collect();
        let named: Vec<&AgentInfo> = match live.iter().find(|a| a.id.as_str() == to) {
            Some(agent) => vec![agent],
            None => live.iter().filter(|a| a.name == to).collect(),
        };
        match named.as_slice() {
            [] => Ok(Vec::new()),
            [reader] => {
                let sent = self.post(from.id.as_str(), &from.name, &reader.id, mail)?;
                Ok(sent.then(|| reader.id.clone()).into_iter().collect())
            }
            several => {
                let ids: Vec<&str> = several.iter().map(|a| a.id.as_str()).collect();
                Err(ToolError::invalid(format!(
                    "several agents are called {to:?}: use the id of one of them ({})",
                    ids.join(", ")
                )))
            }
        }
    }

    /// Delivers a message from another run of the task to the first agents of this one.
    /// Returns the readers.
    pub fn deliver_from_run(&self, from: &str, mail: &NewMail) -> Result<Vec<AgentId>, ToolError> {
        let mut readers = Vec::new();
        for agent in self.agents() {
            if agent.parent.is_none()
                && agent.status.is_live()
                && self.post(from, from, &agent.id, mail)?
            {
                readers.push(agent.id);
            }
        }
        Ok(readers)
    }

    /// False: the reader ended meanwhile.
    fn post(
        &self,
        from: &str,
        from_name: &str,
        to: &AgentId,
        mail: &NewMail,
    ) -> Result<bool, ToolError> {
        let sent = AgentMailSent {
            id: new_message_id(),
            to: to.to_string(),
            from: from.to_owned(),
            from_name: from_name.to_owned(),
            text: mail.text.clone(),
            needs_reply: mail.needs_reply,
            reply_to: mail.reply_to.clone(),
        };
        // Before the reader can take it: its outcome comes after it in the journal.
        self.append(ExecutionEvent::AgentMailSent(sent.clone()))
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?;
        let id = sent.id.clone();
        let received = self
            .with_agent(to, |e| {
                let live = e.info.status.is_live();
                if live {
                    let pressing = sent.is_pressing();
                    e.mailbox.push(AgentMail {
                        mail: sent,
                        sent_at: jiff::Timestamp::now(),
                    });
                    if pressing {
                        e.team.wake.notify_one();
                    }
                }
                live
            })
            .unwrap_or(false);
        if !received {
            self.settle_mail(&id, MailOutcome::Undelivered);
        }
        Ok(received)
    }

    fn settle_mail(&self, id: &str, outcome: MailOutcome) {
        if let Err(e) = self.append(ExecutionEvent::AgentMailSettled {
            message: id.to_owned(),
            outcome,
        }) {
            tracing::warn!(message = %id, error = %e, "journaling the outcome of a message");
        }
    }

    /// Refuses `reply_to` when `reader` received no request with this id.
    pub fn check_request(&self, reader: &AgentId, id: &str) -> Result<(), ToolError> {
        let known = self.journal.with_state(|state| {
            state
                .mail
                .iter()
                .any(|m| m.mail.id == id && m.mail.needs_reply && m.mail.to == reader.as_str())
        });
        known.then_some(()).ok_or_else(|| {
            ToolError::invalid(format!("`reply_to`: you received no request {id:?}"))
        })
    }

    /// The reader of the request `id` wrote back.
    pub fn mail_answered(&self, id: &str) {
        self.settle_mail(id, MailOutcome::Answered);
    }

    /// Everything that waits for `id`, handed over now.
    pub fn take_mail(&self, id: &AgentId) -> Vec<AgentMail> {
        let mail = self
            .with_agent(id, |e| std::mem::take(&mut e.mailbox))
            .unwrap_or_default();
        for m in &mail {
            self.settle_mail(&m.mail.id, MailOutcome::Submitted);
        }
        mail
    }

    /// A request or an answer waits for `id`. News alone does not wake an agent up, nor keep
    /// it from finishing.
    pub fn has_pressing_mail(&self, id: &AgentId) -> bool {
        self.with_agent(id, |e| e.mailbox.iter().any(|m| m.mail.is_pressing()))
            .unwrap_or(false)
    }

    /// What waited for `id` when the service stopped: a run that goes on delivers it.
    pub fn waiting_mail(&self, id: &str) -> Vec<AgentMail> {
        self.journal.with_state(|state| {
            state
                .mail
                .iter()
                .filter(|m| m.outcome.is_none() && m.mail.to == id)
                .map(|m| AgentMail {
                    mail: m.mail.clone(),
                    sent_at: m.sent_at,
                })
                .collect()
        })
    }

    /// `reader` ended with `mail` unread: the journal says so, and the authors of the requests
    /// hear of it.
    pub fn mail_lost(&self, reader: &AgentId, mail: Vec<AgentMail>) {
        for AgentMail { mail, .. } in mail {
            self.settle_mail(&mail.id, MailOutcome::Undelivered);
            let author = AgentId::from(mail.from.as_str());
            if !mail.needs_reply || self.with_agent(&author, |_| ()).is_none() {
                continue;
            }
            let mut quote: String = mail.text.chars().take(MAX_QUOTE_CHARS).collect();
            if quote.len() < mail.text.len() {
                quote.push('…');
            }
            let notice = NewMail {
                text: format!(
                    "{reader} ended without having received your message: \"{quote}\". Nobody \
                     will answer it."
                ),
                needs_reply: false,
                // Its author expects something: this is the answer.
                reply_to: Some(mail.id),
            };
            if let Err(e) = self.post(reader.as_str(), "HoneyPot", &author, &notice) {
                tracing::warn!(agent = %author, error = %e, "telling a lost message");
            }
        }
    }
}
