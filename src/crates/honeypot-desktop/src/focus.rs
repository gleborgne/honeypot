//! Which part of the window holds the keyboard.

use gpui_kit::*;
use honeypot_ui::layers;

/// True while a dialog or a menu sits over the screen. The dialogs say so themselves
/// (`honeypot_ui::layers`).
pub fn overlay_open(shell: &crate::app::Shell, window: &Window, cx: &App) -> bool {
    shell.project_menu || shell.open_menu.is_some() || layers::is_open(window, cx)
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
    if overlay_open(shell, window, cx) {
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
