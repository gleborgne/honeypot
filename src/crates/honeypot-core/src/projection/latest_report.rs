//! The report the human reads first to know what was done on a task.

use std::collections::BTreeSet;

use jiff::{SignedDuration, Timestamp};

use super::TaskState;
use super::result_facts::{family, runs_since};
use crate::{AgentRef, DocumentKind, DocumentRecord, ExecutionId, is_summary};

/// The name of the last report of the task: a document of kind `report`, or one named as a
/// summary, whatever run wrote it. Those of the agents in charge come before those of their
/// helpers. A task that only looked at something has no report: its last audit is then the one to
/// read. A document named as the summary that the same run wrote next to a report only says it again:
/// the report wins. `created_by_agent`: whether another agent created this one in its run.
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
    let reports = |name: &str, d: &DocumentRecord| {
        d.kind == DocumentKind::Report || is_summary(name).is_some()
    };
    let repeats = |name: &str, d: &DocumentRecord| {
        is_summary(name) == Some(true)
            && state.documents.iter().any(|(other, report)| {
                report.kind == DocumentKind::Report
                    && is_summary(other).is_none()
                    && run_of(report) == run_of(d)
                    && d.updated_at.duration_since(report.updated_at).abs() <= ONE_DELIVERY
            })
    };
    (state.documents.iter())
        .filter(|(name, d)| reports(name, d) || d.kind == DocumentKind::Audit)
        .filter(|(name, d)| !repeats(name, d))
        .max_by_key(|(name, d)| (reports(name, d), !helps(d), d.updated_at))
        .map(|(name, _)| name.as_str())
}

/// Two documents published within this time end the same work.
const ONE_DELIVERY: SignedDuration = SignedDuration::from_mins(10);

fn run_of(document: &DocumentRecord) -> Option<&ExecutionId> {
    let author = document.updated_by.agent().or(document.author.agent());
    author.map(|author| &author.execution)
}

/// How many files of code were written for sure after this document: by the run that wrote it, and
/// by those that came later. `written`: the files a run wrote after that time.
pub fn changes_since(
    state: &TaskState,
    document: &DocumentRecord,
    written: impl Fn(&ExecutionId, Timestamp) -> Vec<String>,
) -> u32 {
    let since = document.updated_at;
    let author = document.updated_by.agent().or(document.author.agent());
    let record = state.record.as_ref();
    let own = family(record, author.map(|author| &author.execution));
    let runs = runs_since(record, own, since);
    let files: BTreeSet<String> = runs.iter().flat_map(|run| written(run, since)).collect();
    files.len() as u32
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Actor;
    use crate::event::{EventEnvelope, RunOrigin, TaskEvent};
    use crate::projection::Projection;
    use crate::projection::test_util::envelopes;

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
            tries: vec![],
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
        // Better than nothing, until a report is there.
        assert_eq!(found(events.clone()).as_deref(), Some("audit"));
        events.push(written("summary", Report, "a", "dev-1"));
        events.push(written("bilan-suppression", Report, "b", "dev-1"));
        events.push(written("plan", Plan, "b", "dev-1"));
        assert_eq!(found(events.clone()).as_deref(), Some("bilan-suppression"));
        events.push(written("fix-summary", Other, "b", "dev-1"));
        assert_eq!(found(events).as_deref(), Some("fix-summary"));
    }

    #[test]
    fn a_summary_written_next_to_the_report_does_not_hide_it() {
        let mut events = vec![created(), launched("a", None), launched("b", None)];
        events.push(written("rapport", Report, "a", "dev-1"));
        events.push(written("summary", Report, "a", "dev-1"));
        assert_eq!(found(events.clone()).as_deref(), Some("rapport"));
        // Another run, or much later: it tells something new.
        let mut other = events.clone();
        other.push(written("summary", Report, "b", "dev-1"));
        assert_eq!(found(other).as_deref(), Some("summary"));
        for _ in 0..12 {
            events.push(launched("later", None));
        }
        events.push(written("summary", Report, "a", "dev-1"));
        assert_eq!(found(events).as_deref(), Some("summary"));
    }

    #[test]
    fn a_later_audit_does_not_hide_the_report() {
        let mut events = vec![created(), launched("a", None)];
        events.push(written("plan", Plan, "a", "dev-1"));
        assert_eq!(found(events.clone()), None);
        events.push(written("bilan", Report, "a", "helper"));
        events.push(written("audit", Audit, "a", "dev-1"));
        assert_eq!(found(events).as_deref(), Some("bilan"));
    }

    #[test]
    fn the_code_written_after_the_report_is_counted_once_per_file() {
        let events = vec![
            created(),
            launched("variant", None),
            launched("a", None),
            launched("below", Some("a")),
            written("bilan", Report, "a", "dev-1"),
            launched("later", None),
        ];
        let mut events: Vec<EventEnvelope<TaskEvent>> = envelopes(events);
        for (minute, event) in events.iter_mut().enumerate() {
            event.ts = Timestamp::from_second(1_800_000_000 + minute as i64 * 60).unwrap();
        }
        let state = TaskState::replay(&events);
        let document = &state.documents["bilan"];
        let changes = changes_since(&state, document, |run, since| {
            assert_eq!(since, document.updated_at);
            match run.as_str() {
                "a" => vec!["src/a.rs".into()],
                "below" => vec!["src/b.rs".into()],
                "later" => vec!["src/a.rs".into(), "src/c.rs".into()],
                // It changed its own copy of the code, at the same time.
                other => panic!("{other} does not count"),
            }
        });
        assert_eq!(changes, 3);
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
