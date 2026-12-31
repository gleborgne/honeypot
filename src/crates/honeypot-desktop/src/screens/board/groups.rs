//! The title of a group of tasks, which folds it: on the Board, and quieter in the task list.

use gpui_kit::*;

use crate::app::Shell;
use crate::screens::{group_actions, task_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Group;

/// The color of a group: the dot and the progress of its tasks.
pub fn group_color(group: Group) -> theme::Color {
    match group {
        Group::YourTurn => theme::ACCENT,
        Group::Moving => theme::RUNNING,
        Group::Waiting => theme::TEXT_SUBTLE,
        Group::Pinned | Group::Later | Group::Snoozed | Group::Closed => theme::BORDER_STRONG,
        Group::Finished => theme::SUCCESS,
    }
}

/// "Your turn 3": a click folds or unfolds the group. Its count is on yellow for what waits for
/// the human, on blue for what goes on alone. `more`: its menu "…".
pub fn group_heading(
    group: Group,
    count: usize,
    open: bool,
    more: Option<Div>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let line = folding(group, count, open, cx, super::set_open);
    group_actions::on_title(line, group, cx)
        .h(px(32.))
        .gap(px(10.))
        .pr_2()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .child(chevron(open))
        .child(title(group))
        .child(pill(count, Some(group)))
        .children(more)
}

/// "To watch 2", folded until the app stops at most: a problem must not stay hidden.
pub(super) fn watch_heading(count: usize, open: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let title = tr("ui.board.group.watch");
    fold_line("group-watch".into(), &title, count, open)
        .on_click(cx.listener(move |this, _, _, cx| {
            this.board.watch_folded = open;
            cx.notify();
        }))
        .h(px(32.))
        .gap(px(10.))
        .pr_2()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .child(chevron(open))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        .child(pill(count, None))
}

/// The title of a group in the task list. Only "Your turn" is written large, with its count on
/// amber: the other titles stay quieter than the tasks under them.
pub fn list_heading(
    group: Group,
    count: usize,
    open: bool,
    more: Option<Div>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let yours = group == Group::YourTurn;
    let line = folding(group, count, open, cx, task_filter::set_open);
    let heading = group_actions::on_title(line, group, cx)
        .h(px(28.))
        .px_1()
        .child(title(group))
        .child(number(count, yours).text_size(theme::text_meta()))
        .child(div().flex_1())
        .children(more)
        .child(chevron(open));
    if yours {
        heading
    } else {
        heading
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
    }
}

fn title(group: Group) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .child(tr(group.title_key()))
}

/// How many tasks in a group; `None` for the ones to watch, that are in no group.
pub fn pill(count: usize, group: Option<Group>) -> Div {
    let (back, ink) = match group {
        Some(Group::YourTurn) => (theme::HONEY, theme::ON_ACCENT),
        Some(Group::Moving) => (theme::RUNNING_BG, theme::RUNNING_TEXT),
        _ => (theme::SURFACE_MUTED, theme::TEXT_STRONG_MUTED),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(20.))
        .min_w(px(24.))
        .px(px(7.))
        .rounded_full()
        .bg(c(back))
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(c(ink))
        .child(count.to_string())
}

pub(super) fn number(count: usize, amber: bool) -> Div {
    let number = div().flex_none().child(count.to_string());
    if amber {
        number
            .px(px(8.))
            .rounded_full()
            .bg(c(theme::ACCENT))
            .text_color(c(theme::ON_ACCENT))
            .font_weight(FontWeight::SEMIBOLD)
    } else {
        number.text_color(c(theme::TEXT_SUBTLE))
    }
}

pub(super) fn chevron(open: bool) -> impl IntoElement {
    let name = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    icon_colored(name, ICON_SMALL, theme::TEXT_SUBTLE)
}

/// The line that folds or unfolds a group, still empty.
fn folding(
    group: Group,
    count: usize,
    open: bool,
    cx: &mut Context<Shell>,
    set_open: fn(&mut Shell, Group, bool),
) -> Stateful<Div> {
    let id = SharedString::from(format!("group-{group:?}"));
    fold_line(id, &tr(group.title_key()), count, open).on_click(cx.listener(
        move |this, _, _, cx| {
            set_open(this, group, !open);
            cx.notify();
        },
    ))
}

fn fold_line(id: SharedString, title: &str, count: usize, open: bool) -> Stateful<Div> {
    focusable(
        div()
            .id(id)
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .rounded(theme::radius_small())
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{title} {count}"))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    )
}
