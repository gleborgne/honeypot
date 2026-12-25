//! What the events of an agent show of its work, in one line for the concierge: the facts the
//! human sees on the screen, so that nobody has to ask the agent.

use honeypot_core::projection::{AgentWait, ExecutionState, FileOutcome, OpenAction, WaitReason};
use jiff::Timestamp;

use crate::concierge::excerpt;

/// Agents described in the card of one task; the others are counted.
const MAX_AGENTS: usize = 8;
/// Running actions named for one agent; the others are counted.
const MAX_ACTIONS: usize = 3;
const TARGET_CHARS: usize = 100;

/// "running Bash `npm run build` for 4 min; last sign 1 min ago". `None`: nothing to say.
pub(crate) fn facts(state: &ExecutionState, agent: &str, now: Timestamp) -> Option<String> {
    let track = state.agents.get(agent)?;
    let requests = state.requests_to(agent);
    if !track.status.is_live() {
        return (requests.lost > 0)
            .then(|| format!("ended without receiving {} request(s)", requests.lost));
    }
    let pulse = &track.pulse;
    let ago = |at: Timestamp| minutes(at, now);
    let mut out: Vec<String> = Vec::new();
    if let Some(wait) = state.agent_wait(agent) {
        out.push(wait_words(&wait, now));
    }
    let shown = pulse.actions.iter().rev().take(MAX_ACTIONS);
    out.extend(shown.map(|a| format!("running {} for {}", action_words(a), ago(a.started_at))));
    let more = pulse.actions.len().saturating_sub(MAX_ACTIONS) + pulse.more_actions as usize;
    if more > 0 {
        out.push(format!("{more} other action(s) running"));
    }
    if let Some(file) = pulse.files.last() {
        let outcome = match file.outcome {
            FileOutcome::Attempted => "tried to write (result unknown)",
            FileOutcome::Confirmed => "wrote",
            FileOutcome::Failed => "failed to write",
        };
        let path = quoted(&file.path);
        out.push(format!("last {outcome} {path} {} ago", ago(file.at)));
    }
    if let Some(check) = &pulse.check {
        let result = if check.passed { "passed" } else { "failed" };
        let name = quoted(&check.name);
        out.push(format!("check {name} {result} {} ago", ago(check.at)));
    }
    if requests.waiting > 0 {
        out.push(format!(
            "{} request(s) of other agents wait for it",
            requests.waiting
        ));
    }
    if requests.overdue > 0 {
        out.push(format!(
            "{} request(s) of other agents without an answer in time",
            requests.overdue
        ));
    }
    if let Some(file) = state.shared_files(agent).first() {
        let others = file.agents.join(", ");
        let path = quoted(&file.path);
        out.push(format!("changes {path} at the same time as {others}"));
    }
    out.push(match pulse.seen_at {
        Some(at) => format!("last sign {} ago", ago(at)),
        None => "no sign yet".to_owned(),
    });
    if pulse.partial {
        out.push("its harness does not say when an action ends".to_owned());
    }
    Some(out.join("; "))
}

/// What was seen of the agents of a live run, for the digest: those that wait first, since a
/// person may have to act, then the ones seen last. And how many are left out.
pub(crate) fn seen(state: &ExecutionState, now: Timestamp) -> (Vec<String>, usize) {
    let mut live: Vec<_> = state
        .agents
        .iter()
        .filter(|(_, track)| track.status.is_live())
        .map(|(id, track)| {
            let rank = match state.agent_wait(id).map(|w| w.reason) {
                Some(WaitReason::Human | WaitReason::Permission | WaitReason::SignIn) => 0,
                Some(_) => 2,
                None => 1,
            };
            (rank, std::cmp::Reverse(track.pulse.seen_at), id)
        })
        .collect();
    live.sort();
    let more = live.len().saturating_sub(MAX_AGENTS);
    let lines = live.iter().take(MAX_AGENTS).filter_map(|(_, _, id)| {
        let name = state.agents[*id].label.as_deref();
        let name = name.map_or_else(String::new, |l| format!(" ({})", excerpt(l, 60)));
        Some(format!("{id}{name}: {}", facts(state, id, now)?))
    });
    (lines.collect(), more)
}

fn minutes(at: Timestamp, now: Timestamp) -> String {
    match now.duration_since(at).as_secs() / 60 {
        ..1 => "less than 1 min".to_owned(),
        n => format!("{n} min"),
    }
}

fn quoted(text: &str) -> String {
    format!("`{}`", excerpt(&text.replace('`', "'"), TARGET_CHARS))
}

fn action_words(action: &OpenAction) -> String {
    match &action.target {
        Some(target) => format!("{} {}", action.tool, quoted(target)),
        None => action.tool.clone(),
    }
}

fn wait_words(wait: &AgentWait, now: Timestamp) -> String {
    let what = match wait.reason {
        WaitReason::Human => "the answer to its question".to_owned(),
        WaitReason::Permission => "a permission of the human".to_owned(),
        WaitReason::Children if !wait.agents.is_empty() => wait.agents.join(", "),
        WaitReason::Children => "the agents it created".to_owned(),
        WaitReason::Message => "the next message of the human".to_owned(),
        WaitReason::SignIn => "the human to sign in".to_owned(),
        WaitReason::Slot => "a free place".to_owned(),
        WaitReason::Quota => "the quota of its harness".to_owned(),
        WaitReason::Paused => "the human to resume the run".to_owned(),
    };
    match wait.since {
        Some(since) => format!("waits for {what} for {}", minutes(since, now)),
        None => format!("waits for {what}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_core::projection::Projection;
    use honeypot_core::{AgentMailSent, EventEnvelope, EventPayload, ExecutionEvent, MailOutcome};
    use serde_json::json;

    /// One event per minute from 10:00.
    fn state(events: Vec<serde_json::Value>) -> ExecutionState {
        let envelopes: Vec<EventEnvelope<ExecutionEvent>> = events
            .into_iter()
            .zip(0u64..)
            .map(|(event, n)| EventEnvelope {
                v: ExecutionEvent::SCHEMA_VERSION,
                seq: n + 1,
                ts: format!("2026-06-01T10:{n:02}:00Z").parse().unwrap(),
                event: serde_json::from_value(event).unwrap(),
            })
            .collect();
        ExecutionState::replay(&envelopes)
    }

    fn json_of(event: ExecutionEvent) -> serde_json::Value {
        serde_json::to_value(event).unwrap()
    }

    fn started() -> Vec<serde_json::Value> {
        let status = json!({ "type": "agent_status_changed", "step": "work", "agent": "dev-1", "status": "running" });
        let agent = json!({ "type": "agent_registered", "step": "work", "agent": "dev-1", "name": "dev", "role": "step_agent" });
        vec![agent, status]
    }

    fn request() -> serde_json::Value {
        json_of(ExecutionEvent::AgentMailSent(AgentMailSent {
            id: "m1".into(),
            to: "dev-1".into(),
            from: "lead-2".into(),
            from_name: "lead".into(),
            text: "Which port?".into(),
            needs_reply: true,
            reply_to: None,
            deadline: None,
        }))
    }

    fn at(minute: u8) -> Timestamp {
        format!("2026-06-01T10:{minute:02}:00Z").parse().unwrap()
    }

    #[test]
    fn a_long_command_shows_as_running_and_not_as_done() {
        let mut events = started();
        events.push(json!({ "type": "tool_call", "step": "work", "agent": "dev-1", "tool": "Bash", "input": { "command": "npm run `build`" }, "call_id": "c1" }));
        events.push(request());
        let facts = facts(&state(events), "dev-1", at(9)).unwrap();
        assert_eq!(
            facts,
            "running Bash `npm run 'build'` for 7 min; 1 request(s) of other agents wait for it; \
             last sign 7 min ago"
        );
    }

    #[test]
    fn the_digest_reads_the_agents_that_wait_for_the_human_first() {
        let mut events = started();
        for n in 2..=12 {
            let agent = format!("dev-{n}");
            events.push(json!({ "type": "agent_registered", "step": "work", "agent": agent, "name": "dev", "role": "sub_agent" }));
            events.push(json!({ "type": "agent_status_changed", "step": "work", "agent": agent, "status": "running" }));
        }
        events.push(json!({ "type": "human_requested", "request": "q1", "step": "work", "kind": "ask_human", "prompt": "Which one?", "agent": "dev-7" }));
        events.push(json!({ "type": "agent_status_changed", "step": "work", "agent": "dev-3", "status": "succeeded" }));
        let (lines, more) = seen(&state(events), at(40));
        assert_eq!((lines.len(), more), (MAX_AGENTS, 3));
        assert!(
            lines[0].starts_with("dev-7: waits for the answer to its question"),
            "{lines:?}"
        );
        assert!(!lines.iter().any(|l| l.starts_with("dev-3:")), "{lines:?}");
    }

    #[test]
    fn an_agent_back_at_work_after_the_end_of_the_run_is_told() {
        let mut events = started();
        events.push(json!({ "type": "status_changed", "status": "succeeded" }));
        assert!(seen(&state(events.clone()), at(9)).0.is_empty());
        // The human goes on with it.
        events.push(json!({ "type": "agent_status_changed", "step": "work", "agent": "dev-1", "status": "running" }));
        let state = state(events);
        assert!(state.is_finished());
        assert!(facts(&state, "dev-1", at(9)).is_some_and(|f| f.contains("last sign")));
        assert_eq!(seen(&state, at(9)).0.len(), 1);
    }

    #[test]
    fn two_agents_on_one_file_are_told_to_the_concierge() {
        let mut events = started();
        events.push(json!({ "type": "agent_registered", "step": "work", "agent": "dev-2", "name": "dev", "role": "sub_agent" }));
        events.push(json!({ "type": "agent_status_changed", "step": "work", "agent": "dev-2", "status": "running" }));
        for agent in ["dev-1", "dev-2"] {
            events.push(json!({ "type": "tool_call", "step": "work", "agent": agent, "tool": "Edit", "input": { "file_path": "src/a.rs" }, "call_id": agent }));
        }
        let facts = facts(&state(events), "dev-1", at(9)).unwrap();
        assert!(
            facts.contains("changes `src/a.rs` at the same time as dev-2"),
            "{facts}"
        );
    }

    #[test]
    fn an_ended_agent_only_says_what_it_left() {
        let mut events = started();
        events.push(request());
        events.push(json_of(ExecutionEvent::AgentMailSettled {
            message: "m1".into(),
            outcome: MailOutcome::Undelivered,
        }));
        events.push(json!({ "type": "agent_status_changed", "step": "work", "agent": "dev-1", "status": "failed" }));
        let state = state(events);
        assert_eq!(
            facts(&state, "dev-1", at(9)).as_deref(),
            Some("ended without receiving 1 request(s)")
        );
        assert_eq!(facts(&state, "nobody", at(9)), None);
    }
}
