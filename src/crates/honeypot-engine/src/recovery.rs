//! Recovery at service start: executions whose journal does not end with a final
//! status were cut by a stop of the service. They become `Interrupted` (spec §3);
//! resuming one is an explicit user action. In a finished one, an agent the human wrote to
//! may have been at work: it failed, and the execution stays as it is.

use honeypot_core::{AgentRunStatus, ExecutionEvent, ExecutionId, ExecutionStatus};
use honeypot_store::TaskLayout;

use crate::error::EngineError;
use crate::journal::Writer;
use crate::sync::lock;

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
        let writer = Writer::of(&folder.run_events(&id))?;
        let mut log = lock(&writer);
        let state = &log.state;
        if state.is_finished() || state.lifecycle == ExecutionStatus::Interrupted {
            let cut: Vec<ExecutionEvent> = (state.agents.iter())
                .filter(|(_, a)| a.status.is_live())
                .map(|(agent, track)| ExecutionEvent::AgentStatusChanged {
                    step: track.step.clone(),
                    agent: agent.clone(),
                    status: AgentRunStatus::Failed,
                })
                .collect();
            for event in cut {
                log.append(event)?;
            }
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
