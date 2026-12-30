//! The windows that show one task each, beside the main one. Each has its own [`Shell`], in "task
//! mode" ([`Shell::only`]), and the client of the main window: one cache, one stream of events.

use std::collections::HashMap;

use gpui_kit::*;
use honeypot_core::TaskId;

use crate::app::Shell;
use crate::service_process::Supervisor;
use crate::store::Store;
use crate::{appearance, window_bar};

type Shown = (AnyWindowHandle, Entity<Shell>);

#[derive(Default)]
struct TaskWindows(HashMap<TaskId, (AnyWindowHandle, WeakEntity<Shell>)>);

impl Global for TaskWindows {}

/// How far each new window is from the one it was opened from.
const STEP: f32 = 40.;

/// Opens the window of this task, or brings back the one it has.
pub fn show(shell: &Shell, task: &TaskId, window: &Window, cx: &mut Context<Shell>) {
    let store = shell.store.beside(task);
    let (service, task) = (shell.service.clone(), task.clone());
    let mut bounds = window.window_bounds().get_bounds();
    bounds.origin += point(px(STEP), px(STEP));
    // The window that asks is being updated: the other one is opened after.
    cx.defer(move |cx| {
        if !bring_back(&task, cx) {
            open(task, store, service, bounds, cx);
        }
    });
}

/// `false`: this task has no window.
fn bring_back(task: &TaskId, cx: &mut App) -> bool {
    let known = cx.default_global::<TaskWindows>().0.get(task);
    let Some((handle, _)) = known.cloned() else {
        return false;
    };
    let shown = handle.update(cx, |_, window, _| window.activate_window());
    shown.is_ok()
}

fn open(task: TaskId, store: Store, service: Supervisor, bounds: Bounds<Pixels>, cx: &mut App) {
    let mut options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        app_id: Some("honeypot".to_owned()),
        ..window_bar::window_options()
    };
    // A screen reader says the name the window was made with, until its first picture.
    if let (Some(bar), Some(known)) = (&mut options.titlebar, store.board_task(&task)) {
        bar.title = Some(known.title.clone().into());
    }
    let of = task.clone();
    let opened = gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| Shell::for_task(of, store, service, window, cx))
    });
    let (handle, shell) = match opened {
        Ok(opened) => opened,
        Err(error) => {
            eprintln!("honeypot-desktop: cannot open the window of a task: {error}");
            return;
        }
    };
    let known = &mut cx.default_global::<TaskWindows>().0;
    known.insert(task.clone(), (handle, shell.downgrade()));
    cx.observe_release(&shell, move |_, cx| {
        let known = &mut cx.default_global::<TaskWindows>().0;
        // It may have been opened again meanwhile.
        if known.get(&task).is_some_and(|(of, _)| *of == handle) {
            known.remove(&task);
        }
    })
    .detach();
    let _ = handle.update(cx, |_, window, cx| {
        appearance::follow(window, cx);
        window.on_window_should_close(cx, crate::may_close_window);
        window.activate_window();
    });
}

/// The windows that show tasks: the main one first.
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
    let tasks = tasks.filter(|(task, _)| shell.only.as_ref() != Some(task));
    let tasks = tasks.filter_map(|(_, (handle, shell))| Some((*handle, shell.upgrade()?)));
    let main = crate::main_shell(cx).filter(|_| shell.only.is_some());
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
