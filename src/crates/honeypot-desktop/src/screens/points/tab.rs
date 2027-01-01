//! The section "Points" in the column of a task: what waits for the human first, what they can
//! give next, what is handled. A point unfolds in its place.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::row::{self, Shape};
use super::{Eyes, band, note_at};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{self as model, ClosedPoints, EmptyPoints, PointGroup, Sight};

/// Under it, the buttons of a row go under its text.
const NARROW: f32 = 560.;
/// As the other sections of the column.
const SIDE: f32 = 18.;

pub fn render(shell: &mut Shell, task: &TaskId, width: f32, cx: &mut Context<Shell>) -> AnyElement {
    let scroll = shell
        .points
        .scrolls
        .entry(task.clone())
        .or_default()
        .clone();
    let Some(eyes) = Eyes::of(shell, task) else {
        return div().into_any_element();
    };
    let shell = &*shell;
    let sight = eyes.sight(shell);
    let list = model::point_list(&sight);
    if let Some(empty) = &list.empty {
        return blank(task, empty, list.add.clone(), cx).into_any_element();
    }
    let shape = Shape {
        narrow: width < NARROW,
    };
    let column = div()
        .flex()
        .flex_col()
        .w_full()
        .px(px(SIDE))
        .pb(px(20.))
        .children((list.groups.iter()).map(|group| self::group(shell, &sight, group, shape, cx)))
        .children((list.closed.as_ref()).map(|c| self::closed(shell, &sight, c, shape, cx)));
    let list = div()
        .id("points")
        .size_full()
        .overflow_y_scroll()
        .track_scroll(&scroll)
        .child(column);
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .child(div().flex_1().min_h_0().child(list))
        .children(band::render(shell, &sight, width, cx))
        .into_any_element()
}

fn add(task: &TaskId, label: String, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = task.clone();
    button_with_icon("add-a-point", AppIcon::Plus, label, BtnKind::Primary).on_click(cx.listener(
        move |shell, _, window, cx| {
            note_at(shell, Some(task.clone()), None, window, cx);
        },
    ))
}

fn blank(
    task: &TaskId,
    empty: &EmptyPoints,
    label: Option<String>,
    cx: &mut Context<Shell>,
) -> Div {
    let words = |text: &str| {
        div()
            .max_w(px(420.))
            .text_center()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(text.to_owned())
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .p(px(SIDE))
        .child(
            div()
                .text_center()
                .text_size(theme::text_lead())
                .font_weight(FontWeight::SEMIBOLD)
                .child(empty.title.clone()),
        )
        .child(words(&empty.what))
        .child(words(&empty.how))
        .children(label.map(|label| div().pt(px(6.)).child(add(task, label, cx))))
}

fn divided(row: Div) -> Div {
    row.border_t_1().border_color(c(theme::BORDER))
}

fn group(
    shell: &Shell,
    sight: &Sight<'_>,
    group: &PointGroup,
    shape: Shape,
    cx: &mut Context<Shell>,
) -> Div {
    let title = div()
        .flex()
        .flex_wrap()
        .items_baseline()
        .gap_2()
        .pt(px(18.))
        .pb(px(6.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(group.title.clone()),
        )
        .child(
            div()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(group.count.to_string()),
        )
        .child(row::meta(group.why.clone()));
    let rows: Vec<_> = (group.rows.iter())
        .map(|row| divided(row::render(shell, sight, row, shape, cx)))
        .collect();
    div().flex().flex_col().child(title).children(rows)
}

/// "5 handled": folded until the human wants them.
fn closed(
    shell: &Shell,
    sight: &Sight<'_>,
    closed: &ClosedPoints,
    shape: Shape,
    cx: &mut Context<Shell>,
) -> Div {
    let task = sight.task.id.clone();
    let open = shell.points.handled.contains(&task);
    let chevron = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let head = focusable(
        div()
            .id("points-handled")
            .flex()
            .items_center()
            .gap_2()
            .py_1()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(closed.title.clone())
            .aria_expanded(open),
    )
    .child(icon(chevron, ICON))
    .child(
        div()
            .font_weight(FontWeight::MEDIUM)
            .child(closed.title.clone()),
    )
    .child(row::meta(closed.detail.clone()))
    .on_click(cx.listener(move |shell, _, _, cx| {
        if !shell.points.handled.remove(&task) {
            shell.points.handled.insert(task.clone());
        }
        cx.notify();
    }));
    let rows = open.then(|| {
        let rows = closed.rows.iter();
        let rows = rows.map(|row| divided(row::render(shell, sight, row, shape, cx)));
        div().flex().flex_col().children(rows.collect::<Vec<_>>())
    });
    let ground = if shape.narrow {
        theme::SURFACE_SOFT
    } else {
        theme::SURFACE
    };
    div()
        .flex()
        .flex_col()
        .mt(px(14.))
        .pt(px(8.))
        .gap(px(6.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(head)
        .child((shell.veils).unfolding("handled-unfold", ground, rows))
}
