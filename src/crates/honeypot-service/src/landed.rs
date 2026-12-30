//! Whether the work of a task is already in the main branch of its repositories.

use std::collections::{BTreeMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use honeypot_core::{ExecutionStatus, TaskId};
use honeypot_git::Repo;

use crate::core::Core;
use crate::file_count::{self, GIT_LIMIT};

/// The human may merge with another tool: how often it is looked at.
const EVERY: Duration = Duration::from_secs(60);

/// The main branch that has all of it. `changed`: the worktrees with changes, and whether they
/// belong to the task alone: on the branch of the human, nothing says what is from the task.
pub(crate) fn branch(changed: &BTreeMap<PathBuf, bool>) -> Option<String> {
    let mut found = None;
    for (folder, own) in changed {
        if !own {
            return None;
        }
        let state = Repo::open(folder).ok()?.within(GIT_LIMIT).work_state();
        let state = state.ok()?;
        let main = state.main.filter(|_| state.to_merge == 0)?;
        if !state.files.is_empty() || state.branch.is_none_or(|branch| branch == main) {
            return None;
        }
        found.get_or_insert(main);
    }
    found
}

/// Looks again at the tasks whose work waits to be read.
pub(crate) async fn follow(core: Arc<Core>) {
    let mut stop = core.subscribe_shutdown();
    loop {
        tokio::select! {
            _ = stop.changed() => return,
            () = tokio::time::sleep(EVERY) => {}
        }
        for task in waiting(&core) {
            let looking = {
                let core = Arc::clone(&core);
                tokio::task::spawn_blocking(move || file_count::look_landed(&core, &task))
            };
            if let Err(e) = looking.await {
                tracing::warn!(error = %e, "looking for merged work");
            }
            if core.is_stopping() {
                return;
            }
        }
    }
}

fn waiting(core: &Core) -> HashSet<TaskId> {
    let board = core.board();
    let open = board.tasks.iter().filter(|(_, record)| !record.is_closed());
    open.filter(|(_, record)| {
        let leading = record.leading_execution(|run| core.exec_status(run));
        leading.is_some_and(|(_, status)| status == ExecutionStatus::WaitingReview)
    })
    .map(|(task, _)| task.clone())
    .collect()
}
