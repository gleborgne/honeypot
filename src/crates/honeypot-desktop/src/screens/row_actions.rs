//! The small icons of a task, in the head of its preview: what can be done without opening it.
//! Which ones is worked out in `honeypot_view::row_actions`.

use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::*;

use super::{close_task, delete_task, task_tools};
use crate::app::Shell;
use crate::screens::launch::LaunchDialog;
use crate::screens::pickers::{Menu, below, menu_box, menu_row, menu_title, toggle};
use honeypot_client::{ClientResult, ControlAction, ServiceClient};
use honeypot_core::TaskId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_view::board::Row;
use honeypot_view::row_actions::{RowAction, SNOOZE_HOURS, aside_action, pin_action};

/// Adds a point to the task.
pub fn point(row: &Row, cx: &mut Context<Shell>) -> Stateful<Div> {
    let id = row.task.id.clone();
    small(row, "point", AppIcon::AddPoint, "ui.points.add").on_click(cx.listener(
        move |this, _, w, cx| {
            cx.stop_propagation();
            super::points::note_at(this, Some(id.clone()), None, w, cx)
        },
    ))
}

/// An action in the head of the preview of a task.
pub fn in_head(shell: &Shell, row: &Row, action: RowAction, cx: &mut Context<Shell>) -> AnyElement {
    if action == RowAction::Snooze {
        // The preview stays for its menu.
        let icon = small(row, "aside", AppIcon::Snooze, "ui.icons.snooze");
        return snooze(shell, &row.task.id, false, icon, cx).into_any_element();
    }
    task_tools::closing(action_icon(row, action, cx), cx).into_any_element()
}

/// The menu of "put aside" goes over the edge of the preview: the preview waits for its end.
pub fn is_snoozing(shell: &Shell) -> bool {
    matches!(shell.open_menu, Some(Menu::Snooze(_)))
}

/// Says on its card that a task is pinned, and lets it go.
pub fn unpin_icon(shell: &Shell, row: &Row, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let action = pin_action(row).filter(|action| *action == RowAction::Unpin)?;
    let answers = shell.store.silent_place(&row.task.id).is_none();
    answers.then(|| action_icon(row, action, cx))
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
                task_tools::hide(this, cx);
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
