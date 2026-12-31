//! The windows that show one task or one project each, beside the main one. Each has its own
//! [`Shell`], in "task mode" ([`Shell::only`]) or in "project mode" ([`Shell::within`]), and the client of the main window: one cache, one stream of events.

use std::collections::HashMap;

use gpui_kit::*;
use honeypot_core::{ProjectId, TaskId};

use crate::app::Shell;
use crate::service_process::Supervisor;
use crate::store::Store;
use crate::{appearance, window_bar};

type Shown = (AnyWindowHandle, Entity<Shell>);

/// What a window is for.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Of {
    Task(TaskId),
    Project(ProjectId),
}

impl Of {
    /// `None`: the main window.
    fn shell(shell: &Shell) -> Option<Self> {
        let project = || shell.within.clone().map(Self::Project);
        shell.only.clone().map(Self::Task).or_else(project)
    }
}

#[derive(Default)]
struct TaskWindows(HashMap<Of, (AnyWindowHandle, WeakEntity<Shell>)>);

impl Global for TaskWindows {}

/// How far each new window is from the one it was opened from.
const STEP: f32 = 40.;

/// Opens the window of this task, or brings back the one it has.
pub fn show(shell: &Shell, task: &TaskId, window: &Window, cx: &mut Context<Shell>) {
    let store = shell.store.beside(task);
    show_beside(shell, Of::Task(task.clone()), store, window, cx);
}

/// The same for a project: its Board and its tasks.
pub fn show_project(shell: &Shell, project: &ProjectId, window: &Window, cx: &mut Context<Shell>) {
    let store = shell.store.beside_whole();
    show_beside(shell, Of::Project(project.clone()), store, window, cx);
}

fn show_beside(shell: &Shell, of: Of, store: Store, window: &Window, cx: &mut Context<Shell>) {
    let service = shell.service.clone();
    let mut bounds = window.window_bounds().get_bounds();
    bounds.origin += point(px(STEP), px(STEP));
    // The window that asks is being updated: the other one is opened after.
    cx.defer(move |cx| {
        if !bring_back(&of, cx) {
            open(of, store, service, bounds, cx);
        }
    });
}

/// `false`: it has no window.
fn bring_back(of: &Of, cx: &mut App) -> bool {
    let known = cx.default_global::<TaskWindows>().0.get(of);
    let Some((handle, _)) = known.cloned() else {
        return false;
    };
    let shown = handle.update(cx, |_, window, _| window.activate_window());
    shown.is_ok()
}

fn open(of: Of, store: Store, service: Supervisor, bounds: Bounds<Pixels>, cx: &mut App) {
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        app_id: Some("honeypot".to_owned()),
        ..window_bar::window_options()
    };
    // A screen reader says the name the window was made with, until its first picture.
    let title = match &of {
        Of::Task(task) => store.board_task(task).map(|known| known.title.clone()),
        Of::Project(project) => Some(store.project_name(project)),
    };
    if let (Some(bar), Some(title)) = (&mut options.titlebar, title) {
        bar.title = Some(title.into());
    }
    let shown = of.clone();
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| match shown {
            Of::Task(task) => Shell::for_task(task, store, service, window, cx),
            Of::Project(project) => Shell::for_project(project, store, service, window, cx),
        })
    });
    let (handle, shell) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("honeypot-desktop: cannot open a window: {error}");
            return;
        }
    };
    let known = &mut cx.default_global::<TaskWindows>().0;
    known.insert(of.clone(), (handle, shell.downgrade()));
    cx.observe_release(&shell, move |_, cx| {
        let known = &mut cx.default_global::<TaskWindows>().0;
        // It may have been opened again meanwhile.
        if known.get(&of).is_some_and(|(known, _)| *known == handle) {
            known.remove(&of);
        }
    })
    .detach();
    let _ = handle.update(cx, |_, window, cx| {
        appearance::follow(window, cx);
        window.on_window_should_close(cx, crate::may_close_window);
        window.activate_window();
    });
}

/// The windows of the app: the main one first.
pub fn all(cx: &App) -> Vec<Shown> {
    let tasks = cx.try_global::<TaskWindows>().into_iter();
    let tasks = tasks.flat_map(|known| known.0.values());
    let tasks = tasks.filter_map(|(handle, shell)| Some((*handle, shell.upgrade()?)));
    crate::main_shell(cx).into_iter().chain(tasks).collect()
}

/// The same without the one of `shell`, which may be in use.
pub fn others(shell: &Shell, cx: &App) -> Vec<Shown> {
    let tasks = cx.try_global::<TaskWindows>().into_iter();
    let tasks = tasks.flat_map(|known| &known.0);
    let own = Of::shell(shell);
    let tasks = tasks.filter(|(of, _)| own.as_ref() != Some(of));
    let tasks = tasks.filter_map(|(_, (handle, shell))| Some((*handle, shell.upgrade()?)));
    let main = crate::main_shell(cx).filter(|_| !shell.is_main());
    main.into_iter().chain(tasks).collect()
}

/// Does something in the main window, brought to the front, or opened when it was closed.
pub fn in_main(
    cx: &mut App,
    act: impl FnOnce(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) {
    cx.defer(move |cx| {
        crate::show_window(cx);
        let Some((handle, shell)) = crate::main_shell(cx) else {
            return;
        };
        let _ = handle.update(cx, |_, window, cx| {
            shell.update(cx, |shell, cx| act(shell, window, cx));
        });
    });
}

#[cfg(test)]
mod tests;
