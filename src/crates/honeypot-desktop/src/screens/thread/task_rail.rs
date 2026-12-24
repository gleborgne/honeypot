//! The list of the tasks, folded: one ring of progress per task in progress.

use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::*;

use super::task_list::{frame, in_rail};
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::group_color;
use crate::screens::task_filter;
use crate::screens::task_tip::with_task_tip;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, initials};
use honeypot_view::task_mark::has_progress;

pub(super) const WIDTH: f32 = 60.;

pub(super) fn task_rail(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let board = task_filter::filtered(shell);
    let rows = in_rail(shell, &board);
    let selected = shell.cockpit.selected.clone();
    let mut list = div()
        .id("task-rail")
        .flex()
        .flex_col()
        .items_center()
        .flex_1()
        .min_h_0()
        .w_full()
        .gap(px(2.))
        .pb_4()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.list_scroll);
    if shell.thread.reveal
        && let Some(ix) = rows
            .iter()
            .position(|row| selected.as_ref() == Some(&row.task.id))
    {
        shell.thread.list_scroll.scroll_to_item(ix);
        shell.thread.reveal = false;
    }
    for row in &rows {
        list = list.child(with_task_tip(
            ring(row, selected.as_ref() == Some(&row.task.id), cx),
            row,
            shell,
            cx,
        ));
    }
    // The field is folded with the list: a sign says that words hide some tasks.
    let unfold = |id: &'static str, sign: AppIcon, tip: SharedString, cx: &mut Context<Shell>| {
        square_button(id, sign, vec![tip], SquareKind::Ghost).on_click(cx.listener(
            |this, _, _, cx| {
                prefs::set_tasks_folded(false);
                this.thread.reveal = true;
                cx.notify();
            },
        ))
    };
    let sign = shell.filter.is_on().then(|| {
        let query = shell.filter.query.trim().to_owned();
        let tip = trf("ui.filter.show", &[("query", query)]);
        unfold("tasks-filter", AppIcon::Search, tip, cx).text_color(c(theme::LINK))
    });
    frame(shell, WIDTH, cx)
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .items_center()
                .pt_3()
                .pb_1()
                .child(unfold(
                    "tasks-show",
                    AppIcon::PanelShow,
                    tr("ui.thread.list.show"),
                    cx,
                ))
                .children(sign),
        )
        .child(list)
}

fn ring(row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let name = div()
        .text_size(theme::text_tiny())
        .font_weight(FontWeight::SEMIBOLD)
        .child(initials(&task.title));
    let circle = if has_progress(row) {
        ProgressCircle::new(SharedString::from(format!("ring-{}", task.id)))
            .value(row.done * 100.)
            .color(c(group_color(row.group)))
            .size(px(36.))
            .child(name)
            .into_any_element()
    } else {
        // An empty ring would read as "nothing done": a plain disc says nothing of it.
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(36.))
            .rounded_full()
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(name)
            .into_any_element()
    };
    let waits = (row.group == Group::YourTurn).then(|| {
        div()
            .absolute()
            .top(px(1.))
            .right(px(1.))
            .size(px(12.))
            .rounded_full()
            .border_1()
            .border_color(c(theme::BG))
            .bg(c(theme::ACCENT))
    });
    let place = focusable(
        div()
            .id(SharedString::from(format!("rail-{}", task.id)))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(46.))
            .rounded_full()
            .border_2()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(circle)
    .children(waits);
    if selected {
        place.border_color(c(theme::TEXT))
    } else {
        place
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
    }
}
