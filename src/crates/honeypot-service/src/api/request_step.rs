use axum::{
    Json,
    extract::{Path, State},
};
use honeypot_core::projection::requests::{Evidence, step_evidence};

use super::{task_id, tasks::unknown_task, thread::journal_read};
use crate::{
    AppState,
    error::{ApiError, ApiResult},
};

/// Only a real step of an execution of this task can open journal evidence.
pub async fn get(
    State(state): State<AppState>,
    Path((task, execution, agent, seq)): Path<(String, String, String, u64)>,
) -> ApiResult<Json<Vec<Evidence>>> {
    journal_read(move || {
        let task = task_id(task);
        let execution = execution.as_str().into();
        let core = &state.core;
        let board = core.board();
        let record = board.tasks.get(&task).ok_or_else(|| unknown_task(&task))?;
        let missing = || ApiError::not_found("unknown_step", "no such request step");
        let run = record
            .execution(&execution)
            .and_then(|_| core.exec_ref(&execution))
            .ok_or_else(missing)?;
        let step = core
            .read_exec(&execution, |state| {
                state
                    .requests
                    .get(&agent)?
                    .plans
                    .iter()
                    .flat_map(|plan| &plan.steps)
                    .find(|step| step.start.is_some_and(|start| start.seq == seq))
                    .cloned()
            })
            .flatten()
            .ok_or_else(missing)?;
        let events = core.run_events(&run.folder.run_events(&execution))?;
        Ok(Json(step_evidence(&events, &agent, &step)))
    })
    .await
}
