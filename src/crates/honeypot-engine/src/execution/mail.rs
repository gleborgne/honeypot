//! Messages between agents. Each one is journaled before it waits for its reader, and so is
//! what becomes of it: handed over, answered, or never received.

use std::time::Duration;

use honeypot_core::{AgentMailSent, ExecutionEvent, MailOutcome};

use crate::messages::new_message_id;
use crate::tools::{AgentId, AgentInfo, AgentMail, ToolError, ToolErrorCode};

use super::ctx::ExecutionCtx;

mod attach;
pub(crate) mod beside;
mod deadline;
pub(crate) mod question;

/// Longest start of a lost message quoted to its author.
const MAX_QUOTE_CHARS: usize = 200;

/// A message that waits for its reader.
#[derive(Debug, Clone)]
pub(crate) struct Delivered {
    pub reader: AgentId,
    pub id: String,
}

/// A message to deliver.
#[derive(Debug, Clone, Default)]
pub(crate) struct NewMail {
    pub text: String,
    /// The author expects an answer or an action.
    pub needs_reply: bool,
    /// The message it answers.
    pub reply_to: Option<String>,
    /// How long the author counts on an answer, without waiting for it.
    pub answer_within: Option<Duration>,
}

impl ExecutionCtx {
    /// The live agent whose id is `to`, or whose name or label is `to` when it is the only one
    /// called so.
    pub fn reader(&self, from: &AgentInfo, to: &str) -> Result<Option<AgentId>, ToolError> {
        let live: Vec<AgentInfo> = self
            .agents()
            .into_iter()
            .filter(|a| a.status.is_live() && a.id != from.id)
            .collect();
        let named: Vec<&AgentInfo> = match live.iter().find(|a| a.id.as_str() == to) {
            Some(agent) => vec![agent],
            None => live.iter().filter(|a| a.is_called(to)).collect(),
        };
        match named.as_slice() {
            [] => Ok(None),
            [reader] => Ok(Some(reader.id.clone())),
            several => {
                let ids: Vec<&str> = several.iter().map(|a| a.id.as_str()).collect();
                Err(ToolError::invalid(format!(
                    "several agents are called {to:?}: use the id of one of them ({})",
                    ids.join(", ")
                )))
            }
        }
    }

    /// Delivers a message. `None`: the reader ended meanwhile.
    pub fn deliver(
        &self,
        from: &AgentInfo,
        reader: &AgentId,
        mail: &NewMail,
    ) -> Result<Option<Delivered>, ToolError> {
        self.post(from.id.as_str(), &from.name, reader, mail)
    }

    /// Delivers a message `from` somebody who may not be an agent of this run.
    pub(crate) fn post(
        &self,
        from: &str,
        from_name: &str,
        to: &AgentId,
        mail: &NewMail,
    ) -> Result<Option<Delivered>, ToolError> {
        let sent = AgentMailSent {
            id: new_message_id(),
            to: to.to_string(),
            from: from.to_owned(),
            from_name: from_name.to_owned(),
            text: mail.text.clone(),
            needs_reply: mail.needs_reply,
            reply_to: mail.reply_to.clone(),
            deadline: mail.answer_within.and_then(|limit| {
                let limit = jiff::SignedDuration::try_from(limit).ok()?;
                jiff::Timestamp::now().checked_add(limit).ok()
            }),
        };
        // Before the reader can take it: its outcome comes after it in the journal.
        self.append(ExecutionEvent::AgentMailSent(sent.clone()))
            .map_err(|e| ToolError::new(ToolErrorCode::Internal, e.to_string()))?;
        let (id, deadline) = (sent.id.clone(), sent.deadline);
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
                        e.team.has_news();
                    }
                }
                live
            })
            .unwrap_or(false);
        if !received {
            self.settle_mail(&id, MailOutcome::Undelivered);
            return Ok(None);
        }
        if let Some(deadline) = deadline {
            self.watch_deadline(&id, deadline);
        }
        let reader = to.clone();
        Ok(Some(Delivered { reader, id }))
    }

    fn settle_mail(&self, id: &str, outcome: MailOutcome) {
        if let Err(e) = self.append(ExecutionEvent::AgentMailSettled {
            message: id.to_owned(),
            outcome,
        }) {
            tracing::warn!(message = %id, error = %e, "journaling the outcome of a message");
        }
    }

    /// Who sent the request `id` to `reader`: its answer goes to nobody else. Refused when
    /// `reader` received no request with this id.
    pub fn author_of(&self, reader: &AgentId, id: &str) -> Result<String, ToolError> {
        let author = self.journal.with_state(|state| {
            state
                .mail
                .iter()
                .find(|m| m.mail.id == id && m.mail.needs_reply && m.mail.to == reader.as_str())
                .map(|m| m.mail.from.clone())
        });
        author.ok_or_else(|| {
            ToolError::invalid(format!("`reply_to`: you received no request {id:?}"))
        })
    }

    /// The reader of the request `id` wrote back.
    pub fn mail_answered(&self, id: &str) {
        self.settle_mail(id, MailOutcome::Answered);
    }

    /// Everything that waits for `id`, handed over now.
    pub fn take_mail(&self, id: &AgentId) -> Vec<AgentMail> {
        self.take_mail_that(id, |_| true)
    }

    /// The part of what waits for `id` that is `wanted`, handed over now.
    fn take_mail_that(&self, id: &AgentId, wanted: impl Fn(&AgentMail) -> bool) -> Vec<AgentMail> {
        let mail: Vec<AgentMail> = self
            .with_agent(id, |e| e.mailbox.extract_if(.., |m| wanted(m)).collect())
            .unwrap_or_default();
        self.handed_over(&mail);
        mail
    }

    pub fn handed_over(&self, mail: &[AgentMail]) {
        for m in mail {
            self.settle_mail(&m.mail.id, MailOutcome::Submitted);
        }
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
            if mail.needs_reply {
                self.tell_lost(reader, &mail);
            }
        }
    }

    /// Tells the author of a request, in this run or in another one, that `reader` will never
    /// receive it.
    fn tell_lost(&self, reader: &AgentId, request: &AgentMailSent) {
        self.tell_author(reader, request, |from, quote| {
            format!(
                "{from} ended without having received your message{quote}. Nobody will answer it."
            )
        });
    }

    /// Says `what` (made of the name of `reader` and of a quote) to the author of a request, in
    /// this run or in another one.
    fn tell_author(
        &self,
        reader: &AgentId,
        request: &AgentMailSent,
        what: impl FnOnce(&str, &str) -> String,
    ) {
        let mut quote: String = request.text.chars().take(MAX_QUOTE_CHARS).collect();
        if quote.len() < request.text.len() {
            quote.push('…');
        }
        if !quote.is_empty() {
            quote = format!(": \"{quote}\"");
        }
        let author = AgentId::from(request.from.as_str());
        let here = self.with_agent(&author, |e| e.info.status.is_live());
        if here == Some(false) {
            return; // It is over too.
        }
        let from = match here {
            Some(_) => reader.to_string(),
            None => self.address(reader),
        };
        let notice = NewMail {
            text: what(&from, &quote),
            // Its author expects something: this is the answer.
            reply_to: Some(request.id.clone()),
            ..NewMail::default()
        };
        let told = match here {
            Some(_) => self.post(&from, "HoneyPot", &author, &notice).map(|_| ()),
            None => self.tell_beside(&from, &request.from, &notice),
        };
        if let Err(e) = told {
            tracing::warn!(agent = %request.from, error = %e, "telling what became of a message");
        }
    }
}
