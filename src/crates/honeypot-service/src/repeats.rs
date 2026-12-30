//! The tasks that come back (spec §8): each has its day and hour, and at that time a task is
//! created and launched as if the user had done it.
//!
//! A date whose task before is still open is skipped, and the dates missed while the service was
//! off count for one.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use honeypot_core::repeat::{
    MAX_REPEAT_FAILURES, ProjectRepeats, Repeat, RepeatDraft, RepeatTrouble, RepeatView,
};
use honeypot_core::{KanbanColumn, ProjectId, TaskId};
use honeypot_store::{read_json, write_json};
use jiff::Timestamp;

use crate::api;
use crate::core::{Core, Frame, NewTask, lock};
use crate::error::{ApiError, ApiResult};

const DUE_CHECK: Duration = Duration::from_secs(2);

/// Held to read, change and write the file of a project. Never across an `.await`.
static WRITING: Mutex<()> = Mutex::new(());
/// One start at a time: a click and the clock never make the same task twice.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn file_of(core: &Core, project: &ProjectId) -> PathBuf {
    core.layout.project_dir(project).join("repeats.json")
}

fn read(core: &Core, project: &ProjectId) -> ApiResult<Vec<Repeat>> {
    let found = read_json(&file_of(core, project)).map_err(ApiError::internal)?;
    Ok(found.unwrap_or_default())
}

fn unknown(id: &str) -> ApiError {
    ApiError::not_found("unknown_repeat", format!("no recurring task {id}"))
}

/// Changes the list of a project and tells the screens.
fn change<T>(
    core: &Core,
    project: &ProjectId,
    change: impl FnOnce(&mut Vec<Repeat>) -> ApiResult<T>,
) -> ApiResult<T> {
    let done = {
        let _guard = lock(&WRITING);
        let mut all = read(core, project)?;
        let done = change(&mut all)?;
        write_json(&file_of(core, project), &all).map_err(ApiError::internal)?;
        done
    };
    core.publish(Frame::ProjectSheetChanged {
        project: project.clone(),
    });
    Ok(done)
}

fn change_one<T>(
    core: &Core,
    project: &ProjectId,
    id: &str,
    edit: impl FnOnce(&mut Repeat) -> ApiResult<T>,
) -> ApiResult<T> {
    change(core, project, |all| {
        let one = all.iter_mut().find(|r| r.id == id);
        edit(one.ok_or_else(|| unknown(id))?)
    })
}

/// What the user reads: the next one first, those paused at the end.
pub(crate) fn list(core: &Core, project: &ProjectId) -> ApiResult<ProjectRepeats> {
    let mut all = read(core, project)?;
    all.sort_by_key(|r| (r.paused, r.next));
    let repeats = all
        .into_iter()
        .map(|repeat| RepeatView {
            last: repeat.last_task.as_ref().and_then(|t| column(core, t)),
            repeat,
        })
        .collect();
    Ok(ProjectRepeats {
        repeats,
        resume_on_reset: core.accounts.resume_on_reset(),
    })
}

fn column(core: &Core, task: &TaskId) -> Option<KanbanColumn> {
    core.board().kanban_column(task, |e| core.exec_status(e))
}

/// Refuses at once what could never start.
fn checked(core: &Core, project: &ProjectId, mut draft: RepeatDraft) -> ApiResult<RepeatDraft> {
    draft.title = draft.title.trim().to_owned();
    if draft.title.is_empty() {
        return Err(ApiError::invalid("empty_title", "the title is empty"));
    }
    draft.success_criteria.retain(|c| !c.trim().is_empty());
    api::resolve_launch(core, project, &draft.orchestration)?;
    Ok(draft)
}

fn next_of(core: &Core, draft: &RepeatDraft) -> ApiResult<Timestamp> {
    let next = draft.time.next_after(core.now(), &core.time_zone);
    next.ok_or_else(|| ApiError::invalid("invalid_repeat_time", "no such day or hour"))
}

pub(crate) fn add(core: &Core, project: &ProjectId, draft: RepeatDraft) -> ApiResult<String> {
    let draft = checked(core, project, draft)?;
    let next = next_of(core, &draft)?;
    // As unique as a task.
    let id = TaskId::new().to_string();
    let made = Repeat {
        id: id.clone(),
        draft,
        paused: false,
        next,
        last_task: None,
        last_at: None,
        trouble: None,
        failures: 0,
    };
    change(core, project, |all| {
        all.push(made);
        Ok(())
    })?;
    Ok(id)
}

pub(crate) fn edit(
    core: &Core,
    project: &ProjectId,
    id: &str,
    draft: RepeatDraft,
) -> ApiResult<()> {
    let draft = checked(core, project, draft)?;
    let next = next_of(core, &draft)?;
    change_one(core, project, id, |one| {
        // The date it was at stays when only the words change.
        if one.draft.time != draft.time {
            one.next = next;
        }
        one.draft = draft;
        (one.trouble, one.failures) = (None, 0);
        Ok(())
    })
}

pub(crate) fn remove(core: &Core, project: &ProjectId, id: &str) -> ApiResult<()> {
    change(core, project, |all| {
        let before = all.len();
        all.retain(|r| r.id != id);
        if all.len() == before {
            return Err(unknown(id));
        }
        Ok(())
    })
}

pub(crate) fn pause(core: &Core, project: &ProjectId, id: &str, paused: bool) -> ApiResult<()> {
    change_one(core, project, id, |one| {
        if one.paused && !paused {
            one.next = next_of(core, &one.draft)?;
            (one.trouble, one.failures) = (None, 0);
        }
        one.paused = paused;
        Ok(())
    })
}

/// The task it made before, when it is still to do or at work.
fn still_open(core: &Core, repeat: &Repeat) -> Option<TaskId> {
    let task = repeat.last_task.clone()?;
    let board = core.board();
    if board.tasks.get(&task)?.is_closed() {
        return None;
    }
    let column = board.kanban_column(&task, |e| core.exec_status(e))?;
    let over = matches!(column, KanbanColumn::Done | KanbanColumn::Cancelled);
    (!over).then_some(task)
}

/// A task that was made and could not start: the next try is for it, not for one more.
fn never_started(core: &Core, task: &TaskId) -> bool {
    let board = core.board();
    let fresh = |r: &honeypot_core::projection::TaskRecord| r.executions.is_empty();
    board.tasks.get(task).is_some_and(fresh) && !board.scheduled.contains_key(task)
}

/// Creates the task and launches it, now.
pub(crate) async fn start(core: &Arc<Core>, project: &ProjectId, id: &str) -> ApiResult<TaskId> {
    let _one = STARTING.lock().await;
    let all = read(core, project)?;
    let repeat = all.into_iter().find(|r| r.id == id);
    let repeat = repeat.ok_or_else(|| unknown(id))?;
    let task = match still_open(core, &repeat) {
        Some(task) if never_started(core, &task) => task,
        Some(_) => {
            return Err(ApiError::conflict(
                "repeat_still_open",
                "the task it made before is still open",
            ));
        }
        None => {
            // Before the task exists: a recipe that is gone leaves nothing behind.
            api::resolve_launch(core, project, &repeat.draft.orchestration)?;
            let task = core.create_task(NewTask {
                title: repeat.draft.title.clone(),
                projects: vec![project.clone()],
                groups: Vec::new(),
                description: repeat.draft.description.clone(),
                success_criteria: repeat.draft.success_criteria.clone(),
                ticket_url: None,
                external_content: false,
            })?;
            change_one(core, project, id, |one| {
                one.last_task = Some(task.clone());
                one.last_at = Some(core.now());
                Ok(())
            })?;
            task
        }
    };
    api::launch_repeat(core, project, &task, &repeat.draft.orchestration).await?;
    change_one(core, project, id, |one| {
        (one.trouble, one.failures) = (None, 0);
        Ok(())
    })?;
    Ok(task)
}

/// Starts what is due in a project.
async fn start_due(core: &Arc<Core>, project: &ProjectId) -> ApiResult<()> {
    let now = core.now();
    let due = |r: &Repeat| !r.paused && r.next <= now;
    for repeat in read(core, project)?.into_iter().filter(due) {
        // First the next date: whatever happens then, this one is done with.
        let next = next_of(core, &repeat.draft)?;
        change_one(core, project, &repeat.id, |one| {
            one.next = next;
            Ok(())
        })?;
        let Err(e) = start(core, project, &repeat.id).await else {
            tracing::info!(%project, repeat = repeat.id, "recurring task started");
            continue;
        };
        tracing::info!(%project, repeat = repeat.id, code = e.code, "recurring task not started");
        change_one(core, project, &repeat.id, |one| {
            if e.code == "repeat_still_open" {
                one.trouble = Some(RepeatTrouble::StillOpen);
                return Ok(());
            }
            one.trouble = Some(RepeatTrouble::Refused {
                code: e.code.to_owned(),
                message: e.message.clone(),
            });
            one.failures += 1;
            one.paused = one.failures >= MAX_REPEAT_FAILURES;
            Ok(())
        })?;
    }
    Ok(())
}

/// Starts the recurring tasks at their time until the service stops.
pub(crate) async fn follow(core: Arc<Core>) {
    let mut stop = core.subscribe_shutdown();
    loop {
        for project in core.project_ids() {
            if let Err(e) = start_due(&core, &project).await {
                tracing::warn!(%project, error = %e.message, "recurring tasks");
            }
        }
        tokio::select! {
            _ = tokio::time::sleep(DUE_CHECK) => {}
            _ = stop.wait_for(|stopped| *stopped) => return,
        }
    }
}
