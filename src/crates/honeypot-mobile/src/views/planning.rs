//! When a task starts by itself, and what it waits for: the options of the preparation page of the
//! PC.

use honeypot_client::LaunchOptions;
use honeypot_client::board::BoardTask;
use honeypot_core::{ExecutionStatus, TaskId};
use honeypot_i18n::trf;
use honeypot_view::viewmodel::scheduled_when;
use jiff::Timestamp;

use super::new_task::{Shown, plan_launch};
use super::task::can_plan;
use crate::caller::{Pc, is_name};
use crate::dto::{PlanBody, PlanTask, PlanView, WaitsBody};
use crate::refusal::{Answer, Refusal};

/// "Planned start: tomorrow 9:00".
pub(super) fn planned(task: &BoardTask) -> Option<String> {
    let at = task.scheduled.as_ref()?.at;
    Some(trf("ui.prepare.planned", &[("when", scheduled_when(at))]))
}

/// It may still end: waiting for it makes sense.
fn ends_later(task: &BoardTask) -> bool {
    task.closed_at.is_none() && task.status != Some(ExecutionStatus::Succeeded)
}

fn line(task: &BoardTask) -> PlanTask {
    PlanTask {
        id: task.id.to_string(),
        title: task.title.clone(),
        project: task.project_name.clone(),
    }
}

pub(crate) fn view(pc: &Pc<'_>, id: &TaskId) -> Answer<PlanView> {
    let board = pc.board()?;
    let task = board.iter().find(|task| &task.id == id);
    let task = task.ok_or_else(Refusal::not_found)?;
    let waits_for = (task.depends_on.iter())
        .filter_map(|on| board.iter().find(|other| &other.id == on))
        .map(line)
        .collect();
    let mut others: Vec<&BoardTask> = (board.iter())
        .filter(|other| {
            other.id != *id
                && ends_later(other)
                && is_name(other.id.as_str())
                && !task.depends_on.contains(&other.id)
        })
        .collect();
    others.sort_by_key(|other| {
        let elsewhere = other.project() != task.project();
        (elsewhere, std::cmp::Reverse(other.updated_at))
    });
    Ok(PlanView {
        title: task.title.clone(),
        planned: planned(task),
        planned_at: task
            .scheduled
            .as_ref()
            .map(|planned| planned.at.to_string()),
        waits_for,
        others: others.into_iter().map(line).collect(),
    })
}

pub(crate) fn plan(pc: &Pc<'_>, id: &TaskId, body: &PlanBody) -> Answer<()> {
    let at: Timestamp = body.at.parse().map_err(|_| Refusal::bad_request())?;
    if at <= pc.now {
        return Err(Refusal::new(
            axum::http::StatusCode::BAD_REQUEST,
            "past_date",
        ));
    }
    let task = pc.board_task(id)?;
    let status = pc.run(id)?.map(|run| run.status);
    if !can_plan(&task, status) {
        return Err(Refusal::conflict("state_changed"));
    }
    let shown = Shown {
        runner: &body.runner,
        project: body.project.as_deref(),
        revision: body.revision.as_deref(),
        confirmed: body.confirmed,
    };
    let (project, runner) = shown.still(pc, &task)?;
    let options = LaunchOptions::default();
    plan_launch(pc, id, &project, &runner, options, at)
}

/// Nothing is planned any more: what was asked is done.
pub(crate) fn unplan(pc: &Pc<'_>, id: &TaskId) -> Answer<()> {
    Ok(pc.unschedule_task(id)?)
}

pub(crate) fn waits(pc: &Pc<'_>, id: &TaskId, body: &WaitsBody) -> Answer<()> {
    if !is_name(&body.on) {
        return Err(Refusal::bad_request());
    }
    let on = TaskId::from(body.on.as_str());
    let task = pc.board_task(id)?;
    if task.depends_on.contains(&on) == body.wait {
        return Ok(());
    }
    match body.wait {
        true => pc.add_dependency(id, &on)?,
        false => pc.remove_dependency(id, &on)?,
    }
    Ok(())
}
