//! What the agents of a batch said, for the small agent that writes its note.

use jiff::Timestamp;

use crate::{EventEnvelope, ExecutionEvent, ExecutionId};

/// A message of an agent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Word {
    pub execution: ExecutionId,
    pub agent: String,
    /// Nobody created this agent, in the run the human started.
    pub chief: bool,
    pub text: String,
    pub at: Timestamp,
}

/// Most messages kept, the latest ones.
const MAX_WORDS: usize = 60;

/// The messages written between the two moments, oldest first. `runs`: the run of the human
/// first, then those below it.
pub fn words(
    runs: &[(ExecutionId, Vec<EventEnvelope<ExecutionEvent>>)],
    from: Timestamp,
    to: Timestamp,
) -> Vec<Word> {
    let mut out = Vec::new();
    for (at, (execution, events)) in runs.iter().enumerate() {
        let mut children = std::collections::BTreeSet::new();
        for envelope in events.iter().take_while(|e| e.ts <= to) {
            match &envelope.event {
                ExecutionEvent::AgentRegistered {
                    agent,
                    parent: Some(_),
                    ..
                } => {
                    children.insert(agent.as_str());
                }
                ExecutionEvent::AgentMessage { agent, text, .. }
                    if envelope.ts >= from && !text.trim().is_empty() =>
                {
                    out.push(Word {
                        execution: execution.clone(),
                        agent: agent.clone(),
                        chief: at == 0 && !children.contains(agent.as_str()),
                        text: text.trim().to_owned(),
                        at: envelope.ts,
                    });
                }
                _ => {}
            }
        }
    }
    out.sort_by_key(|w| w.at);
    let over = out.len().saturating_sub(MAX_WORDS);
    out.drain(..over);
    out
}
