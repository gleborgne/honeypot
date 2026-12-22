//! Recovery at service start: executions whose journal does not end with a final
//! status were cut by a stop of the service. They become `Interrupted` (spec §3);
//! resuming one is an explicit user action.

use honeypot_core::{ExecutionEvent, ExecutionId, ExecutionState, ExecutionStatus, Projection};
use honeypot_store::{EventLog, TaskLayout};

use crate::error::EngineError;

/// Reason journaled with `Interrupted` (developer-facing; the UI shows the status).
pub const INTERRUPTED_REASON: &str = "the service stopped during the execution";

/// Marks every unfinished execution of the task in `folder` as `Interrupted`, except
/// those in `live`. Returns the executions marked.
pub fn mark_interrupted(
    folder: &TaskLayout,
    live: &[ExecutionId],
) -> Result<Vec<ExecutionId>, EngineError> {
    let ids = folder
        .run_ids()
        .map_err(|e| EngineError::io(folder.runs(), e))?;

    let mut marked = Vec::new();
    for id in ids {
        if live.contains(&id) {
            continue;
        }
        let (mut log, existing) = EventLog::<ExecutionEvent>::open(folder.run_events(&id))?;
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
