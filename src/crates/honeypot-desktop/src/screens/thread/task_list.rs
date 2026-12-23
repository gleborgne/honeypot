//! The column of the tasks, in the groups of the Board, and J / K to move in it. "For later" is a
//! drawer at the bottom: one line when it is folded.

use gpui_kit::*;
use honeypot_core::TaskId;

use super::request_tip::with_request_tip;
use super::{board, tasks_folded};
use crate::app::Shell;
use crate::prefs;
use crate::screens::board::{counts, group_color, group_heading, mono_label};
use crate::screens::{decisions, row_actions};
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Board, Group, Row, Tone};
use honeypot_view::request_preview::request_preview;
use honeypot_view::request_summary::tooltip_lines;
use honeypot_view::viewmodel::Choice;

actions!(thread, [NextTask, PreviousTask]);

/// J / K: the next or the previous task. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("TaskList && !Input");
    vec![
        KeyBinding::new("j", NextTask, ctx),
        KeyBinding::new("k", PreviousTask, ctx),
    ]
}

fn move_selection(shell: &mut Shell, step: isize, window: &mut Window, cx: &mut Context<Shell>) {
    let board = board(shell, true);
    let rows = if tasks_folded(window) {
        in_rail(shell, &board)
    } else {
        GROUPS
            .into_iter()
            .filter(|group| prefs::group_open(*group))
            .flat_map(|group| board.rows(group).to_vec())
            .collect()
    };
    let tasks: Vec<TaskId> = rows.into_iter().map(|row| row.task.id).collect();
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
    if let Some(open) = shell.cockpit.selected.as_ref().and_then(|t| board.find(t))
        && !rows.iter().any(|row| row.task.id == open.task.id)
    {
        rows.push(open.clone());
    }
    rows
}

/// Scrolls to the task just opened. A group the human folded stays folded.
fn reveal(shell: &mut Shell, board: &Board) {
    if !shell.thread.reveal {
        return;
    }
    let Some(row) = shell.cockpit.selected.as_ref().and_then(|t| board.find(t)) else {
        return;
    };
    shell.thread.reveal = false;
    if !prefs::group_open(row.group) {
        return;
    }
    let at = board
        .rows(row.group)
        .iter()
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
        .map(|group| {
            let rows = board.rows(group).len();
            1 + if prefs::group_open(group) { rows } else { 0 }
        })
        .sum();
    shell.thread.list_scroll.scroll_to_item(above + 1 + at);
}

pub(super) fn task_list(shell: &mut Shell, width: f32, cx: &mut Context<Shell>) -> Div {
    let board = board(shell, true);
    reveal(shell, &board);
    let selected = shell.cockpit.selected.clone();
    let item = |row: &Row, cx: &mut Context<Shell>| {
        task_item(row, selected.as_ref() == Some(&row.task.id), cx)
    };
    let mut list = div()
        .id("task-list")
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .w_full()
        .gap_1()
        .px_3()
        .pb_4()
        .overflow_y_scroll()
        .track_scroll(&shell.thread.list_scroll);
    for group in GROUPS {
        let rows = board.rows(group);
        if group == Group::Later || rows.is_empty() {
            continue;
        }
        list = list.child(group_heading(group, rows.len(), cx).pl_1());
        if prefs::group_open(group) {
            for row in rows {
                list = list.child(item(row, cx));
            }
        }
    }
    let later = (!board.later.is_empty()).then(|| {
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
        for row in &board.later {
            drafts = drafts.child(item(row, cx));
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
                group_heading(Group::Later, board.later.len(), cx)
                    .h(px(44.))
                    .pl_4(),
            )
            .children(prefs::group_open(Group::Later).then_some(drafts))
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
                .child(shell.project_filter(false, cx))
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

fn task_item(row: &Row, selected: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    let id = task.id.clone();
    let running = matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting);
    let yours = row.group == Group::YourTurn;
    let item = focusable(
        div()
            .id(format!("task-{}", task.id))
            .flex()
            .flex_none()
            .flex_col()
            .gap_0p5()
            .px_3()
            .py(px(10.))
            .rounded(theme::radius())
            .border_1()
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(task.title.clone())
            .on_click(cx.listener(move |this, _, window, cx| this.open_task(&id, window, cx))),
    )
    .child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(status_dot(Some(group_color(row.group))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(task.title.clone()),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    // On the human's side, how long it waits says more than the progress.
                    .child(if running && !yours {
                        row.progress.clone()
                    } else {
                        row.when.clone()
                    }),
            ),
    )
    .child(
        div()
            .pl(px(17.))
            // A question may take two lines: it is what the human comes to read.
            .line_clamp(if yours { 2 } else { 1 })
            .text_ellipsis()
            .text_size(px(theme::TEXT_SECONDARY))
            .text_color(c(match row.tone {
                Tone::Plain if yours => theme::TEXT,
                Tone::Plain => theme::TEXT_STRONG_MUTED,
                Tone::Alert => theme::DANGER,
            }))
            .child(row.sentence.clone()),
    )
    .children(permission_actions(row, cx))
    .child(
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_2()
            .pl(px(17.))
            .child(mono_label(honeypot_view::board::linked_text(task)))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_2()
                    .children((running && !yours).then(|| counts(task)))
                    // The icons reach into the padding: the line stays as low as its text.
                    .child(row_actions::icons(row, cx).my(px(-6.)).mr(px(-6.))),
            ),
    )
    .children((running && (!yours || row.done > 0.)).then(|| {
        progress_bar(row.done, group_color(row.group))
            .h(px(3.))
            .mt_1()
            .ml(px(17.))
    }));
    // The buttons keep their own tooltip: GPUI shows the innermost one.
    let item = match request_preview(row) {
        Some(preview) => with_request_tip(item, preview),
        None => item,
    };
    match (selected, yours) {
        (true, _) => item.bg(c(theme::SURFACE)).border_color(c(theme::TEXT)),
        (false, true) => item.bg(c(theme::SURFACE)).border_color(c(theme::ACCENT)),
        (false, false) => item
            .border_color(gpui_kit::transparent_black())
            .hover(|s| s.bg(c(theme::SURFACE_MUTED))),
    }
}

/// The longest command a tooltip shows.
const TIP_LINES: usize = 12;
const TIP_WIDTH: usize = 110;

/// "Allow" and "Deny" under a permission request: the agent goes on without opening the task. The
/// tooltip of "Allow" holds the exact command.
fn permission_actions(row: &Row, cx: &mut Context<Shell>) -> Option<Div> {
    let decision = row.decision.as_ref()?;
    let DecisionBody::Permission { command, .. } = &decision.body else {
        return None;
    };
    let mut tip = vec![tr("ui.board.ask.allow_tip")];
    tip.extend(
        tooltip_lines(command, TIP_WIDTH, TIP_LINES)
            .into_iter()
            .map(SharedString::from),
    );
    let act = |name: &str,
               label: SharedString,
               kind: BtnKind,
               choice: Choice,
               cx: &mut Context<Shell>| {
        let decision: Decision = decision.clone();
        button(format!("list-{name}-{}", row.task.id), label, kind).on_click(cx.listener(
            move |this, _, window, cx| {
                cx.stop_propagation();
                decisions::run_choice(this, &decision, choice, window, cx);
            },
        ))
    };
    Some(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .pl(px(17.))
            .py_1()
            .child(with_tooltip_lines(
                act(
                    "allow",
                    tr("ui.board.act.allow"),
                    BtnKind::Primary,
                    Choice::AllowOnce,
                    cx,
                ),
                tip,
            ))
            .child(act(
                "deny",
                tr("ui.board.act.deny"),
                BtnKind::Secondary,
                Choice::Deny,
                cx,
            ))
            .children((row.more > 0).then(|| muted(trn("ui.board.more", row.more)))),
    )
}
