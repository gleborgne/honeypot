//! Messages between agents. Each one is journaled before it waits for its reader, and so is
//! what becomes of it: handed over, answered, or never received.

use honeypot_core::{AgentMailSent, ExecutionEvent, MailOutcome};

use crate::messages::new_message_id;
use crate::tools::{AgentId, AgentInfo, AgentMail, ToolError, ToolErrorCode};

use super::ctx::ExecutionCtx;

pub(crate) mod beside;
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
}

impl ExecutionCtx {
    /// The live agent whose id is `to`, or whose name is `to` when it is the only one with this
    /// name.
    pub fn reader(&self, from: &AgentInfo, to: &str) -> Result<Option<AgentId>, ToolError> {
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

    fn post(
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
            if mail.needs_reply {
                self.tell_lost(reader, &mail);
            }
        }
    }

    /// Tells the author of a request, in this run or in another one, that `reader` will never
    /// receive it.
    fn tell_lost(&self, reader: &AgentId, request: &AgentMailSent) {
        let mut quote: String = request.text.chars().take(MAX_QUOTE_CHARS).collect();
        if quote.len() < request.text.len() {
            quote.push('…');
        }
        let author = AgentId::from(request.from.as_str());
        let here = self.with_agent(&author, |e| e.info.status.is_live());
        let beside = match here {
            Some(true) => None,
            Some(false) => return, // It is over too.
            None => match self.agent_beside(&request.from) {
                Some(found) => Some(found),
                None => return,
            },
        };
        let from = match beside {
            Some(_) => self.address(reader),
            None => reader.to_string(),
        };
        let notice = NewMail {
            text: format!(
                "{from} ended without having received your message: \"{quote}\". Nobody will \
                 answer it."
            ),
            needs_reply: false,
            // Its author expects something: this is the answer.
            reply_to: Some(request.id.clone()),
        };
        let told = match &beside {
            Some((run, author)) => run.post(&from, "HoneyPot", author, &notice),
            None => self.post(&from, "HoneyPot", &author, &notice),
        };
        if let Err(e) = told {
            tracing::warn!(agent = %request.from, error = %e, "telling a lost message");
        }
    }
}
