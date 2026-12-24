//! The two questions of the page: before opening Tailscale, and before cutting a phone off.

use gpui_kit::*;
use honeypot_core::mobile::MobileChannel;

use super::named;
use super::requests::{revoke, set_channel};
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;

/// Esc: closes the question on screen. `true` when there was one.
pub fn close_dialog(shell: &mut Shell) -> bool {
    std::mem::take(&mut shell.phones.confirm_tailscale) | shell.phones.revoke.take().is_some()
}

pub fn dialogs(shell: &Shell, cx: &mut Context<Shell>) -> Option<AnyElement> {
    if shell.phones.confirm_tailscale {
        let yes = button(
            "phones-confirm-yes",
            tr("phones.confirm.yes"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|shell, _, window, cx| {
            shell.phones.confirm_tailscale = false;
            set_channel(shell, window, cx, MobileChannel::Tailscale, true);
        }));
        return Some(question(
            "phones-confirm",
            tr("phones.confirm.title"),
            tr("phones.confirm.body"),
            tr("phones.confirm.no"),
            yes,
            cx,
        ));
    }
    let device = shell.phones.revoke.clone()?;
    let id = device.id.clone();
    let yes = button(
        "phones-revoke-yes",
        tr("phones.revoke.yes"),
        BtnKind::Danger,
    )
    .on_click(cx.listener(move |shell, _, window, cx| {
        shell.phones.revoke = None;
        revoke(shell, window, cx, id.clone());
    }));
    Some(question(
        "phones-revoke",
        named("phones.revoke.title", &device.name),
        tr("phones.revoke.body"),
        tr("phones.revoke.no"),
        yes,
        cx,
    ))
}

fn question(
    id: &'static str,
    title: SharedString,
    body: SharedString,
    no: SharedString,
    yes: Stateful<Div>,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let x = dialog_close(SharedString::from(format!("{id}-close")), true).on_click(cx.listener(
        |shell, _, _, cx| {
            close_dialog(shell);
            cx.notify();
        },
    ));
    let no = button(
        SharedString::from(format!("{id}-no")),
        no,
        BtnKind::Secondary,
    )
    .on_click(cx.listener(|shell, _, _, cx| {
        close_dialog(shell);
        cx.notify();
    }));
    let panel = modal_panel(460.)
        .child(dialog_title(title, x))
        .child(div().child(body))
        .child(div().flex().justify_end().gap_2().child(no).child(yes));
    modal(id, panel)
}
