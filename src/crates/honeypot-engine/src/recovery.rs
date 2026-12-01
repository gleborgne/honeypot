//! Recovery at service start: executions whose journal does not end with a final
//! status were cut by a stop of the service. They become `Interrupted` (spec §3);
//! resuming one is an explicit user action.

use honeypot_core::{
    ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, ProjectId, Projection,
};
use honeypot_store::{DataLayout, EventLog};

use crate::error::EngineError;

/// Reason journaled with `Interrupted` (developer-facing; the UI shows the status).
pub const INTERRUPTED_REASON: &str = "the service stopped during the execution";

/// Marks every unfinished execution of `project` as `Interrupted`, except those in
/// `live`. Returns the executions marked.
pub fn mark_interrupted(
    layout: &DataLayout,
    project: &ProjectId,
    live: &[ExecutionId],
) -> Result<Vec<ExecutionId>, EngineError> {
    let dir = layout.project_dir(project).join("executions");
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(EngineError::io(&dir, e)),
    };
    let mut ids: Vec<ExecutionId> = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| EngineError::io(&dir, e))?;
        if !entry.path().is_dir() {
            continue;
        }
        if let Some(name) = entry.file_name().to_str() {
            ids.push(ExecutionId::from(name));
        }
    }
    ids.sort();

    let mut marked = Vec::new();
    for id in ids {
        if live.contains(&id) {
            continue;
        }
        let path = layout.execution_events(project, &id);
        if !path.is_file() {
            continue;
        }
        let (mut log, existing) = EventLog::<ExecutionEvent>::open(&path)?;
        let state = ExecutionState::replay(&existing);
        if state.is_finished() || state.lifecycle == ExecutionStatus::Interrupted {
            continue;
        }
        log.append(ExecutionEvent::StatusChanged {
            status: ExecutionStatus::Interrupted,
            reason: Some(INTERRUPTED_REASON.to_owned()),
        })?;
        marked.push(id);
    }
    Ok(marked)
}
