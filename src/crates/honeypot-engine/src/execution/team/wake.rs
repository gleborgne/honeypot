//! What wakes an agent up: mail of other agents and results of its own.

use crate::tools::{AgentId, AgentMail, SubAgentResult};

use crate::execution::ctx::ExecutionCtx;

use super::Team;

/// Longest report copied in a wake-up prompt; `read_result` gives the whole text.
pub(super) const MAX_REPORT_CHARS: usize = 8_000;

/// An agent that ended without a word can still be asked.
pub(crate) const NO_REPORT: &str = "It ended without a report. It can still give one: ask it with \
     `send_message` and `needs_reply: true`, rather than create another agent.";

impl ExecutionCtx {
    /// The prompt that wakes `id` up: messages of other agents, and the results it has not
    /// read once no agent of its own works any more. The failure of an agent it needs, and the
    /// results it wants early, do not wait for the others. `None`: nothing new, it is finished.
    pub fn wake_prompt(&self, id: &AgentId, team: &Team) -> Option<String> {
        let mail = self.take_mail(id);
        let running = team.running();
        let early = team.early_news_at().is_some();
        let results = if running.is_empty() || team.has_failures() || early {
            team.take_untold()
        } else {
            Vec::new()
        };
        (!mail.is_empty() || !results.is_empty()).then(|| wake_text(&mail, &results, &running))
    }
}

/// Mail as its reader sees it. Empty without mail.
pub(crate) fn mail_text(mail: &[AgentMail]) -> String {
    if mail.is_empty() {
        return String::new();
    }
    let mut out = String::from("Messages from other agents:\n");
    for m in mail {
        let m = &m.mail;
        let kind = if m.needs_reply {
            format!(", request {}", m.id)
        } else if let Some(request) = &m.reply_to {
            format!(", answer to {request}")
        } else {
            String::new()
        };
        out.push_str(&format!(
            "\n- {} ({}{kind}): {}\n",
            m.from, m.from_name, m.text
        ));
    }
    if mail.iter().any(|m| m.mail.needs_reply) {
        out.push_str(
            "\nA request expects an answer or an action of yours. Answer its author with \
             `send_message`, with the id of the request in `reply_to`.\n",
        );
    }
    out
}

/// `running`: the agents of the reader that still work.
pub(super) fn wake_text(
    mail: &[AgentMail],
    results: &[SubAgentResult],
    running: &[AgentId],
) -> String {
    let mut out = mail_text(mail);
    if !results.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        if running.is_empty() {
            out.push_str("What you started has finished. Continue your work with the results.\n");
        } else {
            let names: Vec<&str> = running.iter().map(AgentId::as_str).collect();
            let names = names.join(", ");
            out.push_str(&if results.iter().any(|r| !r.succeeded) {
                format!(
                    "An agent you started has failed. These ones still work, nothing stopped \
                     them: {names}. Decide what to do about the failure: start again, change the \
                     plan, stop an agent that has become useless. Then end your turn: you are \
                     woken up with the other results.\n"
                )
            } else {
                format!(
                    "Agents you started have finished. These ones still work: {names}. Do what \
                     you can with these results, then end your turn: you are woken up with the \
                     other ones.\n"
                )
            });
        }
        for r in results {
            let outcome = if r.succeeded { "succeeded" } else { "failed" };
            out.push_str(&format!("\n## {} ({outcome})\n\n", r.agent));
            let report = r.report();
            let text = report.as_deref().unwrap_or(NO_REPORT).trim();
            match text.char_indices().nth(MAX_REPORT_CHARS) {
                Some((cut, _)) => {
                    out.push_str(&text[..cut]);
                    out.push_str("\n[…] Shortened: `read_result` gives the whole report.\n");
                }
                None => {
                    out.push_str(text);
                    out.push('\n');
                }
            }
        }
    }
    out
}
