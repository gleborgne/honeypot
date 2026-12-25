//! The glance of a task (`honeypot_core::projection::TaskGlance`), read from memory only: git is
//! asked in the background (`crate::file_count`).

use honeypot_core::projection::{RunGlance, TaskGlance, TaskRecord};
use honeypot_core::{ExecutionId, TaskId};

use crate::core::Core;

/// `leading`: the run that says where the task stands.
pub fn glance(
    core: &Core,
    id: &TaskId,
    record: &TaskRecord,
    leading: Option<&ExecutionId>,
) -> TaskGlance {
    let runs = record.executions.iter().filter_map(|run| {
        core.read_exec(&run.execution, |state| RunGlance::of(&run.execution, state))
    });
    let runs = runs.collect();
    let files = core.files.of(id);
    // Deleted meanwhile: nothing to tell.
    let Ok(task) = core.task(id) else {
        return TaskGlance::default();
    };
    let mut glance =
        task.read(|state| TaskGlance::of(record, &state.documents, runs, leading, files));
    glance.team_offered = super::team::offered(core, id, record);
    glance
}
