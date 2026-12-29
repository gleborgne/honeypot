//! Deleting a file of a task: the question and the call.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::TaskId;

use super::DeleteFile;
use super::editing::{saved_text, spawn_on};
use crate::app::Shell;
use crate::screens::prepare;
use honeypot_client::description as model;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

fn delete(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(dialog) = shell.description.confirm_delete.as_mut() else {
        return;
    };
    if dialog.busy {
        return;
    }
    dialog.busy = true;
    let (project, task, file) = (
        dialog.project.clone(),
        dialog.task.clone(),
        dialog.file.clone(),
    );
    spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        {
            let (project, task, file) = (project.clone(), task.clone(), file.clone());
            move |client| client.delete_task_attachment(&project, &task, &file)
        },
        move |shell, result, window, cx| {
            match result {
                Ok(()) => {
                    shell.description.confirm_delete = None;
                    // A text that saves on its own would keep a link to nothing.
                    if let Some(text) = prepare::written(shell, &task) {
                        text.rewrite(|t| model::remove_link_lines(t, &file), window, cx);
                    }
                    shell
                        .description
                        .local
                        .remove(&(task.clone(), file.clone()));
                    shell
                        .store
                        .thumbs
                        .forget(&AttachmentSource::Task(project, task), &file);
                }
                Err(error) => {
                    shell.description.confirm_delete = None;
                    shell.store.error = Some(error.into());
                }
            }
            cx.notify();
        },
    );
}

/// Esc closes the delete confirmation (unless it works). `false`: it was not open.
pub fn close_dialog(shell: &mut Shell) -> bool {
    let dialog = &mut shell.description.confirm_delete;
    let open = dialog.is_some();
    dialog.take_if(|d| !d.busy);
    open
}

/// Asks before deleting a file of the task; says so when its text shows the file.
pub fn ask_delete(shell: &mut Shell, task: &TaskId, file: &str, cx: &mut Context<Shell>) {
    let Some(project) = shell
        .store
        .board_task(task)
        .map(crate::screens::close_task::project_of)
    else {
        return;
    };
    let st = &shell.description;
    let text = if st.editing && st.task.as_ref() == Some(task) {
        st.editor.value(cx)
    } else if let Some(text) = prepare::written(shell, task) {
        text.value(cx)
    } else {
        saved_text(shell, task).unwrap_or_default()
    };
    shell.description.confirm_delete = Some(DeleteFile {
        project,
        task: task.clone(),
        referenced: model::is_referenced(&text, file),
        file: file.to_owned(),
        busy: false,
    });
    cx.notify();
}

/// "Delete this image?" over the window.
pub fn delete_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let dialog = shell.description.confirm_delete.as_ref()?;
    let busy = dialog.busy;
    let close = if busy {
        dialog_close("description-delete-x", false)
    } else {
        dialog_close("description-delete-x", true).on_click(cx.listener(|this, _, _, cx| {
            this.description.confirm_delete = None;
            cx.notify();
        }))
    };
    let mut panel = modal_panel(460.)
        .child(dialog_title(
            trf(
                "ui.description.delete_title",
                &[("file", dialog.file.clone())],
            ),
            close,
        ))
        .child(div().child(tr("ui.description.delete_body")));
    if dialog.referenced {
        panel = panel.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(theme::radius_small())
                .bg(c(theme::SURFACE_MUTED))
                .text_size(theme::text_secondary())
                .child(icon(AppIcon::Info, ICON))
                .child(div().flex_1().child(tr("ui.description.delete_referenced"))),
        );
    }
    let confirm = button_with_icon(
        "description-delete-go",
        AppIcon::Trash,
        tr("ui.description.delete_confirm"),
        BtnKind::Danger,
    );
    let confirm = if busy {
        disabled(confirm)
    } else {
        confirm.on_click(cx.listener(|this, _, window, cx| delete(this, window, cx)))
    };
    panel = panel.child(
        div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(
                    "description-delete-cancel",
                    tr("ui.description.cancel"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.description.confirm_delete = None;
                    cx.notify();
                })),
            )
            .child(confirm),
    );
    Some(modal("description-delete", panel))
}
