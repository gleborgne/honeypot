//! What a free chat does with the tasks of its project (spec §9): create one, read them, add a
//! point to one. Nothing starts from here: the user launches a task and sends its points.

use honeypot_core::ProjectId;
use honeypot_core::projection::PointView;
use honeypot_engine::tools::ToolError;
use honeypot_engine::{ChatCaller, TaskDraft, notes};
use jiff::Timestamp;
use serde_json::{Value, json};

use super::agent_tasks::{ORIGIN_TOPIC, Reach, described, find, twin};
use super::points;
use super::runs::api_to_tool;
use crate::core::{Core, NewTask};

/// For a caller that lets one creation through at a time.
pub(super) fn create(core: &Core, by: &ChatCaller, draft: TaskDraft) -> Result<Value, ToolError> {
    if draft.title.is_empty() {
        return Err(ToolError::invalid("the title is empty"));
    }
    let other = |project: &String| ProjectId::from(project.trim()) != by.project;
    if draft.project.as_ref().is_some_and(other) {
        return Err(ToolError::invalid(format!(
            "`project` is the project of this chat: {}",
            by.project
        )));
    }
    if let Some(id) = twin(&core.board(), Reach::Project(&by.project), &draft.title) {
        return Err(ToolError::refused(format!(
            "an open task already has this title: {id}. Read it with `read_task`, or add to it \
             with `add_point`"
        )));
    }
    let task = core
        .create_task(NewTask {
            title: draft.title,
            projects: vec![by.project.clone()],
            groups: Vec::new(),
            description: draft.description,
            success_criteria: draft.success_criteria,
            ticket_url: None,
            external_content: false,
        })
        .map_err(api_to_tool)?;
    // The task is there: a note that cannot be written does not undo it.
    let author = format!("chat {} of the project {}", by.chat, by.project);
    let signed = core.task(&task).map_err(api_to_tool).and_then(|runtime| {
        let origin = "This chat created this task.";
        let dir = runtime.folder.notes();
        notes::write(&dir, ORIGIN_TOPIC, &author, Timestamp::now(), origin)
    });
    if let Err(e) = signed {
        tracing::warn!(%task, error = %e, "noting which chat created a task");
    }
    Ok(json!({ "task": task }))
}

pub(super) fn read(core: &Core, by: &ChatCaller, task: &str) -> Result<Value, ToolError> {
    let board = core.board();
    let reach = Reach::Project(&by.project);
    let (id, record) = find(&board, reach, task.trim())?;
    let mut found = described(core, &board, reach, id, record)?;
    let points = points::views(core, record);
    found["points"] = points.iter().map(said).collect();
    Ok(found)
}

/// Waits for the gate of the task: never on a thread that runs async code.
pub(super) fn add_point(
    core: &Core,
    by: &ChatCaller,
    task: &str,
    text: String,
) -> Result<Value, ToolError> {
    let id = {
        let board = core.board();
        let (id, _) = find(&board, Reach::Project(&by.project), task.trim())?;
        id.clone()
    };
    let runtime = core.task(&id).map_err(api_to_tool)?;
    let _gate = runtime.gate.blocking_lock();
    let added = points::settle(core, &id)
        .and_then(|()| points::add_one(core, &id, text, false, None, None))
        .and_then(|point| points::view(core, &id, point))
        .map_err(api_to_tool)?;
    Ok(json!({ "task": id, "point": said(&added) }))
}

fn said(view: &PointView) -> Value {
    json!({
        "number": view.point.number,
        "text": view.point.text,
        "state": view.state,
    })
}
