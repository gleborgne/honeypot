//! The points that were about to go out, until the journal says how it ended.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{SentTo, TaskState};
use crate::{ExecutionId, PointsSending, PointsTo, ProjectId};

/// An intention nothing settled: the points went out, or the service stopped before.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenSending {
    pub intent: PointsSending,
    pub at: Timestamp,
    /// A launch: the run journaled after it. One launch at a time writes in a task, so the first
    /// run of the human that follows the intention is the one it announced.
    pub run: Option<ExecutionId>,
}

impl TaskState {
    pub(super) fn points_submitted(
        &mut self,
        at: Timestamp,
        ids: &[u64],
        execution: &ExecutionId,
        sending: Option<&PointsSending>,
        settles: Option<&String>,
    ) {
        let settled = settles
            .and_then(|key| self.sending.iter().position(|s| s.intent.key == *key))
            .map(|at| self.sending.remove(at).intent.to);
        if let Some(intent) = sending {
            self.sending.push(OpenSending {
                intent: intent.clone(),
                at,
                run: None,
            });
        }
        let Some(record) = self.record.as_mut() else {
            return;
        };
        let message = match &settled {
            Some(PointsTo::Agent { agent, message, .. }) => {
                Some((agent.as_str(), message.as_str()))
            }
            _ => None,
        };
        for id in ids {
            if let Some(point) = record.point_mut(&id.to_string()) {
                point.send(at, SentTo { execution, message });
            }
        }
    }

    /// A run of the human is journaled: it answers the launch that was announced.
    pub(super) fn announced_run(
        &mut self,
        execution: &ExecutionId,
        project: &ProjectId,
        orchestration: &str,
    ) {
        let announced = self.sending.iter_mut().find(|s| {
            s.run.is_none()
                && matches!(&s.intent.to, PointsTo::Launch { project: p, orchestration: o }
                    if p == project && o == orchestration)
        });
        if let Some(sending) = announced {
            sending.run = Some(execution.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::projection::test_util::envelopes;
    use crate::projection::{Projection, TaskState};
    use crate::{PointsSending, PointsTo, TaskEvent};

    fn launch(key: &str) -> TaskEvent {
        TaskEvent::PointsSubmitted {
            ids: vec![],
            execution: "".into(),
            sending: Some(PointsSending {
                key: key.into(),
                ids: vec![2],
                to: PointsTo::Launch {
                    project: "api".into(),
                    orchestration: "dev".into(),
                },
            }),
            settles: None,
        }
    }

    fn settled(key: &str, ids: Vec<u64>) -> TaskEvent {
        TaskEvent::PointsSubmitted {
            ids,
            execution: "run".into(),
            sending: None,
            settles: Some(key.into()),
        }
    }

    #[test]
    fn an_intention_stays_open_until_it_is_settled() {
        let mut events = vec![
            TaskEvent::TaskCreated {
                task: "t".into(),
                title: "Task".into(),
                projects: vec!["api".into()],
                groups: vec![],
                description: String::new(),
                success_criteria: vec![],
                ticket_url: None,
                external_content: false,
            },
            TaskEvent::PointAdded {
                text: "Blue".into(),
                review: false,
                replaces: None,
                place: None,
                came_from: None,
                remark: None,
            },
            launch("a"),
        ];
        let read = |events: &[TaskEvent]| TaskState::replay(&envelopes(events.to_vec()));
        let waits = |state: &TaskState| state.record.as_ref().unwrap().points[0].is_waiting();
        let state = read(&events);
        assert_eq!((state.sending.len(), &state.sending[0].run), (1, &None));
        assert!(waits(&state));

        // Given back.
        events.push(settled("a", vec![]));
        let state = read(&events);
        assert!(state.sending.is_empty() && waits(&state));

        // Sent.
        events.push(launch("b"));
        events.push(TaskEvent::ExecutionCreated {
            chat: None,
            execution: "run".into(),
            project: "api".into(),
            orchestration: "dev".into(),
            origin: None,
        });
        assert_eq!(read(&events).sending[0].run, Some("run".into()));
        events.push(settled("b", vec![2]));
        let state = read(&events);
        assert!(state.sending.is_empty() && !waits(&state));
    }

    /// The format did not change: lines without the new fields read, and the new fields say
    /// nothing to a version that skips them.
    #[test]
    fn older_lines_read_and_older_versions_can_read_the_new_ones() {
        let old = r#"{"type":"points_submitted","ids":[2],"execution":"run"}"#;
        let event: TaskEvent = serde_json::from_str(old).unwrap();
        assert_eq!(serde_json::to_string(&event).unwrap(), old);
        let line = serde_json::to_value(launch("a")).unwrap();
        assert_eq!(line["type"], "points_submitted");
        assert_eq!(line["ids"], serde_json::json!([]));
        assert!(line["execution"].is_string());
    }
}
