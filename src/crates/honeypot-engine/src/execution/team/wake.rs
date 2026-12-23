//! What wakes an agent up: mail of other agents and results of its own.

use crate::tools::{AgentId, AgentMail, SubAgentResult};

use crate::execution::ctx::ExecutionCtx;

use super::Team;

/// Longest report copied in a wake-up prompt; `read_result` gives the whole text.
pub(super) const MAX_REPORT_CHARS: usize = 8_000;

impl ExecutionCtx {
    /// The prompt that wakes `id` up: messages of other agents, and the results it has not
    /// read once no agent of its own works any more. The failure of an agent it needs does not
    /// wait for the others. `None`: nothing new, it is finished.
    pub fn wake_prompt(&self, id: &AgentId, team: &Team) -> Option<String> {
        let mail = self
            .with_agent(id, |e| std::mem::take(&mut e.mailbox))
            .unwrap_or_default();
        let running = team.running();
        let results = if running.is_empty() || team.has_failures() {
            team.take_untold()
        } else {
            Vec::new()
        };
        (!mail.is_empty() || !results.is_empty()).then(|| wake_text(&mail, &results, &running))
    }

    pub fn has_mail(&self, id: &AgentId) -> bool {
        self.with_agent(id, |e| !e.mailbox.is_empty())
            .unwrap_or(false)
    }
}

/// `running`: the agents of the reader that still work.
pub(super) fn wake_text(
    mail: &[AgentMail],
    results: &[SubAgentResult],
    running: &[AgentId],
) -> String {
    let mut out = String::new();
    if !mail.is_empty() {
        out.push_str("Messages from other agents:\n");
        for m in mail {
            out.push_str(&format!("\n- {} ({}): {}\n", m.from, m.from_name, m.text));
        }
    }
    if !results.is_empty() {
        if !out.is_empty() {
            out.push('\n');
        }
        if running.is_empty() {
            out.push_str("What you started has finished. Continue your work with the results.\n");
        } else {
            let names: Vec<&str> = running.iter().map(AgentId::as_str).collect();
            out.push_str(&format!(
                "An agent you started has failed. These ones still work, nothing stopped them: \
                 {}. Decide what to do about the failure: start again, change the plan, stop \
                 an agent that has become useless. Then end your turn: you are woken up with \
                 the other results.\n",
                names.join(", ")
            ));
        }
        for r in results {
            let (outcome, text) = if r.succeeded {
                ("succeeded", r.message.as_deref())
            } else {
                ("failed", r.error.as_deref())
            };
            out.push_str(&format!("\n## {} ({outcome})\n\n", r.agent));
            let text = text.unwrap_or("(no report)").trim();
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
