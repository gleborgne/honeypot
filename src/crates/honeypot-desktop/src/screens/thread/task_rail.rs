//! The list of the tasks, folded: the initials of each task in progress, in a ring that fills with
//! its steps. The colour says who waits for the human and who goes in circles; the card beside it
//! says the rest.

use gpui_kit::*;

use super::head_bar;
use super::task_list::{frame, in_rail};
use super::task_ring::{RING, ring};
use crate::app::Shell;
use crate::prefs;
use crate::screens::task_filter;
use crate::screens::task_tip::with_task_tip;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Group, HeadTone, Row, measure};

pub(super) const WIDTH: f32 = 52.;
/// The height of a task: its ring, and the room around it.
const CELL: f32 = RING + 10.;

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
        let open = (selected.as_ref() == Some(&row.task.id)).then(|| head_bar::tone(shell, row));
        list = list.child(with_task_tip(cell(row, circles, open, cx), row, shell, cx));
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

/// The whole width of the rail opens the task; behind the open one it has the colour of its head.
fn cell(
    row: &Row,
    circles: bool,
    open: Option<HeadTone>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let label = match measure(row) {
        Some(measure) => format!("{}, {}", task.title, measure.line()),
        None => task.title.clone(),
    };
    let (back, under_pointer) = match open {
        Some(tone) => {
            let back = c(match tone {
                HeadTone::Yours => theme::HONEY,
                HeadTone::Going => theme::GOING,
                HeadTone::Quiet => theme::TEXT,
            });
            (back, back)
        }
        None => (transparent_black(), c(theme::SURFACE_MUTED)),
    };
    let ink = open.map(|tone| match tone {
        HeadTone::Yours => theme::ON_ACCENT,
        HeadTone::Going => theme::ON_GOING,
        HeadTone::Quiet => theme::BG,
    });
    focusable(
        div()
            .id(SharedString::from(format!("rail-{}", task.id)))
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .w_full()
            .h(px(CELL))
            .bg(back)
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label)
            .hover(move |s| s.bg(under_pointer))
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(ring(row, circles, false, ink, "rail"))
}
