//! The dialogs of the Machines page. Adding a machine is in `add.rs`; its name and its removal
//! are here.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::MachineId;

use super::add;
use crate::app::Shell;
use crate::machines;
use crate::screens::project_form::{set_text, text_input};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

pub enum Dialog {
    Add(add::Form),
    Rename {
        id: MachineId,
        name: Entity<InputState>,
        error: Option<SharedString>,
    },
    Remove {
        id: MachineId,
        name: String,
    },
}

pub(super) fn rename(
    shell: &mut Shell,
    id: MachineId,
    called: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let name = text_input(tr("ui.machines.add.name"), window, cx);
    set_text(&name, called, window, cx);
    cx.subscribe_in(
        &name,
        window,
        |shell: &mut Shell, _, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                confirm(shell, window, cx);
            }
        },
    )
    .detach();
    name.update(cx, |input, cx| input.focus(window, cx));
    shell.machines.dialog = Some(Dialog::Rename {
        id,
        name,
        error: None,
    });
    cx.notify();
}

pub(super) fn remove(shell: &mut Shell, id: MachineId, name: String, cx: &mut Context<Shell>) {
    shell.machines.dialog = Some(Dialog::Remove { id, name });
    cx.notify();
}

/// Esc.
pub fn close_dialog(shell: &mut Shell) -> bool {
    shell.machines.dialog.take().is_some()
}

fn confirm(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match &mut shell.machines.dialog {
        Some(Dialog::Rename { id, name, error }) => {
            let called = name.read(cx).value().trim().to_owned();
            if called.is_empty() {
                *error = Some(tr("ui.machines.page.name_empty"));
                cx.notify();
                return;
            }
            machines::rename(id, &called);
        }
        Some(Dialog::Remove { id, .. }) => {
            let id = id.clone();
            // Its open task leaves the screen with it.
            if shell.open_machine().as_ref() == Some(&id) {
                shell.cockpit.selected = None;
            }
            machines::remove(&id);
            shell.store.forget_machine(&id);
        }
        Some(Dialog::Add(_)) | None => return,
    }
    shell.machines.dialog = None;
    shell.reload_live(window, cx);
}

pub fn render_dialog(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let (title, body, action, kind) = match shell.machines.dialog.as_ref()? {
        Dialog::Add(form) => return Some(add::render(form, cx)),
        Dialog::Rename { name, error, .. } => {
            let error = error.clone();
            let body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_label(tr("ui.machines.add.name")))
                .child(Input::new(name))
                .children(error.map(|text| div().text_color(c(theme::DANGER)).child(text)));
            let title = tr("ui.machines.page.rename");
            (
                title,
                body,
                "ui.machines.page.rename_save",
                BtnKind::Primary,
            )
        }
        Dialog::Remove { name, .. } => (
            trf("ui.machines.page.remove_title", &[("name", name.clone())]),
            div().child(tr("ui.machines.page.remove_help")),
            "ui.machines.page.remove_yes",
            BtnKind::Danger,
        ),
    };
    let go = button("machine-dialog-go", tr(action), kind)
        .on_click(cx.listener(|shell, _, window, cx| confirm(shell, window, cx)));
    let panel = modal_panel(480.)
        .child(dialog_title(title, close_button(cx)))
        .child(body)
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(cancel_button(cx))
                .child(go),
        );
    Some(modal("machine-dialog", panel))
}

pub(super) fn close_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    dialog_close("machine-dialog-x", true).on_click(cx.listener(|shell, _, _, cx| {
        close_dialog(shell);
        cx.notify();
    }))
}

pub(super) fn cancel_button(cx: &mut Context<Shell>) -> Stateful<Div> {
    button(
        "machine-dialog-cancel",
        tr("ui.machines.page.cancel"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        close_dialog(shell);
        cx.notify();
    }))
}
