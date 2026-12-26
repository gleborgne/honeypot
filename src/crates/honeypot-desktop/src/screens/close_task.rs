//! "Close the task" (spec §8): a button on a finished task of the Tasks screen, a confirmation
//! dialog that says what will be removed, then the service's report (what was freed, what was
//! kept and why). Closed tasks have their own group on the Board and in the task list, where they
//! can be reopened or deleted.
//!
//! The service does the work and decides what is safe to delete: the UI only asks and shows.

use gpui_kit::*;
use honeypot_core::{ExecutionStatus, ProjectId, RequestId, TaskId};

use crate::app::Shell;
use crate::screens::code_changed::{self, Resend};
use crate::screens::decisions::sending;
use crate::screens::review;
use crate::screens::thread;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::review::is_approved;

/// The dialog: a confirmation, then the report once the service answered.
pub struct CloseTaskDialog {
    pub project: ProjectId,
    pub task: TaskId,
    pub title: String,
    /// The last review of the task, approved on the way: the human did not open it.
    pub approve: Option<RequestId>,
    /// The code of that review, once the human saw what was changed by hand.
    pub seen: Option<String>,
    /// The request is on its way.
    pub busy: bool,
    /// What the service freed and kept; `None` while confirming.
    pub report: Option<Vec<ReleasedLine>>,
    /// Why the service refused the close; shown in the dialog.
    pub error: Option<String>,
}

/// A task can be closed once its latest execution is over (only one runs at a time).
pub fn can_close(status: Option<ExecutionStatus>) -> bool {
    status.is_some_and(api::is_final)
}

/// The "Close the task" button of a finished task's header; `None` while it runs. `square`: with
/// a border, as its neighbours.
pub fn close_button(
    card: &TaskCard,
    status: ExecutionStatus,
    square: bool,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if !can_close(Some(status)) {
        return None;
    }
    let (id, sign, label) = ("close-task", AppIcon::Archive, tr("ui.close_task.button"));
    let button = if square {
        super::lifecycle::square(id, sign, label, BtnKind::Secondary)
    } else {
        icon_button(id, sign, label, IconBtnKind::Ghost)
    };
    let (project, task, title) = (card.project.clone(), card.id.clone(), card.title.clone());
    Some(button.on_click(cx.listener(move |this, _, _, cx| {
        ask(this, &project, &task, &title);
        cx.notify();
    })))
}

/// Opens the confirmation.
pub fn ask(shell: &mut Shell, project: &ProjectId, task: &TaskId, title: &str) {
    shell.close_task = Some(CloseTaskDialog {
        project: project.clone(),
        task: task.clone(),
        title: title.to_owned(),
        approve: None,
        seen: None,
        busy: false,
        report: None,
        error: None,
    });
}

/// Opens the confirmation for a task whose last review is approved without being opened.
pub fn ask_approved(shell: &mut Shell, review: &Decision) {
    ask(shell, &review.project, &review.task, &review.task_title);
    if let Some(dialog) = shell.close_task.as_mut() {
        dialog.approve = Some(review.id.clone());
    }
}

/// The task was closed from its review: what was freed and what was kept.
pub fn done(shell: &mut Shell, task: &TaskId, freed: Vec<ReleasedLine>) {
    let Some(known) = shell.store.board_task(task) else {
        return;
    };
    let (project, title) = (project_of(known), known.title.clone());
    ask(shell, &project, task, &title);
    if let Some(dialog) = shell.close_task.as_mut() {
        dialog.report = Some(freed);
    }
}

/// Approves and closes, now that the human saw the code.
pub fn close_seen(
    shell: &mut Shell,
    seen: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(dialog) = shell.close_task.as_mut() {
        dialog.seen = seen;
        close(shell, window, cx);
    }
}

fn close(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.close_task.as_mut() else {
        return;
    };
    if dialog.busy {
        return;
    }
    let approve = dialog.approve.clone();
    if let Some(review) = &approve
        && !sending::start(shell, review.as_str(), tr("ui.review.quick.approve_close"))
    {
        return;
    }
    let Some(dialog) = shell.close_task.as_mut() else {
        return;
    };
    dialog.busy = true;
    dialog.error = None;
    let (project, task) = (dialog.project.clone(), dialog.task.clone());
    let seen = dialog.seen.clone();
    let answered = approve.clone();
    // Its folders can go only when no shell stands in them.
    let stopped = thread::stop_all(shell, &task, cx);
    // The result is handled here: a refused close (an execution started meanwhile) closes the
    // dialog and shows the service's message in the banner.
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| {
            stopped();
            Ok(match &approve {
                Some(review) => client.approve_and_close(&task, review, seen),
                None => client.close_task(&project, &task),
            })
        },
        move |shell, result, window, cx| {
            // The review is approved, its run was still ending: only closing is left to do again.
            let approved = result.as_ref().is_err_and(is_approved);
            if approved && let Some(dialog) = shell.close_task.as_mut() {
                dialog.approve = None;
            }
            if let Some(review) = &answered {
                let error = result.as_ref().err().filter(|_| !approved);
                sending::finish(shell, review.as_str(), error, window, cx);
            }
            shell.store.refresh();
            match result {
                Ok(report) => {
                    if let Some(dialog) = shell.close_task.as_mut() {
                        dialog.busy = false;
                        dialog.report = Some(report);
                    }
                }
                Err(ClientError::Loading) => shell.close_task = None,
                // What becomes of the open points is chosen in the review.
                Err(error)
                    if sending::opens_points(&error)
                        && (answered.as_ref()).is_some_and(|id| {
                            review::choose(shell, id.as_str(), true, window, cx)
                        }) =>
                {
                    shell.close_task = None;
                }
                Err(error) => {
                    // The refusal stays in the dialog: the banner is cleared by the reload.
                    if let Some(dialog) = shell.close_task.as_mut() {
                        dialog.busy = false;
                        dialog.error = Some(error.to_string());
                    }
                    if let Some(review) = answered.as_ref().filter(|_| !approved) {
                        let words = tr("ui.review.quick.approve_close");
                        let (id, resend) = (review.as_str(), Resend::CloseTask);
                        code_changed::ask(shell, id, &error, resend, words, window, cx);
                    }
                }
            }
            cx.notify();
        },
    );
}

/// "Reopen" on the row of a closed task, which opens the task.
pub fn reopen_icon(task: &BoardTask, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (project, id) = (project_of(task), task.id.clone());
    icon_button(
        SharedString::from(format!("reopen-task-{id}")),
        AppIcon::Reopen,
        tr("ui.icons.reopen"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        reopen(this, project.clone(), id.clone(), window, cx);
    }))
}

pub fn project_of(task: &BoardTask) -> ProjectId {
    task.project()
        .cloned()
        .unwrap_or_else(|| api::NO_PROJECT.into())
}

pub fn reopen(
    shell: &mut Shell,
    project: ProjectId,
    task: TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.reopen_task(&project, &task),
        |shell, (), _, cx| {
            shell.store.refresh();
            cx.notify();
        },
    );
}

pub(super) fn report_line(line: &ReleasedLine) -> Div {
    let kind = tr(&format!("ui.close_task.kind.{}", line.kind));
    let (text, color, mark) = match line.outcome {
        ReleaseOutcome::Freed => (
            trf(
                "ui.close_task.freed",
                &[("kind", kind.to_string()), ("target", line.target.clone())],
            ),
            theme::SUCCESS_TEXT,
            AppIcon::CircleCheck,
        ),
        ReleaseOutcome::Kept => (
            trf(
                "ui.close_task.kept",
                &[
                    ("kind", kind.to_string()),
                    ("target", line.target.clone()),
                    (
                        "reason",
                        tr(&format!(
                            "ui.close_task.reason.{}",
                            line.reason.as_deref().unwrap_or("unmerged")
                        ))
                        .to_string(),
                    ),
                ],
            ),
            theme::ACCENT_TEXT_ON_SOFT,
            AppIcon::Kept,
        ),
        ReleaseOutcome::Failed => (
            trf(
                "ui.close_task.failed",
                &[
                    ("kind", kind.to_string()),
                    ("target", line.target.clone()),
                    ("error", line.error.clone().unwrap_or_default()),
                ],
            ),
            theme::DANGER,
            AppIcon::CircleX,
        ),
    };
    div()
        .flex()
        .gap_2()
        .text_size(theme::text_secondary())
        .text_color(c(color))
        .child(div().flex_none().pt(px(2.)).child(icon(mark, ICON_SMALL)))
        .child(div().flex_1().min_w_0().child(text))
}

/// The dialog, over the screen.
pub fn render(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.close_task.as_ref() else {
        return div().into_any_element();
    };
    let title_key = if dialog.report.is_some() {
        "ui.close_task.title_done"
    } else if dialog.approve.is_some() {
        "ui.close_task.title_approve"
    } else {
        "ui.close_task.title"
    };
    let mut panel = modal_panel(560.).child(dialog_title(
        trf(title_key, &[("task", dialog.title.clone())]),
        if dialog.busy {
            dialog_close("close-task-x", false)
        } else {
            dialog_close("close-task-x", true).on_click(cx.listener(|this, _, _, cx| {
                this.close_task = None;
                cx.notify();
            }))
        },
    ));
    let actions = div().flex().justify_end().gap_2();
    let actions = match &dialog.report {
        None => {
            let approve = dialog.approve.is_some();
            panel = panel
                .children(approve.then(|| div().child(tr("ui.close_task.explain_approve"))))
                .child(div().child(tr("ui.close_task.explain")))
                .child(div().child(tr("ui.close_task.keeps")))
                .children(
                    thread::runs_in(shell, &dialog.task, cx)
                        .then(|| div().child(tr("ui.terminal.with_task"))),
                );
            if let Some(error) = &dialog.error {
                panel = panel.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded(theme::radius_tiny())
                        .bg(c(theme::DANGER_BG))
                        .text_color(c(theme::DANGER))
                        .child(error.clone()),
                );
            }
            let (name, label, kind) = if approve {
                let label = tr("ui.review.quick.approve_close");
                (AppIcon::Check, label, BtnKind::Primary)
            } else {
                let label = tr("ui.close_task.confirm");
                (AppIcon::Archive, label, BtnKind::Danger)
            };
            let confirm = button_with_icon("close-task-go", name, label, kind);
            let confirm = if dialog.busy {
                disabled(confirm)
            } else {
                confirm.on_click(cx.listener(|this, _, window, cx| close(this, window, cx)))
            };
            actions
                .child(
                    button(
                        "close-task-cancel",
                        tr("ui.close_task.cancel"),
                        BtnKind::Secondary,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.close_task = None;
                        cx.notify();
                    })),
                )
                .child(confirm)
        }
        Some(report) => {
            let mut lines = div().flex().flex_col().gap_1();
            if report.is_empty() {
                lines = lines.child(muted(tr("ui.close_task.nothing")));
            }
            for line in report {
                lines = lines.child(report_line(line));
            }
            panel = panel.child(muted(tr("ui.close_task.done"))).child(lines);
            actions.child(
                button("close-task-ok", tr("ui.close_task.ok"), BtnKind::Primary).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.close_task = None;
                        cx.notify();
                    }),
                ),
            )
        }
    };
    let panel = panel.child(actions);
    modal("close-task-scrim", panel)
}

#[cfg(test)]
mod tests {
    use super::{ExecutionStatus, can_close};

    #[test]
    fn only_finished_tasks_close() {
        assert!(!can_close(None));
        assert!(!can_close(Some(ExecutionStatus::Running)));
        assert!(!can_close(Some(ExecutionStatus::WaitingReview)));
        for status in [
            ExecutionStatus::Succeeded,
            ExecutionStatus::Failed,
            ExecutionStatus::Cancelled,
            ExecutionStatus::Interrupted,
        ] {
            assert!(can_close(Some(status)));
        }
    }
}
