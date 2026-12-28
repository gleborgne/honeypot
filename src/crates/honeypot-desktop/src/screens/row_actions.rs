//! The small icons at the end of a task, in the list of the Thread and on the rows of the Board:
//! what can be done without opening it. Which ones is worked out in `honeypot_view::row_actions`.

use gpui_kit::*;

use super::{close_task, delete_task};
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use honeypot_client::ControlAction;
use honeypot_core::TaskId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;
use honeypot_view::board::Row;
use honeypot_view::row_actions::{RowAction, actions_of_row, aside_action};

/// Nothing can be asked of a machine that does not answer.
fn actions_of(shell: &Shell, row: &Row) -> Vec<RowAction> {
    if shell.store.silent_place(&row.task.id).is_some() {
        return Vec::new();
    }
    actions_of_row(row)
}

/// The icons of a line that shows them only under the pointer (`group` is the hover group of the
/// line), and how many there are. They stay in the tab order: the one that takes the focus shows.
pub fn hover_icons(
    shell: &Shell,
    row: &Row,
    group: &SharedString,
    cx: &mut Context<Shell>,
) -> (Div, usize) {
    let actions = actions_of(shell, row);
    let count = actions.len() + usize::from(row.task.closed_at.is_none());
    let mut bar = div().flex().flex_none().items_center();
    if row.task.closed_at.is_none() {
        bar = bar.child(
            point(row, cx)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .focus_visible(|s| theme::focus_ring(s).opacity(1.)),
        );
    }
    for action in actions {
        bar = bar.child(
            action_icon(row, action, cx)
                .opacity(0.)
                .group_hover(group.clone(), |s| s.opacity(1.))
                .focus_visible(|s| theme::focus_ring(s).opacity(1.)),
        );
    }
    (bar, count)
}

fn point(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    small(row, "point", AppIcon::AddPoint, "ui.points.add").on_click(cx.listener(
        move |this, _, w, cx| {
            cx.stop_propagation();
            super::points::note_at(this, Some(id.clone()), None, w, cx)
        },
    ))
}

fn action_icon(row: &Row, action: RowAction, cx: &mut Context<Shell>) -> Stateful<Div> {
    let task = &row.task;
    match action {
        RowAction::Launch => launch(row, "launch", AppIcon::Play, "ui.board.act.launch", cx),
        RowAction::Relaunch => launch(
            row,
            "relaunch",
            AppIcon::Relaunch,
            "ui.lifecycle.action.relaunch",
            cx,
        ),
        RowAction::Resume => control(
            row,
            "resume",
            AppIcon::Play,
            "ui.lifecycle.action.resume",
            ControlAction::Resume,
            cx,
        ),
        RowAction::Pause => control(
            row,
            "pause",
            AppIcon::Pause,
            "ui.calm.steer.pause",
            ControlAction::Pause,
            cx,
        ),
        RowAction::Close => {
            let (project, id) = (close_task::project_of(task), task.id.clone());
            let title = task.title.clone();
            small(row, "close", AppIcon::Archive, "ui.close_task.button").on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    close_task::ask(this, &project, &id, &title, window, cx);
                    cx.notify();
                },
            ))
        }
        RowAction::Reopen => close_task::reopen_icon(task, cx),
        RowAction::Snooze | RowAction::Unsnooze => aside(row, action, cx),
        RowAction::Delete => delete_task::delete_icon(&task.id, &task.title, cx),
    }
}

fn aside_words(action: RowAction) -> (AppIcon, &'static str) {
    match action {
        RowAction::Snooze => (AppIcon::Snooze, "ui.icons.snooze"),
        _ => (AppIcon::WakeUp, "ui.icons.unsnooze"),
    }
}

fn aside(row: &Row, action: RowAction, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (id, (icon, label)) = (row.task.id.clone(), aside_words(action));
    small(row, "aside", icon, label).on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        set_aside(this, id.clone(), action == RowAction::Snooze, window, cx);
    }))
}

/// The same on the page of the task; `None` when its group does not allow it. `square`: with a
/// border, as its neighbours.
pub fn aside_button(
    shell: &Shell,
    task: &TaskId,
    square: bool,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let board = super::task_filter::board_of(shell, None);
    let action = board.find(task).and_then(aside_action)?;
    let (icon, label) = aside_words(action);
    let button = if square {
        super::lifecycle::square("aside-task", icon, tr(label), BtnKind::Secondary)
    } else {
        icon_button("aside-task", icon, tr(label), IconBtnKind::Ghost)
    };
    let task = task.clone();
    Some(button.on_click(cx.listener(move |this, _, window, cx| {
        set_aside(this, task.clone(), action == RowAction::Snooze, window, cx);
    })))
}

/// Puts a task aside, or takes it back.
pub fn set_aside(
    shell: &mut Shell,
    task: TaskId,
    on: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.snooze_task(&task, on),
        |shell, (), _, cx| {
            shell.store.refresh();
            cx.notify();
        },
    );
}

fn small(row: &Row, name: &str, icon: AppIcon, label: &str) -> Stateful<Div> {
    let id = SharedString::from(format!("row-{name}-{}", row.task.id));
    icon_button(id, icon, tr(label), IconBtnKind::Ghost)
}

fn launch(
    row: &Row,
    name: &str,
    icon: AppIcon,
    label: &str,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let id = row.task.id.clone();
    small(row, name, icon, label).on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        this.launch = Some(LaunchDialog::for_task(&id, &this.store));
        cx.notify();
    }))
}

fn control(
    row: &Row,
    name: &str,
    icon: AppIcon,
    label: &str,
    action: ControlAction,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (id, run) = (row.task.id.clone(), row.task.latest_execution.clone());
    small(row, name, icon, label).on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        let (Some(run), action) = (run.clone(), action.clone()) else {
            return;
        };
        this.call_to(
            this.machine_of(&id),
            window,
            cx,
            move |client| client.control(&run, action),
            |shell, _, _, cx| {
                shell.store.refresh();
                cx.notify();
            },
        );
    }))
}
