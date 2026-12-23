//! The guard of unsaved changes: holding a navigation and asking.

use gpui_kit::*;

use super::loading::enter;
use super::{Pending, dialog};
use crate::app::{Route, Shell};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

/// Whether something typed would be lost by leaving.
pub fn has_unsaved(shell: &Shell, cx: &App) -> bool {
    if let Some(create) = &shell.settings.create {
        return create.touched(cx);
    }
    shell
        .settings
        .detail
        .as_ref()
        .is_some_and(|d| d.config_dirty(cx) || d.prompt_dirty(cx))
}

/// The fields are on screen: on their page, or in the window over the Projects view.
fn in_sight(shell: &Shell) -> bool {
    shell.route == Route::Settings || shell.settings.dialog
}

/// Stops a navigation that would lose unsaved changes, and asks. `true`: stopped.
pub fn hold(shell: &mut Shell, pending: Pending, cx: &mut Context<Shell>) -> bool {
    if !in_sight(shell) || shell.settings.guard.is_some() || !has_unsaved(shell, cx) {
        return false;
    }
    shell.settings.guard = Some(pending);
    cx.notify();
    true
}

fn leave(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(pending) = shell.settings.guard.take() else {
        return;
    };
    shell.settings.create = None;
    dialog::drop_dialog(shell);
    match pending {
        Pending::Route(route) => shell.go(route, window, cx),
        Pending::Project(project) => shell.set_project(project, window, cx),
        Pending::CloseCreate => enter(shell, window, cx),
        Pending::CloseDialog => {}
        Pending::Page(project) => dialog::open_page(shell, project, window, cx),
    }
    cx.notify();
}

/// The "unsaved changes" question, drawn by the shell over the whole window (header
/// included: its navigation is what usually asked to leave).
pub fn guard_overlay(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    (in_sight(shell) && shell.settings.guard.is_some()).then(|| guard_dialog(cx))
}

fn guard_dialog(cx: &mut Context<Shell>) -> AnyElement {
    let close = dialog_close("guard-x", true).on_click(cx.listener(|this, _, _, cx| {
        this.settings.guard = None;
        cx.notify();
    }));
    let panel = modal_panel(480.)
        .child(dialog_title(tr("ui.project.guard_title"), close))
        .child(div().child(tr("ui.project.guard_body")))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .pt_2()
                .child(
                    button("guard-leave", tr("ui.project.guard_leave"), BtnKind::Danger)
                        .on_click(cx.listener(|this, _, window, cx| leave(this, window, cx))),
                )
                .child(
                    button("guard-stay", tr("ui.project.guard_stay"), BtnKind::Primary).on_click(
                        cx.listener(|this, _, _, cx| {
                            this.settings.guard = None;
                            cx.notify();
                        }),
                    ),
                ),
        );
    modal("guard-scrim", panel)
}
