//! The short hand-back of an agent another one created: what it says in a few lines, with the
//! files and the tests HoneyPot saw. Its creator reads that; `read_result` gives everything.

use honeypot_core::{ExecutionEvent, HandBack, TeamEvent};

use crate::tools::{AgentId, AgentInfo, SubAgentResult, ToolError};

use super::ctx::ExecutionCtx;

/// What an agent created by another one is told about its end.
pub(crate) const ASK: &str = "When you have finished, call `submit_result` with what is done, what \
     is left and what the other agent should watch out for, three short lines each at most. \
     HoneyPot adds the files and the tests itself. Then end your turn.";

impl ExecutionCtx {
    /// What `agent` says of its work. It may say it again: the last time counts.
    pub(crate) fn submit_hand_back(
        &self,
        agent: &AgentInfo,
        said: HandBack,
    ) -> Result<(), ToolError> {
        if agent.parent.is_none() {
            return Err(ToolError::forbidden(
                "nobody created you: say it in your last message",
            ));
        }
        let said = said.checked().map_err(ToolError::invalid)?;
        if !said.is_told() {
            return Err(ToolError::invalid("say at least what is done"));
        }
        let id = agent.id.as_str();
        let hand_back = self
            .journal
            .with_state(|state| state.with_what_was_seen(id, said));
        self.append(ExecutionEvent::Team(TeamEvent::HandedBack {
            agent: id.to_owned(),
            hand_back,
        }))?;
        Ok(())
    }

    /// Whether `agent` has said what it did, with `submit_result`.
    pub(crate) fn has_handed_back(&self, agent: &AgentId) -> bool {
        self.journal.with_state(|state| {
            (state.team.hand_backs.get(agent.as_str())).is_some_and(|r| r.hand_back.is_told())
        })
    }

    /// `agent` is over: its hand-back, with everything that was seen of it since it spoke.
    /// `None`: it said nothing, and nothing was seen.
    pub(crate) fn close_hand_back(&self, agent: &AgentId) -> Option<HandBack> {
        let id = agent.as_str();
        let (said, full) = self.journal.with_state(|state| {
            let said = state.team.hand_backs.get(id).map(|r| r.hand_back.clone());
            let full = state.with_what_was_seen(id, said.clone().unwrap_or_default());
            (said, full)
        });
        if full == HandBack::default() {
            return None;
        }
        if said.as_ref() != Some(&full)
            && let Err(e) = self.append(ExecutionEvent::Team(TeamEvent::HandedBack {
                agent: id.to_owned(),
                hand_back: full.clone(),
            }))
        {
            tracing::warn!(agent = %agent, error = %e, "journaling a hand-back");
        }
        Some(full)
    }
}

impl SubAgentResult {
    /// What its creator is told: the hand-back when the agent wrote one, else its last message.
    pub fn report(&self) -> Option<String> {
        if !self.succeeded {
            return self.error.clone();
        }
        match self.short() {
            Some(short) => Some(format!("{short}\n`read_result` gives everything it wrote.")),
            None => self.message.clone(),
        }
    }

    /// The hand-back, then the whole last message.
    pub fn whole(&self) -> Option<String> {
        if !self.succeeded {
            return self.error.clone();
        }
        match (self.short(), &self.message) {
            (Some(short), Some(message)) => Some(format!("{short}\n{message}")),
            (short, message) => short.or_else(|| message.clone()),
        }
    }

    fn short(&self) -> Option<String> {
        self.hand_back
            .as_ref()
            .filter(|h| h.is_told())
            .map(in_lines)
    }
}

fn in_lines(hand_back: &HandBack) -> String {
    let mut out = String::new();
    let said = [
        ("Done", &hand_back.done),
        ("Left", &hand_back.left),
        ("Watch out", &hand_back.risks),
    ];
    for (title, lines) in said {
        if !lines.is_empty() {
            out.push_str(&format!("{title}:\n"));
            for line in lines {
                out.push_str(&format!("- {line}\n"));
            }
        }
    }
    if !hand_back.files.is_empty() {
        let more = match hand_back.more_files {
            0 => String::new(),
            more => format!(" and {more} more"),
        };
        out.push_str(&format!(
            "Files HoneyPot saw it change: {}{more}\n",
            hand_back.files.join(", ")
        ));
    }
    if let Some(tests) = &hand_back.tests {
        let outcome = match (tests.passed, tests.failed) {
            (true, _) => "passed".to_owned(),
            (false, Some(failed)) => format!("failed ({failed})"),
            (false, None) => "failed".to_owned(),
        };
        let name = tests.name.as_deref().unwrap_or("tests");
        let old = match tests.changes_since {
            0 => "",
            _ => ", before its last changes",
        };
        out.push_str(&format!(
            "Last tests HoneyPot saw: {name}, {outcome}{old}\n"
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn result(hand_back: Option<HandBack>) -> SubAgentResult {
        SubAgentResult {
            agent: AgentId::from("dev-2"),
            name: "dev".into(),
            succeeded: true,
            message: Some("A long story.".into()),
            error: None,
            hand_back,
        }
    }

    #[test]
    fn the_creator_reads_the_short_form_when_there_is_one() {
        assert_eq!(result(None).report().unwrap(), "A long story.");
        let seen = HandBack {
            files: vec!["src/a.rs".into()],
            more_files: 2,
            ..HandBack::default()
        };
        // HoneyPot alone saw something: the words of the agent are still its message.
        assert_eq!(
            result(Some(seen.clone())).report().unwrap(),
            "A long story."
        );
        let told = result(Some(HandBack {
            done: vec!["42 texts".into()],
            ..seen
        }));
        let report = told.report().unwrap();
        assert!(
            report.starts_with(
                "Done:\n- 42 texts\nFiles HoneyPot saw it change: src/a.rs and 2 more\n"
            )
        );
        assert!(!report.contains("story") && report.contains("read_result"));
        assert!(told.whole().unwrap().ends_with("A long story."));
        let failed = SubAgentResult::failed("dev-3".into(), "dev".into(), "no key".into());
        assert_eq!(failed.report().unwrap(), "no key");
    }
}
