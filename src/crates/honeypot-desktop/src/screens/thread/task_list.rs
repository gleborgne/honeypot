//! The column of the tasks, in the groups of the Board, and J / K to move in it. "For later" is a
//! drawer at the bottom: one line when it is folded.

use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use honeypot_core::TaskId;

use super::task_item::task_item;
use super::tasks_folded;
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::list_heading;
use crate::screens::task_filter::{self, is_open};
use crate::screens::{group_actions, machine_filter};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row};
use honeypot_view::neighbour::neighbour;

actions!(thread, [NextTask, PreviousTask]);

/// J / K: the next or the previous task. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("TaskList && !Input");
    vec![
        KeyBinding::new("j", NextTask, ctx),
        KeyBinding::new("k", PreviousTask, ctx),
    ]
}

/// The tasks on screen, from top to bottom.
fn listed(shell: &Shell, window: &Window) -> Vec<TaskId> {
    let board = task_filter::beside(shell);
    let rows = if tasks_folded(window) {
        in_rail(shell, &board)
    } else {
        GROUPS
            .into_iter()
            .flat_map(|group| shown(shell, &board, group).cloned().collect::<Vec<_>>())
            .collect()
    };
    rows.into_iter().map(|row| row.task.id).collect()
}

/// The task to open when `task` goes away: its neighbour in the list.
pub fn next_to(shell: &Shell, task: &TaskId, window: &Window) -> Option<TaskId> {
    neighbour(&listed(shell, window), task)
}

fn move_selection(shell: &mut Shell, step: isize, window: &mut Window, cx: &mut Context<Shell>) {
    let tasks = listed(shell, window);
    let at = shell
        .cockpit
        .selected
        .as_ref()
        .and_then(|s| tasks.iter().position(|t| t == s));
    let next = match at {
        Some(ix) => ix.saturating_add_signed(step),
        None => 0,
    };
    if let Some(task) = tasks.get(next).filter(|_| at != Some(next)) {
        shell.open_task(task, window, cx);
    }
}

/// The groups from top to bottom: the drawer comes last.
const GROUPS: [Group; 7] = [
    Group::YourTurn,
    Group::Moving,
    Group::Waiting,
    Group::DoneToday,
    Group::DoneEarlier,
    Group::Closed,
    Group::Later,
];

/// The tasks of the folded column: the ones in progress, folded group or not, since the rail has
/// no title to unfold them; then the open task when it is another one.
pub(super) fn in_rail(shell: &Shell, board: &Board) -> Vec<Row> {
    let mut rows: Vec<Row> = [Group::YourTurn, Group::Moving, Group::Waiting]
        .into_iter()
        .flat_map(|group| board.rows(group).to_vec())
        .collect();
    if let Some(pin) = prefs::point_pin().and_then(|id| board.find(&TaskId::from(id)))
        && pin.task.closed_at.is_none()
        && !rows.iter().any(|r| r.task.id == pin.task.id)
    {
        rows.insert(0, pin.clone());
    }
    if let Some(open) = shell.cockpit.selected.as_ref().and_then(|t| board.find(t))
        && !rows.iter().any(|row| row.task.id == open.task.id)
    {
        rows.push(open.clone());
    }
    rows
}

/// The tasks of a group on screen. A folded group keeps the open one: the human sees where they are.
fn shown<'a>(shell: &Shell, board: &'a Board, group: Group) -> impl Iterator<Item = &'a Row> {
    let open = is_open(shell, board, group);
    let selected = shell.cockpit.selected.clone();
    let rows = board.rows(group).iter();
    rows.filter(move |row| open || selected.as_ref() == Some(&row.task.id))
}

/// Scrolls to the task just opened.
fn reveal(shell: &mut Shell, board: &Board) {
    if !shell.thread.reveal {
        return;
    }
    let Some(row) = shell.cockpit.selected.as_ref().and_then(|t| board.find(t)) else {
        return;
    };
    shell.thread.reveal = false;
    let at = shown(shell, board, row.group)
        .position(|r| r.task.id == row.task.id)
        .unwrap_or(0);
    if row.group == Group::Later {
        shell.thread.later_scroll.scroll_to_item(at);
        return;
    }
    // The title of each group is a line of the list too.
    let above: usize = GROUPS
        .into_iter()
        .take_while(|group| *group != row.group)
        .filter(|group| !board.rows(*group).is_empty())
        .map(|group| 1 + shown(shell, board, group).count())
        .sum();
    shell.thread.list_scroll.scroll_to_item(above + 1 + at);
}

/// The title of a group, quieter than the tasks under it. A click folds the group: the sign for it
/// shows under the pointer, and stays while the group is folded.
fn heading(
    group: Group,
    count: usize,
    open: bool,
    more: Option<Div>,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let title = tr(group.title_key());
    let name = SharedString::from(format!("group-{group:?}"));
    let sign = if open {
        AppIcon::ChevronDown
    } else {
        AppIcon::ChevronRight
    };
    let sign = icon_colored(sign, ICON_SMALL, theme::TEXT_SUBTLE);
    focusable(
        div()
            .id(name.clone())
            .group(name.clone())
            .flex()
            .flex_none()
            .items_center()
            .gap(px(5.))
            .h(px(24.))
            .mt(px(2.))
            .px(px(4.))
            .rounded(theme::radius_small())
            .text_size(theme::text_meta())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(theme::TEXT_SUBTLE))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(format!("{title} {count}"))
            .aria_expanded(open)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                task_filter::set_open(this, group, !open);
                cx.notify();
            })),
    )
    .child(title)
    .child(div().flex_1())
    .child(
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .h(px(20.))
            .min_w(px(24.))
            .px(px(7.))
            .rounded_full()
            .bg(c(theme::SURFACE_MUTED))
            .text_size(theme::text_secondary())
            .text_color(c(theme::TEXT))
            .child(count.to_string()),
    )
    .children(more)
    .child(
        div()
            .when(open, |sign| sign.opacity(0.))
            .group_hover(name, |s| s.opacity(1.))
            .child(sign),
    )
}

pub(super) fn task_list(shell: &mut Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let board = task_filter::beside(shell);
    reveal(shell, &board);
    let projects = shell.project_filter(false, cx);
    let shell = &*shell;
    let scene = task_filter::scene(shell);
    let selected = shell.cockpit.selected.clone();
    let item = |row: &Row, cx: &mut Context<Shell>| {
        task_item(
            shell,
            row,
            &scene,
            selected.as_ref() == Some(&row.task.id),
            cx,
        )
    };
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .gap_2()
        .px_3()
        // Room for the line around the open one.
        .pt(px(2.))
        .pb_4()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.list_scroll);
    for group in GROUPS {
        let rows = board.rows(group);
        if group == Group::Later || rows.is_empty() {
            continue;
        }
        // `reveal` counts one child per title and one per task.
        let open = is_open(shell, &board, group);
        let more = group_actions::more(shell, group, rows, cx);
        list = list.child(heading(group, rows.len(), open, more, cx));
        for row in shown(shell, &board, group) {
            list = list.child(item(row, cx));
        }
    }
    if shell.filter.is_on() && board == Board::default() {
        list = list.child(task_filter::none(shell, cx).pt_4());
    }
    let later = (!board.later.is_empty()).then(|| {
        let open = is_open(shell, &board, Group::Later);
        let mut drafts = div()
            .id("task-list-later")
            .flex()
            .flex_col()
            .min_h_0()
            .gap_1()
            .px_3()
            .pb_3()
            .overflow_y_scroll()
            .track_scroll(&shell.thread.later_scroll);
        let mut any = false;
        for row in shown(shell, &board, Group::Later) {
            drafts = drafts.child(item(row, cx));
            any = true;
        }
        div()
            .flex()
            .flex_col()
            .flex_none()
            .max_h(relative(0.5))
            .bg(c(theme::SURFACE))
            .border_t_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(
                list_heading(Group::Later, board.later.len(), open, None, cx)
                    .h(px(44.))
                    .px_4(),
            )
            .children(any.then_some(drafts))
    });
    frame(shell, width, cx)
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .pt_4()
                .pb_2()
                .child(projects)
                .child(
                    square_button(
                        "tasks-fold",
                        AppIcon::PanelFold,
                        vec![tr("ui.thread.list.fold")],
                        SquareKind::Ghost,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        prefs::set_tasks_folded(true);
                        this.thread.reveal = true;
                        cx.notify();
                    })),
                ),
        )
        // Chosen on the Board: said here too, or tasks would be missing without a word.
        .children(machine_filter::is_on(shell).then(|| {
            div()
                .flex()
                .flex_none()
                .px_3()
                .pb_2()
                .children(machine_filter::button(shell, false, cx))
        }))
        .child(
            task_filter::field(shell, &board, cx)
                .flex_none()
                .px_3()
                .pb_2(),
        )
        .children(
            prefs::point_pin()
                .and_then(|id| shell.store.board_task(&TaskId::from(id)))
                .filter(|t| t.closed_at.is_none())
                .map(|t| {
                    let id = t.id.clone();
                    let n = honeypot_view::points::pending(t);
                    let name = format!("{} · {}", t.title, crate::screens::points::label(n));
                    div().px_3().pb_2().child(
                        button("pinned-point", name, BtnKind::Secondary)
                            .w_full()
                            .overflow_hidden()
                            .on_click(cx.listener(move |this, _, w, cx| {
                                crate::screens::points::note_at(this, Some(id.clone()), None, w, cx)
                            })),
                    )
                }),
        )
        .child(list)
        .children(later)
}

/// The column of the tasks, wide or folded: J and K work in it.
pub(super) fn frame(shell: &Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .key_context("TaskList")
        .track_focus(&shell.thread.focus)
        .on_action(
            cx.listener(|this, _: &NextTask, window, cx| move_selection(this, 1, window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &PreviousTask, window, cx| move_selection(this, -1, window, cx)),
        )
}
