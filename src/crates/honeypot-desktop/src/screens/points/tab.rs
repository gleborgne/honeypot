//! The tab "Points" of a task: what waits for the human first, what they can give next, what is
//! handled. On a large screen, the open point is beside the list.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::row::{self, Shape};
use super::{Eyes, band, note_at, open};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::layout::viewport_width;
use honeypot_ui::theme::{self, c};
use honeypot_view::points::{
    self as model, ClosedPoints, EmptyPoints, PointGroup, PointList, PointRow, Sight,
};

/// The list, alone in its page.
const PAGE: f32 = 880.;
const SIDE: f32 = 24.;
/// Beside the open point.
const LIST: f32 = 700.;
/// The window, then the page, from which the open point is beside the list.
const LARGE: f32 = 1700.;
const ROOM: f32 = 1100.;
/// Under it, the buttons of a row go under its text.
const NARROW: f32 = 560.;

pub fn render(
    shell: &mut Shell,
    task: &TaskId,
    width: f32,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let (scroll, read) = shell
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
    let large = viewport_width(window) >= LARGE && width >= ROOM;
    let rows = || list.groups.iter().flat_map(|group| &group.rows);
    let handled = shell.points.handled.contains(task);
    let closed = || list.closed.iter().filter(|_| handled).flat_map(|c| &c.rows);
    let chosen = shell.points.open.get(task);
    let chosen = rows()
        .chain(closed())
        .find(|row| Some(&row.key) == chosen)
        .or_else(|| rows().next());
    let chosen = chosen.filter(|_| large);
    let page = if large { LIST } else { width.min(PAGE) };
    let shape = |row: &PointRow| Shape {
        narrow: page < NARROW,
        beside: large.then(|| chosen.is_some_and(|chosen| chosen.key == row.key)),
    };
    let column = div()
        .flex()
        .flex_col()
        .w_full()
        .max_w(px(page))
        .mx_auto()
        .px(px(if width < NARROW { 16. } else { SIDE }))
        .pt(px(20.))
        .pb(px(28.))
        .child(heading(task, &list, cx))
        .children((list.groups.iter()).map(|group| self::group(shell, &sight, group, &shape, cx)))
        .children((list.closed.as_ref()).map(|c| self::closed(shell, &sight, c, &shape, cx)));
    let scrolled = |id: &'static str, scroll: &ScrollHandle| {
        div()
            .id(id)
            .h_full()
            .overflow_y_scroll()
            .track_scroll(scroll)
    };
    let body = if large {
        let beside = chosen.and_then(|row| open::beside(shell, &sight, row, cx));
        div()
            .flex()
            .flex_1()
            .min_h_0()
            .child(
                scrolled("points", &scroll)
                    .flex_none()
                    .w(px(LIST))
                    .border_r_1()
                    .border_color(c(theme::BORDER))
                    .child(column),
            )
            .child(
                scrolled("points-open", &read)
                    .flex_1()
                    .min_w_0()
                    .children(beside),
            )
    } else {
        let list = scrolled("points", &scroll).w_full().child(column);
        div().flex_1().min_h_0().child(list)
    };
    div()
        .flex()
        .flex_col()
        .size_full()
        .min_h_0()
        .child(body)
        .children(band::render(shell, &sight, width, cx))
        .into_any_element()
}

fn add(task: &TaskId, label: String, main: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let kind = if main {
        BtnKind::Primary
    } else {
        BtnKind::Secondary
    };
    let task = task.clone();
    let button = button_with_icon("add-a-point", AppIcon::Plus, label, kind);
    let button = if main { button } else { low(button) };
    button.on_click(cx.listener(move |shell, _, window, cx| {
        note_at(shell, Some(task.clone()), None, window, cx);
    }))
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
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(empty.title.clone()),
        )
        .child(words(&empty.what))
        .child(words(&empty.how))
        .children(label.map(|label| div().pt(px(6.)).child(add(task, label, true, cx))))
}

fn heading(task: &TaskId, list: &PointList, cx: &mut Context<Shell>) -> Div {
    let count =
        (list.count.clone()).map(|count| div().text_color(c(theme::TEXT_SUBTLE)).child(count));
    let button = list.add.clone().map(|label| add(task, label, false, cx));
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(px(10.))
        .min_h(px(44.))
        .child(
            div()
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(list.title.clone()),
        )
        .children(count)
        .child(div().flex_1())
        .children(button)
}

fn divided(row: Div) -> Div {
    row.border_t_1().border_color(c(theme::BORDER))
}

fn group(
    shell: &Shell,
    sight: &Sight<'_>,
    group: &PointGroup,
    shape: &impl Fn(&PointRow) -> Shape,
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
        .child(row::meta(group.why.clone()).pl(px(6.)));
    let rows: Vec<_> = (group.rows.iter())
        .map(|row| divided(row::render(shell, sight, row, shape(row), cx)))
        .collect();
    div().flex().flex_col().child(title).children(rows)
}

/// "5 handled": folded until the human wants them.
fn closed(
    shell: &Shell,
    sight: &Sight<'_>,
    closed: &ClosedPoints,
    shape: &impl Fn(&PointRow) -> Shape,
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
    let rows: Vec<_> = (closed.rows.iter().filter(|_| open))
        .map(|row| divided(row::render(shell, sight, row, shape(row), cx)))
        .collect();
    div()
        .flex()
        .flex_col()
        .mt(px(14.))
        .pt(px(8.))
        .gap(px(6.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(head)
        .child(div().flex().flex_col().children(rows))
}
