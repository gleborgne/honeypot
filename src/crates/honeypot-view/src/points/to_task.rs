//! Points that become a task of their own.

use honeypot_client::board::BoardTask;
use honeypot_core::projection::PointView;
use honeypot_i18n::{tr, trn};

use super::words::title;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToTaskForm {
    /// "New task with 2 points".
    pub title: String,
    /// "Name of the task", above the field.
    pub name: String,
    /// In the empty field: the name it gets when the human writes none.
    pub placeholder: String,
    /// What moves with them, and that nothing starts.
    pub detail: String,
    pub create: String,
    pub cancel: String,
    /// What to send.
    pub ids: Vec<u64>,
}

/// `None` when none of `ids` can go any more.
pub fn to_task_form(task: &BoardTask, ids: &[u64]) -> Option<ToTaskForm> {
    let go = |p: &&PointView| !p.state.is_closed() && ids.iter().any(|id| p.is(*id));
    let points: Vec<_> = task.points.iter().filter(go).collect();
    let first = points.first()?;
    Some(ToTaskForm {
        title: trn("ui.points.task.title", points.len()),
        name: tr("ui.points.task.name"),
        placeholder: title(&first.text),
        detail: trn("ui.points.task.detail", points.len()),
        create: tr("ui.points.task.create"),
        cancel: tr("ui.points.cancel"),
        ids: points.iter().map(|p| p.id).collect(),
    })
}

/// What `points_to_task` takes: `None` lets the service name the task.
pub fn task_title(written: &str) -> Option<String> {
    let written = written.trim();
    (!written.is_empty()).then(|| written.to_owned())
}

/// What to say once it is made, and the button that opens it. It cannot be undone.
pub fn moved_to_task(count: usize) -> (String, String) {
    (trn("ui.points.task.done", count), tr("ui.points.task.open"))
}
