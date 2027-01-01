//! Writes in the journal of a task that its work was merged, or proposed as a pull request:
//! nobody has to say it in a report, nor to remember it.

use std::path::PathBuf;
use std::sync::Mutex;

use honeypot_core::{Delivery, TaskEvent, TaskId, WorkDelivered};
use honeypot_git::Repo;

use crate::core::{Core, lock};
use crate::file_count::GIT_LIMIT;

/// Held from the check to the writing: the same merge is seen by two roads.
static WRITING: Mutex<()> = Mutex::new(());

/// Writes it once. The work itself is done: a journal that refuses is only logged.
pub(crate) fn write(core: &Core, task: &TaskId, work: WorkDelivered) {
    let _one = lock(&WRITING);
    let board = core.board();
    if (board.tasks.get(task)).is_none_or(|record| record.is_delivered(&work)) {
        return;
    }
    if let Err(e) = core.append_task(task, TaskEvent::WorkDelivered(work)) {
        tracing::warn!(%task, error = %e.message, "writing that the work was delivered");
    }
}

/// The work of these folders has just reached `main`, by an agent or by the human with another
/// tool.
pub(crate) fn seen(core: &Core, task: &TaskId, folders: &[PathBuf], main: &str) {
    let places = crate::api::places_of_task(core, task).unwrap_or_default();
    for folder in folders {
        let Some(place) = places.iter().find(|place| place.holds(folder)) else {
            continue;
        };
        let Ok(repo) = Repo::open(folder).map(|repo| repo.within(GIT_LIMIT)) else {
            continue;
        };
        if let (Ok(Some(branch)), Ok(Some(commit))) = (repo.current_branch(), repo.head()) {
            let how = Delivery::Merged {
                into: main.to_owned(),
                commit,
            };
            let place = place.name.clone();
            write(
                core,
                task,
                WorkDelivered {
                    place,
                    branch,
                    how,
                    by: None,
                },
            );
        }
    }
}
