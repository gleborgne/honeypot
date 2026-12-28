//! What the human may answer to the last turn of an agent, while nothing came after it.

use std::collections::BTreeMap;

use super::AgentTrack;
use crate::AgentRunStatus;
use crate::event::{EventEnvelope, ExecutionEvent};

/// The change an event makes: whose suggestion, and what it is now.
fn change(event: &ExecutionEvent) -> Option<(&str, Option<&str>)> {
    match event {
        ExecutionEvent::ReplySuggested(s) => Some((&s.agent, Some(s.text.trim()))),
        ExecutionEvent::HumanMessage { agent, .. }
        | ExecutionEvent::AgentSessionStarted { agent, .. }
        | ExecutionEvent::AgentMessage { agent, .. }
        | ExecutionEvent::AgentImages { agent, .. }
        | ExecutionEvent::ToolCall { agent, .. }
        | ExecutionEvent::AgentTurnStopped { agent, .. }
        | ExecutionEvent::AgentError { agent, .. }
        | ExecutionEvent::AgentStatusChanged {
            agent,
            status: AgentRunStatus::Queued | AgentRunStatus::Running,
            ..
        } => Some((agent, None)),
        _ => None,
    }
}

fn kept(text: Option<&str>) -> Option<String> {
    text.filter(|text| !text.is_empty()).map(str::to_owned)
}

pub(super) fn follow(agents: &mut BTreeMap<String, AgentTrack>, event: &ExecutionEvent) {
    if let Some((agent, text)) = change(event)
        && let Some(track) = agents.get_mut(agent)
    {
        track.pulse.suggestion = kept(text);
    }
}

/// What the human may answer to `agent` now, from its journal.
pub fn reply_suggestion(events: &[EventEnvelope<ExecutionEvent>], agent: &str) -> Option<String> {
    let last = events
        .iter()
        .rev()
        .find_map(|env| match change(&env.event) {
            Some((of, text)) if of == agent => Some(text),
            _ => None,
        });
    kept(last.flatten())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::test_util::envelopes;
    use crate::{ReplySuggested, StepId};

    fn suggested(agent: &str, text: &str) -> ExecutionEvent {
        ExecutionEvent::ReplySuggested(ReplySuggested {
            step: StepId::from("s"),
            agent: agent.into(),
            text: text.into(),
        })
    }

    fn said(agent: &str) -> ExecutionEvent {
        ExecutionEvent::AgentMessage {
            step: StepId::from("s"),
            agent: agent.into(),
            text: "Done.".into(),
        }
    }

    #[test]
    fn a_suggestion_lasts_until_its_agent_goes_on() {
        let mut events = vec![said("a"), suggested("a", " push it "), said("b")];
        let read = |events: &[ExecutionEvent]| reply_suggestion(&envelopes(events.to_vec()), "a");
        assert_eq!(read(&events).as_deref(), Some("push it"));
        events.push(said("a"));
        assert_eq!(read(&events), None);
        events.push(suggested("a", "  "));
        assert_eq!(read(&events), None, "nothing to write");
    }
}
