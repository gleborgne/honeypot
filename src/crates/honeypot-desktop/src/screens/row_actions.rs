//! The small icons at the end of a task, in the list of the Thread and on the rows of the Board:
//! what can be done without opening it. Which ones is worked out in `honeypot_view::row_actions`.

use gpui_kit::*;

use super::{close_task, delete_task};
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use honeypot_client::ControlAction;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;
use honeypot_view::board::Row;
use honeypot_view::row_actions::{RowAction, row_actions};

/// Nothing can be asked of a machine that does not answer.
fn actions_of(shell: &Shell, row: &Row) -> Vec<RowAction> {
    if shell.store.silent_place(&row.task.id).is_some() {
        return Vec::new();
    }
    row_actions(&row.task)
}

pub fn icons(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Div {
    let mut bar = div().flex().flex_none().items_center();
    if row.task.closed_at.is_none() {
        bar = bar.child(point(row, cx));
    }
    for action in actions_of(shell, row) {
        bar = bar.child(action_icon(row, action, cx));
    }
    bar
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
    small(row, "point", AppIcon::ToTask, "ui.points.add").on_click(cx.listener(
        move |this, _, w, cx| {
            cx.stop_propagation();
            super::points::open(this, Some(id.clone()), w, cx)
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
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    close_task::ask(this, &project, &id, &title);
                    cx.notify();
                },
            ))
        }
        RowAction::Reopen => close_task::reopen_icon(task, cx),
        RowAction::Delete => delete_task::delete_icon(&task.id, &task.title, cx),
    }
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
