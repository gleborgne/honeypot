//! Compatibility with earlier execution journals.

use super::{EventPayload, ExecutionEvent, UpgradeError};

impl EventPayload for ExecutionEvent {
    /// Version 2: "allow always" carries its scope (`allow_always_project` /
    /// `allow_always_agent`) instead of the bare `allow_always` of version 1.
    /// Version 3: the code of the points (`point_marked`).
    /// Version 4: a progress step can carry its result and a plan can be finished or reset.
    /// Version 5: an answer keeps the id of the message that gave it.
    const SCHEMA_VERSION: u32 = 5;

    fn upgrade(from: u32, mut raw: serde_json::Value) -> Result<serde_json::Value, UpgradeError> {
        match from {
            1..=3 => {
                // Version 1 learned "allow always" for the agent that asked (by name).
                if from == 1
                    && raw.get("type").and_then(|t| t.as_str()) == Some("permission_answered")
                    && let Some(decision) = raw.get_mut("decision")
                    && decision.as_str() == Some("allow_always")
                {
                    *decision = serde_json::Value::from("allow_always_agent");
                }
                if raw.get("type").and_then(|t| t.as_str()) == Some("agent_progress")
                    && let Some(progress) = raw.get_mut("progress").and_then(|p| p.as_object_mut())
                {
                    progress
                        .entry("finished")
                        .or_insert(serde_json::Value::Bool(false));
                    if let Some(steps) = progress.get_mut("steps").and_then(|s| s.as_array_mut()) {
                        for step in steps.iter_mut().filter_map(|s| s.as_object_mut()) {
                            step.entry("result").or_insert(serde_json::Value::Null);
                        }
                    }
                }
                Ok(raw)
            }
            4 | Self::SCHEMA_VERSION => Ok(raw),
            _ => Err(UpgradeError::Unsupported {
                found: from,
                current: Self::SCHEMA_VERSION,
            }),
        }
    }
}
