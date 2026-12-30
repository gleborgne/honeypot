//! What a line of the command palette does. A result only opens something. An action is the one of
//! the button that already exists, with its confirmation.

use gpui_kit::*;
use honeypot_core::{RequestId, TaskId};

use super::{Listed, close};
use crate::app::{NavTarget, Route, Shell};
use crate::screens::launch::LaunchDialog;
use crate::screens::{
    agents, close_task, decision_queue, decisions, delete_task, lifecycle, machine_filter,
    new_task, points, row_actions, task_filter, thread,
};
use honeypot_client::{ControlAction, Decision, TaskPlace};
use honeypot_ui::i18n::tr;
use honeypot_ui::layers;
use honeypot_view::palette_commands::{Command, Line, Page, anywhere, of_task};
use honeypot_view::quick_open::Target;
use honeypot_view::row_actions::{RowAction, aside_action};
use honeypot_view::tabs::Tab;

/// The task on screen.
fn open_task(shell: &Shell) -> Option<TaskId> {
    match &shell.route {
        Route::Thread | Route::Cockpit => shell.cockpit.selected.clone(),
        Route::Review(task) => Some(task.clone()),
        _ => None,
    }
}

/// The request the human answers first on this task, as its card shows it, and whether the task is
/// put aside or taken back.
fn standing_of(shell: &Shell, task: &TaskId) -> (Option<Decision>, Option<RowAction>) {
    let board = task_filter::board_of(shell, None);
    let row = board.find(task);
    (
        row.and_then(|row| row.decision.clone()),
        row.and_then(aside_action),
    )
}

/// The folders where the task works, when they were read for this one.
fn places<'a>(shell: &'a Shell, task: &TaskId) -> &'a [TaskPlace] {
    if shell.cockpit.selected.as_ref() == Some(task) {
        shell.thread.places()
    } else {
        &[]
    }
}

/// The actions of the open task, then the ones of the app; and what the first ones are about.
pub(super) fn lines(shell: &Shell, cx: &App) -> (Option<(TaskId, Option<RequestId>)>, Vec<Line>) {
    let mut lines = Vec::new();
    let task = open_task(shell).and_then(|id| shell.store.board_task(&id));
    let about = task.map(|task| {
        let (decision, aside) = standing_of(shell, &task.id);
        let places = places(shell, &task.id);
        for command in of_task(task, decision.as_ref(), aside, places) {
            // Its folders are not on this computer.
            let folder = matches!(command, Command::Ide(_) | Command::Terminal(_));
            if folder && !shell.store.is_here(&task.id) {
                continue;
            }
            let label = match (&command, &decision) {
                (Command::Answer(choice), Some(decision)) => {
                    decisions::choice_label(decision, *choice).to_string()
                }
                _ => command.label(),
            };
            let scope = match &command {
                Command::Ide(path) | Command::Terminal(path) if places.len() > 1 => {
                    let place = places.iter().find(|place| &place.path == path);
                    place.map_or_else(|| path.clone(), |place| place.name.clone())
                }
                _ => task.title.clone(),
            };
            lines.push(Line {
                command,
                label,
                scope,
            });
        }
        (task.id.clone(), decision.map(|decision| decision.id))
    });
    for command in anywhere(
        is_filtered(shell),
        decision_queue::waiting(shell),
        &crate::appearance::chosen(cx),
    ) {
        let scope = match &command {
            Command::Theme(_) => "ui.palette.scope.look",
            Command::Go(Page::Board | Page::Thread | Page::Projects) => "ui.palette.scope.go",
            Command::Go(_) => "ui.palette.scope.config",
            _ => "ui.palette.scope.tasks",
        };
        lines.push(Line {
            label: command.label(),
            scope: tr(scope).to_string(),
            command,
        });
    }
    (about, lines)
}

/// In the Configuration the project is the one being edited, not a filter. A visit of the requests
/// keeps the filter it started with, and puts it back.
fn is_filtered(shell: &Shell) -> bool {
    let by_project = shell.project.is_some() || shell.group.is_some();
    let by_machine = machine_filter::is_on(shell);
    let free = !NavTarget::of(&shell.route).has_own_project() && !shell.queue.is_open();
    free && (by_project || by_machine || shell.filter.is_on())
}

/// Runs the line at this place of the list.
pub(super) fn chosen(shell: &mut Shell, at: usize, window: &mut Window, cx: &mut Context<Shell>) {
    match &shell.palette.listed {
        Listed::Results(results) => {
            let Some(found) = results.found.get(at) else {
                return;
            };
            let target = found.entry.target.clone();
            // The keyboard goes to the screen that opens, not to a field of the one left.
            leave(shell, window, cx);
            show(shell, target, window, cx);
        }
        Listed::Actions(lines) => {
            let Some(command) = lines.get(at).map(|line| line.command.clone()) else {
                return;
            };
            if matches!(command, Command::Go(_) | Command::StartQueue(_)) {
                leave(shell, window, cx);
            }
            close(shell, cx);
            run(shell, command, window, cx);
        }
    }
    cx.notify();
}

/// Closes the palette for another screen.
fn leave(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    layers::forget(window, cx);
    shell.take_focus(None, window, cx);
    close(shell, cx);
}

fn show(shell: &mut Shell, target: Target, window: &mut Window, cx: &mut Context<Shell>) {
    // The window of a task keeps what is about it.
    let here = match &target {
        Target::Task(task) | Target::Document { task, .. } => !shell.is_elsewhere(task),
        _ => shell.only.is_none(),
    };
    if !here {
        shell.hand_over(cx, move |main, window, cx| show(main, target, window, cx));
        return;
    }
    match target {
        Target::Task(task) => shell.open_task(&task, window, cx),
        Target::Document { task, name } => {
            shell.open_task(&task, window, cx);
            if shell.route == Route::Thread {
                thread::open_tab(shell, Tab::Document(name), cx);
            }
        }
        Target::Project(_) | Target::Group(_) => {
            // Unsaved settings may hold the human where they are.
            shell.go(Route::Board, window, cx);
            if shell.route != Route::Board {
                return;
            }
            // Words left in the filter would hide tasks of what was just asked for.
            shell.filter.write("", window, cx);
            match target {
                Target::Project(id) => shell.set_project(Some(id), window, cx),
                Target::Group(id) => shell.set_group(id, window, cx),
                _ => {}
            }
        }
        Target::Agent { name, project } => agents::open_named(shell, name, project, window, cx),
    }
}

fn run(shell: &mut Shell, command: Command, window: &mut Window, cx: &mut Context<Shell>) {
    match command {
        Command::ClearFilters => task_filter::clear_all(shell, window, cx),
        Command::StartQueue(_) => {
            if !shell.hand_over(cx, decision_queue::start) {
                decision_queue::start(shell, window, cx);
            }
        }
        Command::NewTask => new_task::open(shell, window, cx),
        Command::Theme(theme) => crate::appearance::choose(theme, window, cx),
        Command::Go(page) => shell.go(route(page), window, cx),
        command => run_on_task(shell, command, window, cx),
    }
}

fn run_on_task(shell: &mut Shell, command: Command, window: &mut Window, cx: &mut Context<Shell>) {
    let Some((id, request)) = shell.palette.about.clone() else {
        return;
    };
    let (decision, aside) = standing_of(shell, &id);
    let Some(task) = shell.store.board_task(&id) else {
        return;
    };
    // The task may have moved on since the list was drawn: only what still holds is done.
    if !of_task(task, decision.as_ref(), aside, places(shell, &id)).contains(&command) {
        return;
    }
    let title = task.title.clone();
    let project = close_task::project_of(task);
    let execution = task.latest_execution.clone();
    match command {
        Command::Answer(choice) => {
            if let Some(decision) = decision.filter(|d| Some(&d.id) == request.as_ref()) {
                decisions::run_choice(shell, &decision, choice, window, cx);
            }
        }
        Command::Row(RowAction::Launch | RowAction::Relaunch) => {
            shell.launch = Some(LaunchDialog::for_task(&id, &shell.store));
        }
        Command::Row(action @ (RowAction::Resume | RowAction::Pause)) => {
            let Some(execution) = execution else { return };
            let action = match action {
                RowAction::Pause => ControlAction::Pause,
                _ => ControlAction::Resume,
            };
            shell.call_to(
                shell.machine_of(&id),
                window,
                cx,
                move |client| client.control(&execution, action),
                |shell, _, _, cx| {
                    shell.store.refresh();
                    cx.notify();
                },
            );
        }
        Command::Row(RowAction::Close) => {
            close_task::ask(shell, &project, &id, &title, window, cx);
        }
        Command::Row(RowAction::Reopen) => close_task::reopen(shell, project, id, window, cx),
        Command::Snooze(hours) => row_actions::set_aside(shell, id, Some(hours), window, cx),
        // Offered as `Command::Snooze`, with its time.
        Command::Row(RowAction::Snooze) => {}
        Command::Row(RowAction::Unsnooze) => row_actions::set_aside(shell, id, None, window, cx),
        Command::Row(action @ (RowAction::Pin | RowAction::Unpin)) => {
            row_actions::set_pinned(shell, id, action == RowAction::Pin, window, cx);
        }
        Command::Row(RowAction::Delete) => delete_task::ask(shell, &id, &title, window, cx),
        Command::AddPoint => points::note_at(shell, Some(id), None, window, cx),
        Command::Ide(path) => {
            lifecycle::open_result(shell, crate::opener::open_in_ide(&path));
        }
        Command::Terminal(path) => {
            lifecycle::open_result(shell, crate::opener::open_terminal(&path));
        }
        Command::ClearFilters
        | Command::StartQueue(_)
        | Command::NewTask
        | Command::Theme(_)
        | Command::Go(_) => {}
    }
}

fn route(page: Page) -> Route {
    match page {
        Page::Board => Route::Board,
        Page::Thread => Route::Thread,
        Page::Projects => Route::Projects,
        Page::Settings => Route::Settings,
        Page::Agents => Route::Agents,
        Page::Roles => Route::Roles,
        Page::Orchestrations => Route::Orchestrations,
        Page::Chats => Route::Chats,
        Page::Accounts => Route::Accounts,
        Page::Machine => Route::GlobalSettings,
        Page::Shortcuts => Route::Shortcuts,
        Page::Appearance => Route::Appearance,
        Page::Concierge => Route::Concierge,
    }
}
