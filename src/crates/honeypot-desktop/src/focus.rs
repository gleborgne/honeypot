//! Which part of the window holds the keyboard.

use gpui_kit::*;

/// True while a dialog or a menu of the shell sits over the screen.
pub fn overlay_open(shell: &crate::app::Shell) -> bool {
    shell.palette.open
        || shell.project_menu
        || shell.launch.is_some()
        || (shell.points.open && !shell.points.docked())
        || shell.new_task.is_open()
        || shell.remove_project.is_some()
        || shell.close_task.is_some()
        || shell.code_changed.is_some()
        || shell.lightbox.is_some()
        || shell.delete_task.is_some()
        || shell.open_menu.is_some()
        || shell.thread.leaving.is_some()
        || shell.thread.quitting.is_some()
        || shell.cockpit.life.confirm.is_some()
}

/// Gives the keyboard focus to a screen root with its own shortcuts (DESIGN.md "Focus and
/// keyboard"), through `Shell::claim_focus`. Also takes it back from the root of another
/// screen, left focused by a route change. Never while a dialog is open, never from a field.
pub fn claim_focus(
    shell: &crate::app::Shell,
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if overlay_open(shell) {
        return;
    }
    let screens = [
        &shell.cockpit.focus,
        &shell.thread.focus,
        &shell.review.focus,
        shell.review.changes_focus(),
        &shell.queue.heading,
    ];
    // A part of this screen (the changes of the review) keeps the focus it has.
    let stale = window.focused(cx).is_some_and(|focused| {
        !handle.contains(&focused, window) && screens.iter().any(|s| **s == focused)
    });
    if stale {
        window.focus(handle, cx);
    } else {
        shell.claim_focus(handle, window, cx);
    }
}
