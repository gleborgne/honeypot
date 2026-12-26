//! Mail joined to the answer of a HoneyPot tool: the reader sees it in the middle of its turn,
//! without being interrupted.

use crate::execution::ctx::ExecutionCtx;
use crate::execution::team::mail_text;
use crate::tools::{AgentId, AgentMail};

/// Messages joined to one answer.
const MAX_MESSAGES: usize = 5;
/// Their texts together.
const MAX_CHARS: usize = 2_000;

/// How many messages of `mail`, from the first one, go in one batch. Each is whole: a message
/// cut short would not have been received.
fn batch(mail: &[AgentMail]) -> usize {
    let mut chars = 0;
    mail.iter()
        .take(MAX_MESSAGES)
        .take_while(|m| {
            chars += m.mail.text.chars().count();
            chars <= MAX_CHARS
        })
        .count()
}

impl ExecutionCtx {
    /// The first message that waits for `id`, when it could read one now.
    pub fn first_mail(&self, id: &AgentId) -> Option<String> {
        self.with_agent(id, |e| {
            let reads = !e.slot.is_waiting() && e.info.status.is_live();
            e.mailbox
                .first()
                .filter(|_| reads)
                .map(|m| m.mail.id.clone())
        })
        .flatten()
    }

    /// Everything that waits for `id`, whose delivery is settled by [`Self::handed_over`] or
    /// undone by [`Self::put_mail_back`].
    pub fn hold_mail(&self, id: &AgentId) -> Vec<AgentMail> {
        self.with_agent(id, |e| std::mem::take(&mut e.mailbox))
            .unwrap_or_default()
    }

    pub fn put_mail_back(&self, id: &AgentId, mail: Vec<AgentMail>) {
        self.with_agent(id, |e| e.mailbox.splice(0..0, mail).for_each(drop));
    }

    /// The first messages that wait for `id`, handed over now, and how many are left. `None`:
    /// nothing new, or the agent is in the middle of another call that waits, whose harness
    /// may give it the answers of both together, much later.
    pub fn mail_to_attach(&self, id: &AgentId) -> Option<String> {
        let (mail, left) = self.with_agent(id, |e| {
            if e.slot.is_waiting() || !e.info.status.is_live() || e.mailbox.is_empty() {
                return None;
            }
            let mail: Vec<AgentMail> = e.mailbox.drain(..batch(&e.mailbox)).collect();
            // Said once: the same agent calls many tools.
            let last = e.mailbox.last().map(|m| m.mail.id.clone());
            let left = if last == e.told_mail || last.is_none() {
                0
            } else {
                e.mailbox.len()
            };
            e.told_mail = last;
            (left > 0 || !mail.is_empty()).then_some((mail, left))
        })??;
        self.handed_over(&mail);
        let mut out = mail_text(&mail);
        if left > 0 {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&format!(
                "{left} message(s) of other agents wait for you: `read_messages` gives them whole.\n"
            ));
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::AgentMailSent;

    fn mail(chars: usize) -> AgentMail {
        AgentMail {
            mail: AgentMailSent {
                id: "m".into(),
                to: "dev-1".into(),
                from: "dev-2".into(),
                from_name: "dev".into(),
                text: "é".repeat(chars),
                needs_reply: false,
                reply_to: None,
                deadline: None,
            },
            sent_at: jiff::Timestamp::UNIX_EPOCH,
        }
    }

    #[test]
    fn a_batch_is_small_in_order_and_made_of_whole_messages() {
        let of = |sizes: &[usize]| batch(&sizes.iter().map(|n| mail(*n)).collect::<Vec<_>>());
        assert_eq!(of(&[]), 0);
        assert_eq!(of(&[10; 9]), MAX_MESSAGES);
        assert_eq!(of(&[MAX_CHARS]), 1);
        assert_eq!(of(&[MAX_CHARS + 1]), 0);
        // The third one would fit: it does not overtake the second.
        assert_eq!(of(&[1_500, 600, 10]), 1);
    }
}
