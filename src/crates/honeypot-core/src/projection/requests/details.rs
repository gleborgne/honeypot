use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::RequestStep;
use crate::projection::pulse::{Activity, passed, target_of};
use crate::{EventEnvelope, ExecutionEvent};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    File,
    Read,
    Command,
    Check,
    Message,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub text: String,
    /// A reported result. A file is listed only once its change is confirmed.
    pub passed: Option<bool>,
}

pub fn step_evidence(
    events: &[EventEnvelope<ExecutionEvent>],
    agent: &str,
    step: &RequestStep,
) -> Vec<Evidence> {
    let Some(start) = step.start else {
        return Vec::new();
    };
    let from = events.partition_point(|entry| entry.seq <= start.seq);
    let to = step.end.map_or(events.len(), |mark| {
        events.partition_point(|entry| entry.seq < mark.seq)
    });
    let mut rows = Vec::new();
    let mut calls = BTreeMap::new();
    for entry in events.get(from..to).into_iter().flatten() {
        match &entry.event {
            ExecutionEvent::ToolCall {
                agent: who,
                tool,
                input,
                call_id,
                ..
            } if who == agent => {
                let activity = Activity::of_tool(tool);
                let kind = match activity {
                    Activity::Editing => EvidenceKind::File,
                    Activity::Exploring => EvidenceKind::Read,
                    Activity::Checking => EvidenceKind::Check,
                    _ if Activity::is_command(tool, input) => EvidenceKind::Command,
                    _ => continue,
                };
                if let Some(text) = target_of(input) {
                    if let Some(id) = call_id {
                        calls.insert(id, rows.len());
                    }
                    rows.push(Evidence {
                        kind,
                        text: text.to_owned(),
                        passed: None,
                    });
                }
            }
            ExecutionEvent::ToolResult {
                agent: who,
                call_id,
                is_error,
                output,
                ..
            } if who == agent => {
                if let Some(index) = calls.remove(call_id) {
                    let row = &mut rows[index];
                    row.passed = match (row.kind, is_error) {
                        (EvidenceKind::Check, false) => passed(output),
                        _ => Some(!is_error),
                    };
                }
            }
            ExecutionEvent::AgentMessage {
                agent: who, text, ..
            } if who == agent && !text.trim().is_empty() => {
                rows.push(Evidence {
                    kind: EvidenceKind::Message,
                    text: text.clone(),
                    passed: None,
                });
            }
            _ => {}
        }
    }
    rows.retain(|row| row.kind != EvidenceKind::File || row.passed == Some(true));
    rows
}
