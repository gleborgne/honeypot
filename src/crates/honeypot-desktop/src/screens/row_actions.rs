//! The small icons at the end of a task, in the list of the Thread and on the rows of the Board:
//! what can be done without opening it. Which ones is worked out in `honeypot_view::row_actions`.

use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::*;

use super::{close_task, delete_task};
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use crate::screens::pickers::{Menu, below, menu_box, menu_row, menu_title, toggle};
use honeypot_client::{ClientResult, ControlAction, ServiceClient};
use honeypot_core::TaskId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme;
use honeypot_view::board::Row;
use honeypot_view::row_actions::{
    RowAction, SNOOZE_HOURS, actions_of_row, aside_action, pin_action,
};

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
    let count = actions.len() + 1;
    let mut bar = div().flex().flex_none().items_center();
    bar = bar.child(
        point(row, cx)
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .focus_visible(|s| theme::focus_ring(s).opacity(1.)),
    );
    for action in actions {
        if action == RowAction::Snooze {
            let icon = small(row, "aside", AppIcon::Snooze, "ui.icons.snooze")
                .focus_visible(theme::focus_ring);
            let open = shell.open_menu == Some(snooze_menu(&row.task.id, false));
            // Its menu keeps it in view once the pointer has left the line.
            let shown = if open { 1. } else { 0. };
            bar = bar.child(
                snooze(shell, &row.task.id, false, icon, cx)
                    .opacity(shown)
                    .group_hover(group.clone(), |s| s.opacity(1.)),
            );
            continue;
        }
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

/// The pin of a card that shows no other icon: always there once pinned, else under the pointer.
pub fn pin_icon(
    shell: &Shell,
    row: &Row,
    group: &SharedString,
    cx: &mut Context<Shell>,
) -> Option<Stateful<Div>> {
    let action = pin_action(row).filter(|_| shell.store.silent_place(&row.task.id).is_none())?;
    let icon = action_icon(row, action, cx);
    Some(match action {
        RowAction::Unpin => icon,
        _ => icon
            .opacity(0.)
            .group_hover(group.clone(), |s| s.opacity(1.))
            .focus_visible(|s| theme::focus_ring(s).opacity(1.)),
    })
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
        // The first one opens a menu: see [`snooze`].
        RowAction::Snooze | RowAction::Unsnooze => {
            let id = task.id.clone();
            small(row, "aside", AppIcon::WakeUp, "ui.icons.unsnooze").on_click(cx.listener(
                move |this, _, window, cx| {
                    cx.stop_propagation();
                    set_aside(this, id.clone(), None, window, cx);
                },
            ))
        }
        RowAction::Pin | RowAction::Unpin => {
            let (id, (icon, label)) = (task.id.clone(), pin_words(action));
            small(row, "pin", icon, label).on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                set_pinned(this, id.clone(), action == RowAction::Pin, window, cx);
            }))
        }
        RowAction::Delete => delete_task::delete_icon(&task.id, &task.title, cx),
    }
}

/// The menu of a task: on its line and on its page, one opens without the other.
fn snooze_menu(task: &TaskId, on_page: bool) -> Menu {
    let mut hasher = DefaultHasher::new();
    (task, on_page).hash(&mut hasher);
    Menu::Snooze(hasher.finish())
}

/// `button` opens the choice of how long the task is put aside.
fn snooze(
    shell: &Shell,
    task: &TaskId,
    on_page: bool,
    button: Stateful<Div>,
    cx: &mut Context<Shell>,
) -> Div {
    let menu = snooze_menu(task, on_page);
    let button = button.on_click(cx.listener(move |this, _, _, cx| {
        cx.stop_propagation();
        toggle(this, menu, cx);
    }));
    let list = (shell.open_menu == Some(menu)).then(|| {
        let mut list = menu_box("snooze-menu")
            .w(px(200.))
            .child(menu_title(tr("ui.snooze.title")));
        for hours in SNOOZE_HOURS {
            let task = task.clone();
            let name = trn("ui.snooze.hours", hours).to_string();
            let row = menu_row(format!("snooze-{hours}"), name, String::new(), false);
            list = list.child(row.on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.open_menu = None;
                set_aside(this, task.clone(), Some(hours), window, cx);
                cx.notify();
            })));
        }
        below(list, true)
    });
    div().relative().flex_none().child(button).children(list)
}

fn pin_words(action: RowAction) -> (AppIcon, &'static str) {
    match action {
        RowAction::Pin => (AppIcon::Pin, "ui.icons.pin_task"),
        _ => (AppIcon::Unpin, "ui.icons.unpin_task"),
    }
}

/// On the page of the task: pinning it, and putting it aside when its group allows it. `square`:
/// with a border, as their neighbours.
pub fn page_buttons(
    shell: &Shell,
    task: &TaskId,
    square: bool,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let board = super::task_filter::board_of(shell, None);
    let Some(row) = board.find(task) else {
        return Vec::new();
    };
    let button = |id: &'static str, icon, label| match square {
        true => super::lifecycle::square(id, icon, tr(label)),
        false => icon_button(id, icon, tr(label), IconBtnKind::Ghost),
    };
    let pin = pin_action(row).map(|action| {
        let (icon, label) = pin_words(action);
        let task = task.clone();
        let button = button("pin-task", icon, label);
        button
            .on_click(cx.listener(move |this, _, window, cx| {
                set_pinned(this, task.clone(), action == RowAction::Pin, window, cx);
            }))
            .into_any_element()
    });
    let aside = aside_action(row).map(|action| {
        if action == RowAction::Snooze {
            let button = button("aside-task", AppIcon::Snooze, "ui.icons.snooze");
            return snooze(shell, task, true, button, cx).into_any_element();
        }
        let task = task.clone();
        button("aside-task", AppIcon::WakeUp, "ui.icons.unsnooze")
            .on_click(cx.listener(move |this, _, window, cx| {
                set_aside(this, task.clone(), None, window, cx);
            }))
            .into_any_element()
    });
    pin.into_iter().chain(aside).collect()
}

/// Puts a task aside for this many hours; `None` takes it back.
pub fn set_aside(
    shell: &mut Shell,
    task: TaskId,
    hours: Option<u32>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    write(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| match hours {
            Some(hours) => client.snooze_task(&task, hours),
            None => client.unsnooze_task(&task),
        },
    );
}

/// Keeps a task right after those that wait for the human, or no longer.
pub fn set_pinned(
    shell: &mut Shell,
    task: TaskId,
    on: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    write(shell, &task.clone(), window, cx, move |client| {
        client.pin_task(&task, on)
    });
}

fn write(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> ClientResult<()> + Send + 'static,
) {
    let machine = shell.machine_of(task);
    shell.call_to(machine, window, cx, job, |shell, (), _, cx| {
        shell.store.refresh();
        cx.notify();
    });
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
