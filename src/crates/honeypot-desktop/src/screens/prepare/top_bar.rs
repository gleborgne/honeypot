//! The top of the page: status, launch button, and what keeps the task from starting.

use gpui_kit::*;
use honeypot_core::ExecutionStatus;

use super::launching::{launch, launcher, pick};
use crate::app::{Route, Shell};
use crate::screens::delete_task;
use crate::screens::pickers::{self, Place};
use honeypot_client::board::BoardTask;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// "Saved", "saving…", "starts tomorrow at 9:00": the line at the top of the page.
fn status(shell: &Shell, task: &BoardTask) -> SharedString {
    let st = &shell.prepare;
    if st.starting {
        return tr("ui.prepare.starting");
    }
    if st.saving {
        return tr("ui.description.saving");
    }
    if st.failed {
        return tr("ui.prepare.not_saved");
    }
    match &task.scheduled {
        Some(planned) => trf(
            "ui.prepare.planned",
            &[("when", viewmodel::scheduled_when(planned.at))],
        ),
        None => tr("ui.prepare.saved"),
    }
}

pub(super) fn top_bar(shell: &Shell, task: &BoardTask, cx: &mut Context<Shell>) -> Div {
    let launcher = launcher(shell, task);
    let picker = pickers::launcher_picker(
        shell,
        Place::Prepare,
        &task.projects,
        launcher.as_deref(),
        pick,
        cx,
    );
    let go = tall(button_with_icon(
        "launch-todo",
        AppIcon::Play,
        tr("ui.cockpit.launch"),
        BtnKind::Primary,
    ));
    let go = if task.blocked || shell.prepare.starting {
        disabled(go)
    } else {
        let task = task.clone();
        go.on_click(cx.listener(move |this, _, window, cx| launch(this, &task, window, cx)))
    };
    let (id, title) = (task.id.clone(), task.title.clone());
    div()
        .flex()
        .items_center()
        .gap(px(10.))
        .child(
            square_button(
                "prepare-back",
                AppIcon::Back,
                vec![tr("ui.prepare.back")],
                SquareKind::Outline,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::Board, window, cx))),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(status(shell, task)),
        )
        .child(
            square_button(
                "prepare-delete",
                AppIcon::Trash,
                vec![tr("ui.delete_task.button")],
                SquareKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                delete_task::ask(this, &id, &title, window, cx)
            })),
        )
        .child(picker)
        .child(go)
}

/// "Waits for the end of Export CSV": why the launch button is off.
pub(super) fn blocked(shell: &Shell, task: &BoardTask) -> Option<Div> {
    if !task.blocked {
        return None;
    }
    let names: Vec<String> = task
        .depends_on
        .iter()
        .filter_map(|id| shell.store.board_task(id))
        .filter(|t| t.status != Some(ExecutionStatus::Succeeded) && t.closed_at.is_none())
        .map(|t| t.title.clone())
        .collect();
    Some(note(
        AppIcon::StateWaitingSlot,
        trf("ui.calm.sheet.blocked_by", &[("task", names.join(", "))]),
    ))
}

pub(super) fn note(mark: AppIcon, text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .px_3()
        .py_2()
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .text_size(px(theme::TEXT_SECONDARY))
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(icon(mark, ICON_SMALL))
        .child(div().flex_1().min_w_0().child(text))
}
