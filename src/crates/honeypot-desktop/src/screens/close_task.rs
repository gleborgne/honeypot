//! "Close the task" (spec §8): a button on a finished task of the Tasks screen, a confirmation
//! dialog that says what will be removed, then the service's report (what was freed, what was
//! kept and why). Closed tasks are listed under the task list, where they can be reopened.
//!
//! The service does the work and decides what is safe to delete: the UI only asks and shows.

use gpui_kit::*;
use honeypot_core::{ExecutionStatus, ProjectId, TaskId};

use crate::app::Shell;
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf};
use crate::theme::{self, c};

/// The dialog: a confirmation, then the report once the service answered.
pub struct CloseTaskDialog {
    pub project: ProjectId,
    pub task: TaskId,
    pub title: String,
    /// The request is on its way.
    pub busy: bool,
    /// What the service freed and kept; `None` while confirming.
    pub report: Option<Vec<ReleasedLine>>,
    /// Why the service refused the close; shown in the dialog.
    pub error: Option<String>,
}

/// The "Closed" section under the task list.
#[derive(Debug, Default)]
pub struct ClosedTasksState {
    pub open: bool,
}

/// A task can be closed once its latest execution is over (only one runs at a time).
pub fn can_close(status: Option<ExecutionStatus>) -> bool {
    status.is_some_and(api::is_final)
}

/// The "Close the task" button of a finished task's header; `None` while it runs.
pub fn close_button(
    card: &TaskCard,
    status: ExecutionStatus,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    if !can_close(Some(status)) {
        return None;
    }
    let (project, task, title) = (card.project.clone(), card.id.clone(), card.title.clone());
    Some(
        icon_button(
            "close-task",
            AppIcon::Archive,
            tr("ui.close_task.button"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, _, cx| {
            this.close_task = Some(CloseTaskDialog {
                project: project.clone(),
                task: task.clone(),
                title: title.clone(),
                busy: false,
                report: None,
                error: None,
            });
            cx.notify();
        })),
    )
}

fn close(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.close_task.as_mut() else {
        return;
    };
    if dialog.busy {
        return;
    }
    dialog.busy = true;
    dialog.error = None;
    let (project, task) = (dialog.project.clone(), dialog.task.clone());
    // The result is handled here: a refused close (an execution started meanwhile) closes the
    // dialog and shows the service's message in the banner.
    shell.call(
        window,
        cx,
        move |client| Ok(client.close_task(&project, &task)),
        |shell, result, _, cx| {
            shell.store.refresh();
            match result {
                Ok(report) => {
                    if let Some(dialog) = shell.close_task.as_mut() {
                        dialog.busy = false;
                        dialog.report = Some(report);
                    }
                }
                Err(ClientError::Loading) => shell.close_task = None,
                Err(error) => {
                    // The refusal stays in the dialog: the banner is cleared by the reload.
                    if let Some(dialog) = shell.close_task.as_mut() {
                        dialog.busy = false;
                        dialog.error = Some(error.to_string());
                    }
                }
            }
            cx.notify();
        },
    );
}

fn reopen(
    shell: &mut Shell,
    project: ProjectId,
    task: TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.call(
        window,
        cx,
        move |client| client.reopen_task(&project, &task),
        |shell, (), _, cx| {
            shell.store.refresh();
            shell.closed_tasks.open = true;
            cx.notify();
        },
    );
}

/// The "Closed · n" section under the task list: folded by default, each closed task with a
/// "Reopen" button.
pub fn closed_section(shell: &mut Shell, cx: &mut Context<Shell>) -> AnyElement {
    let open = shell.closed_tasks.open;
    let filter = shell.project.clone();
    let closed: Vec<ClosedTask> = shell
        .store
        .client
        .closed_tasks()
        .unwrap_or_default()
        .into_iter()
        .filter(|t| filter.as_ref().is_none_or(|p| p == &t.project))
        .collect();
    let arrow = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let mut section = div().mt_3().flex().flex_col().gap_1().child(
        div()
            .id("closed-tasks-toggle")
            .cursor_pointer()
            .on_click(cx.listener(|this, _, _, cx| {
                this.closed_tasks.open = !this.closed_tasks.open;
                cx.notify();
            }))
            .child(section_label_icon(
                arrow,
                format!("{} · {}", tr("ui.close_task.closed_group"), closed.len()),
            )),
    );
    if !open {
        return section.into_any_element();
    }
    if closed.is_empty() {
        return section
            .child(muted(tr("ui.close_task.none_closed")))
            .into_any_element();
    }
    for task in closed {
        let (project, id) = (task.project.clone(), task.id.clone());
        section = section.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_2()
                .py(px(5.))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(px(theme::TEXT_SECONDARY))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(task.title.clone()),
                        )
                        .child(
                            div()
                                .text_size(px(theme::TEXT_META))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(task.project.to_string()),
                        ),
                )
                .child(
                    icon_button(
                        format!("reopen-{}", task.id),
                        AppIcon::Reopen,
                        tr("ui.icons.reopen"),
                        IconBtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        reopen(this, project.clone(), id.clone(), window, cx)
                    })),
                ),
        );
    }
    section.into_any_element()
}

fn report_line(line: &ReleasedLine) -> Div {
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
        .text_size(px(theme::TEXT_SECONDARY))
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
            panel = panel
                .child(div().child(tr("ui.close_task.explain")))
                .child(div().child(tr("ui.close_task.keeps")));
            if let Some(error) = &dialog.error {
                panel = panel.child(
                    div()
                        .px_3()
                        .py_2()
                        .rounded_md()
                        .bg(c(theme::DANGER_BG))
                        .text_color(c(theme::DANGER))
                        .child(error.clone()),
                );
            }
            let confirm = button_with_icon(
                "close-task-go",
                AppIcon::Archive,
                tr("ui.close_task.confirm"),
                BtnKind::Danger,
            );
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
