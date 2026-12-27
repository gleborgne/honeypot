//! The same fields in a window over the Projects view: a task is changed without leaving the
//! tree. Saved as it is typed, like on its page.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use honeypot_core::TaskId;

use super::autosave::sync;
use super::launching::receive;
use super::{block, criteria, files_block, links_block, text_box};
use crate::app::Shell;
use crate::dictation;
use crate::screens::description;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// Opens the window on `task`.
pub fn open(shell: &mut Shell, task: TaskId, cx: &mut Context<Shell>) {
    shell.prepare.dialog = Some(task);
    cx.notify();
}

/// Closes the window; what was just typed is still saved. `false`: it was not open.
pub fn close(shell: &mut Shell) -> bool {
    shell.prepare.dialog.take().is_some()
}

pub fn render(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Option<AnyElement> {
    let id = shell.prepare.dialog.clone()?;
    let task = shell.store.board_task(&id).cloned();
    let Some(task) = task.filter(|task| task.closed_at.is_none()) else {
        // Closed or deleted elsewhere meanwhile.
        shell.prepare.dialog = None;
        return None;
    };
    sync(shell, &task, window, cx);
    shell.prepare.writing = true;
    let shell: &Shell = shell;
    let st = &shell.prepare;
    let state = if st.saving {
        muted(tr("ui.description.saving"))
    } else if st.failed {
        muted(tr("ui.prepare.not_saved")).text_color(c(theme::DANGER))
    } else {
        muted(tr("ui.edit_task.saved"))
    };
    let name = Input::new(&st.title).aria_label(tr("ui.prepare.title"));
    let name = dictation::beside(&st.title, name, cx);
    let fields = div()
        .id("edit-task-fields")
        .flex()
        .flex_col()
        .gap(px(22.))
        .min_h_0()
        // Room for the outline of the field in focus, which the scroll area would cut.
        .p(px(4.))
        .m(px(-4.))
        .overflow_y_scroll()
        .child(block("ui.prepare.title", name).flex_none())
        .child(block("ui.prepare.what", text_box(shell, &task, window, cx)).flex_none())
        .children(files_block(shell, &task, cx).map(Styled::flex_none))
        .child(links_block(shell, &task, cx).flex_none())
        .child(block("ui.prepare.criteria", criteria(shell, cx)).flex_none());
    let page = button(
        "edit-task-page",
        tr("ui.board.act.open"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        close(this);
        this.open_task(&id, window, cx);
    }));
    let shut = |this: &mut Shell, _: &ClickEvent, _: &mut Window, cx: &mut Context<Shell>| {
        close(this);
        cx.notify();
    };
    let panel = modal_panel(720.)
        .max_h(relative(0.92))
        .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
            description::take_drop(this, paths, receive, window, cx)
        }))
        .child(dialog_title(
            tr("ui.edit_task.dialog"),
            dialog_close("edit-task-x", true).on_click(cx.listener(shut)),
        ))
        .child(fields)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().child(state))
                .child(page)
                .child(
                    button("edit-task-done", tr("ui.edit_task.done"), BtnKind::Primary)
                        .on_click(cx.listener(shut)),
                ),
        );
    Some(modal("edit-task-scrim", panel))
}
