//! "Delete the task": says first what would be lost (work not merged, files not committed),
//! then removes everything. The work can change between the question and the answer: the
//! service then refuses, and the dialog asks again with the new list.
//!
//! The human stays on the screen they were on. When the open task goes, its neighbour in the list
//! takes its place.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::{Route, Shell};
use crate::screens::{description, thread};
use honeypot_client::ClientError;
use honeypot_client::board::{DeletionPreview, RiskKind, WorkAtRisk};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};

/// Lines of work at risk shown before "and N more".
const RISKS_SHOWN: usize = 8;

pub struct DeleteTaskDialog {
    task: TaskId,
    title: String,
    /// What would go; `None` while the service looks.
    preview: Option<DeletionPreview>,
    /// The list changed since the human read it.
    changed: bool,
    busy: bool,
    minimized: bool,
    error: Option<String>,
    /// Deleted, but this folder could not be removed.
    leftover: Option<String>,
}

/// Opens the dialog and asks the service what the task holds.
pub fn ask(
    shell: &mut Shell,
    task: &TaskId,
    title: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(dialog) = &mut shell.delete_task {
        dialog.minimized = false;
        return cx.notify();
    }
    shell.delete_task = Some(DeleteTaskDialog {
        task: task.clone(),
        title: title.to_owned(),
        preview: None,
        changed: false,
        busy: false,
        minimized: false,
        error: None,
        leftover: None,
    });
    look(shell, window, cx);
    cx.notify();
}

/// The trash of a finished or closed task. It may sit in a row that opens the task.
pub fn delete_icon(task: &TaskId, title: &str, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (id, title) = (task.clone(), title.to_owned());
    icon_button(
        SharedString::from(format!("delete-task-{task}")),
        AppIcon::Trash,
        tr("ui.delete_task.button"),
        IconBtnKind::Danger,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        ask(this, &id, &title, window, cx);
    }))
}

/// The same in the head of the task, where its neighbours have a border.
pub fn delete_square(task: &TaskId, title: &str, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (id, title) = (task.clone(), title.to_owned());
    super::lifecycle::square("delete-task", AppIcon::Trash, tr("ui.delete_task.button"))
        .on_click(cx.listener(move |this, _, window, cx| ask(this, &id, &title, window, cx)))
}

fn look(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.delete_task.as_ref().map(|d| d.task.clone()) else {
        return;
    };
    let asked = task.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.deletion_preview(&asked),
        move |shell, result, _, cx| {
            let Some(dialog) = shell.delete_task.as_mut().filter(|d| d.task == task) else {
                return;
            };
            match result {
                Ok(preview) => dialog.preview = Some(preview),
                Err(error) => dialog.error = Some(error.to_string()),
            }
            cx.notify();
        },
    );
}

fn delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.delete_task.as_mut().filter(|d| !d.busy) else {
        return;
    };
    let Some(token) = dialog.preview.as_ref().map(|p| p.token.clone()) else {
        return;
    };
    dialog.busy = true;
    dialog.minimized = true;
    dialog.error = None;
    let task = dialog.task.clone();
    let sent = task.clone();
    // Read now: the list may lose the task before the answer comes back.
    let next = thread::next_to(shell, &task, window);
    // Its folders can go only when no shell stands in them.
    let stopped = thread::stop_all(shell, &task, cx);
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            stopped();
            client.delete_task(&sent, &token)
        },
        move |shell, result, window, cx| {
            match result {
                Ok(report) => {
                    shell.prepare.forget(&task);
                    if let Some(dialog) = shell.delete_task.as_mut() {
                        dialog.busy = false;
                        dialog.leftover = report.leftover;
                    }
                    if !shell
                        .delete_task
                        .as_ref()
                        .is_some_and(|d| d.leftover.is_some())
                    {
                        shell.delete_task = None;
                    }
                    shell.store.forget_task(&task);
                    shell.store.refresh();
                    leave(shell, &task, next, window, cx);
                }
                Err(ClientError::Api { code, .. }) if code == "deletion_unconfirmed" => {
                    if let Some(dialog) = shell.delete_task.as_mut() {
                        dialog.busy = false;
                        dialog.changed = true;
                        dialog.preview = None;
                    }
                    look(shell, window, cx);
                }
                Err(error) => {
                    if let Some(dialog) = shell.delete_task.as_mut() {
                        dialog.busy = false;
                        dialog.error = Some(error.to_string());
                    }
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// Leaves the page of a deleted task for `next`, else for the first task of the list. Another
/// screen, or the page of another task, stays as it is.
pub(super) fn leave(
    shell: &mut Shell,
    gone: &TaskId,
    next: Option<TaskId>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    // The window of the task closes by itself.
    if shell.cockpit.selected.as_ref() != Some(gone) || shell.only.is_some() {
        return;
    }
    shell.cockpit.selected = None;
    if !matches!(shell.route, Route::Thread | Route::Cockpit) {
        return;
    }
    match next.filter(|task| shell.store.board_task(task).is_some()) {
        Some(task) => shell.open_task(&task, window, cx),
        None => shell.go(Route::Thread, window, cx),
    }
}

pub(super) fn risk(work: &WorkAtRisk) -> Div {
    let place = [("repo", work.repo.clone()), ("target", work.target.clone())];
    let count = work.count.unwrap_or(0);
    let (what, target) = match work.kind {
        RiskKind::UncommittedFiles => (
            trn("ui.delete_task.files", count),
            trf("ui.delete_task.in", &place),
        ),
        RiskKind::UnmergedCommits => (
            trn("ui.delete_task.commits", count),
            trf("ui.delete_task.on", &place),
        ),
        RiskKind::Unreadable => (
            tr("ui.delete_task.unreadable"),
            trf("ui.delete_task.in", &place),
        ),
    };
    div()
        .flex()
        .flex_col()
        .child(div().font_weight(FontWeight::MEDIUM).child(what))
        .child(
            div()
                .font_family(theme::mono())
                .text_size(theme::text_meta())
                .child(target),
        )
}

fn body(dialog: &DeleteTaskDialog) -> Div {
    let mut column = div().flex().flex_col().gap_3();
    if let Some(folder) = &dialog.leftover {
        return column
            .child(tr("ui.delete_task.leftover"))
            .child(mono_block(folder.clone()));
    }
    let Some(preview) = &dialog.preview else {
        // An error is told alone.
        return if dialog.error.is_some() {
            column
        } else {
            column.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(spinner("delete-task-look"))
                    .child(muted(tr("ui.delete_task.looking"))),
            )
        };
    };
    if dialog.changed {
        column = column.child(
            div()
                .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                .child(tr("ui.delete_task.changed")),
        );
    }
    column = column.child(tr("ui.delete_task.body"));
    if !preview.running.is_empty() {
        column = column.child(tr("ui.delete_task.running"));
    }
    if !preview.at_risk.is_empty() {
        let mut lost = div()
            .flex()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(theme::radius_small())
            .bg(c(theme::DANGER_BG))
            .text_color(c(theme::DANGER))
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.delete_task.lost")),
            )
            .children(preview.at_risk.iter().take(RISKS_SHOWN).map(risk));
        let more = preview.at_risk.len().saturating_sub(RISKS_SHOWN);
        if more > 0 {
            lost = lost.child(trn("ui.delete_task.more", more));
        }
        column = column.child(lost);
    }
    if !preview.pull_requests.is_empty() {
        column = column.child(muted(tr("ui.delete_task.pull_requests")));
    }
    column
}

pub fn close(shell: &mut Shell) -> bool {
    let Some(dialog) = shell.delete_task.as_mut().filter(|d| !d.minimized) else {
        return false;
    };
    if dialog.busy {
        dialog.minimized = true;
    } else {
        shell.delete_task = None;
    }
    true
}

pub fn status(shell: &Shell, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let dialog = shell.delete_task.as_ref().filter(|d| d.minimized)?;
    let label = tr(if dialog.busy {
        "ui.group_actions.deleting"
    } else {
        "ui.group_actions.review"
    });
    Some(focusable(
        div()
            .id("delete-status")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_2()
            .h(px(24.))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .children(dialog.busy.then(|| spinner("delete-running")))
            .child(label)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(dialog) = &mut this.delete_task {
                    dialog.minimized = false;
                }
                cx.notify();
            })),
    ))
}

pub fn render(shell: &Shell, cx: &mut Context<Shell>) -> AnyElement {
    let Some(dialog) = shell.delete_task.as_ref().filter(|d| !d.minimized) else {
        return div().into_any_element();
    };
    let done = dialog.leftover.is_some();
    let hide = |this: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        close(this);
        cx.notify();
    };
    let close = dialog_close("delete-task-x", true).on_click(cx.listener(hide));
    let key = if done {
        "ui.delete_task.done"
    } else {
        "ui.delete_task.title"
    };
    let mut panel = modal_panel(500.)
        .child(dialog_title(
            trf(key, &[("title", dialog.title.clone())]),
            close,
        ))
        .child(body(dialog))
        .children(
            (!done
                && !dialog.busy
                && dialog
                    .preview
                    .as_ref()
                    .is_some_and(|p| p.needs_confirmation))
            .then(|| super::group_actions::investigate(&dialog.task, dialog.preview.as_ref(), cx)),
        )
        .children(
            (!done && thread::runs_in(shell, &dialog.task, cx))
                .then(|| div().child(tr("ui.terminal.with_task"))),
        )
        .children(dialog.error.clone().map(|error| {
            div()
                .text_color(c(theme::DANGER))
                .text_size(theme::text_secondary())
                .child(error)
        }));
    let cancel = button(
        "delete-task-cancel",
        if dialog.busy {
            tr("ui.group_actions.hide")
        } else if done {
            tr("ui.common.close")
        } else {
            tr("ui.common.cancel")
        },
        BtnKind::Secondary,
    );
    let cancel = cancel.on_click(cx.listener(hide));
    let mut buttons = div().flex().justify_end().gap_2().child(cancel);
    if !done {
        let go = button_with_icon(
            "delete-task-go",
            AppIcon::Trash,
            tr("ui.delete_task.confirm"),
            BtnKind::Danger,
        );
        buttons = buttons.child(if dialog.busy || dialog.preview.is_none() {
            disabled(go)
        } else {
            go.on_click(cx.listener(|this, _, window, cx| delete(this, window, cx)))
        });
    }
    panel = panel.child(buttons);
    modal("delete-task", panel)
}
