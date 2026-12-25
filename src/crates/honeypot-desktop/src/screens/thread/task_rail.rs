//! The list of the tasks, folded: the initials of each task in progress. Its border says who
//! waits for the human and who goes in circles; the card beside it says the rest.

use gpui_kit::*;

use super::task_list::{frame, in_rail};
use crate::app::Shell;
use crate::prefs;
use crate::screens::task_filter;
use crate::screens::task_tip::with_task_tip;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, Row, initials};

pub(super) const WIDTH: f32 = 52.;
/// Side of the square of a task.
const SQUARE: f32 = 34.;

pub(super) fn task_rail(shell: &mut Shell, cx: &mut Context<Shell>) -> Div {
    let board = task_filter::beside(shell);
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
        .gap(px(10.))
        // Room for the line around the open one.
        .pt(px(4.))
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
    let scene = task_filter::scene(shell);
    for row in &rows {
        let circles = row.group == Group::Moving && scene.goes_in_circles(&row.task);
        let open = selected.as_ref() == Some(&row.task.id);
        list = list.child(with_task_tip(
            square(row, circles, open, cx),
            row,
            shell,
            cx,
        ));
    }
    // The field is folded with the list: a sign says that words hide some tasks.
    let unfold = |id: &'static str, sign: AppIcon, tip: SharedString, cx: &mut Context<Shell>| {
        icon_button(id, sign, tip, IconBtnKind::Ghost).on_click(cx.listener(|this, _, _, cx| {
            prefs::set_tasks_folded(false);
            this.thread.reveal = true;
            cx.notify();
        }))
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
                .gap(px(6.))
                .pt(px(14.))
                .pb(px(6.))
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

fn square(row: &Row, circles: bool, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let (border, text) = match row.group {
        Group::YourTurn => (theme::ACCENT, theme::TEXT_STRONG_MUTED),
        _ if circles => (theme::DANGER_BORDER, theme::DANGER),
        _ => (theme::BORDER, theme::TEXT_STRONG_MUTED),
    };
    let square = focusable(
        div()
            .id(SharedString::from(format!("rail-{}", task.id)))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(SQUARE))
            .rounded(theme::radius_menu())
            .border_1()
            .border_color(c(border))
            .bg(c(theme::SURFACE))
            .text_size(theme::text_meta())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(text))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(initials(&task.title));
    if open {
        square.shadow(theme::outline(theme::TEXT, 2.))
    } else {
        square
    }
}
