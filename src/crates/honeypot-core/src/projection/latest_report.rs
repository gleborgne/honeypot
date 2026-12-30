//! The report the human reads first to know what was done on a task.

use super::TaskState;
use crate::{AgentRef, DocumentKind, DocumentRecord, is_summary};

/// The name of the last report of the task: a document of kind `report`, or one named as a
/// summary, whatever run wrote it. Those of the agents in charge come before those of their
/// helpers. `created_by_agent`: whether another agent created this one in its run.
pub fn latest_report(
    state: &TaskState,
    created_by_agent: impl Fn(&AgentRef) -> bool,
) -> Option<&str> {
    let helps = |document: &DocumentRecord| {
        // A version of the human stays the work of the agent that wrote the first one.
        let Some(author) = document.updated_by.agent().or(document.author.agent()) else {
            return false;
        };
        let runs = state.record.iter().flat_map(|record| &record.executions);
        let mut below = runs.filter(|run| run.origin.is_some());
        below.any(|run| run.execution == author.execution) || created_by_agent(author)
    };
    (state.documents.iter())
        .filter(|(name, d)| d.kind == DocumentKind::Report || is_summary(name).is_some())
        .max_by_key(|(_, document)| (!helps(document), document.updated_at))
        .map(|(name, _)| name.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{EventEnvelope, RunOrigin, TaskEvent};
    use crate::projection::Projection;
    use crate::projection::test_util::envelopes;
    use crate::{Actor, ExecutionId};
    use jiff::Timestamp;

    fn created() -> TaskEvent {
        TaskEvent::TaskCreated {
            task: "t".into(),
            title: "Task".into(),
            projects: vec![],
            groups: vec![],
            description: String::new(),
            success_criteria: vec![],
            ticket_url: None,
            external_content: false,
        }
    }

    fn launched(id: &str, from: Option<&str>) -> TaskEvent {
        TaskEvent::ExecutionCreated {
            chat: None,
            execution: id.into(),
            project: "p".into(),
            orchestration: "default".into(),
            origin: from.map(|from| RunOrigin {
                execution: from.into(),
                agent: "dev-1".into(),
                key: "k".into(),
                title: "Run".into(),
                prompt: String::new(),
            }),
        }
    }

    fn written(name: &str, kind: DocumentKind, run: &str, agent: &str) -> TaskEvent {
        TaskEvent::DocumentPublished {
            document: name.into(),
            kind,
            title: name.into(),
            summary: String::new(),
            version: 1,
            by: Actor::Agent(AgentRef {
                execution: ExecutionId::from(run),
                agent: agent.into(),
            }),
            items: vec![],
            execution: None,
            step: None,
            code: None,
            questions: vec![],
        }
    }

    /// The events happen one minute apart. `helper` is an agent another one created.
    fn found(events: Vec<TaskEvent>) -> Option<String> {
        let mut events: Vec<EventEnvelope<TaskEvent>> = envelopes(events);
        for (minute, event) in events.iter_mut().enumerate() {
            event.ts = Timestamp::from_second(1_800_000_000 + minute as i64 * 60).unwrap();
        }
        let state = TaskState::replay(&events);
        latest_report(&state, |author| author.agent == "helper").map(str::to_owned)
    }

    use DocumentKind::{Audit, Other, Plan, Report};

    #[test]
    fn the_last_report_wins_whatever_its_name() {
        let mut events = vec![created(), launched("a", None), launched("b", None)];
        events.push(written("audit", Audit, "a", "dev-1"));
        assert_eq!(found(events.clone()), None);
        events.push(written("summary", Report, "a", "dev-1"));
        events.push(written("bilan-suppression", Report, "b", "dev-1"));
        events.push(written("plan", Plan, "b", "dev-1"));
        assert_eq!(found(events.clone()).as_deref(), Some("bilan-suppression"));
        events.push(written("fix-summary", Other, "b", "dev-1"));
        assert_eq!(found(events).as_deref(), Some("fix-summary"));
    }

    #[test]
    fn the_report_of_a_helper_only_counts_without_another() {
        let mut events = vec![created(), launched("a", None), launched("below", Some("a"))];
        events.push(written("helped", Report, "a", "helper"));
        assert_eq!(found(events.clone()).as_deref(), Some("helped"));
        events.push(written("whole", Report, "a", "dev-1"));
        events.push(written("part", Report, "a", "helper"));
        events.push(written("lot", Report, "below", "dev-1"));
        assert_eq!(found(events).as_deref(), Some("whole"));
    }
}
