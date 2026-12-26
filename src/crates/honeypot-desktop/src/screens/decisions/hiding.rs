//! "Hide this alert", with a few seconds to take it back. The service cannot give an alert back,
//! so it only hears of it once that time is over.

use std::collections::HashSet;
use std::time::Instant;

use gpui_kit::*;
use honeypot_core::RequestId;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_view::undo::{KEPT, Undo};

#[derive(Default)]
pub(super) struct Hiding {
    last: Undo<RequestId>,
    /// Sent to the service: they leave the list with its next answer.
    sent: HashSet<RequestId>,
}

impl super::DecisionsState {
    pub fn is_hidden(&self, alert: &RequestId) -> bool {
        self.can_show_again(alert) || self.hiding.sent.contains(alert)
    }

    /// "Undo" still works for this alert.
    pub fn can_show_again(&self, alert: &RequestId) -> bool {
        self.hiding.last.current() == Some(alert)
    }
}

pub fn hide_alert(
    shell: &mut Shell,
    alert: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let hiding = &mut shell.decisions.hiding;
    let before = hiding.last.start(alert.id.clone(), Instant::now());
    send(shell, before, window, cx);
    cx.spawn_in(window, async move |this, cx| {
        cx.background_executor().timer(KEPT).await;
        let _ = this.update_in(cx, |shell, window, cx| {
            let due = shell.decisions.hiding.last.due(Instant::now());
            send(shell, due, window, cx);
        });
    })
    .detach();
    cx.notify();
}

pub fn show_again(shell: &mut Shell, cx: &mut Context<Shell>) {
    let _ = shell.decisions.hiding.last.undo();
    cx.notify();
}

fn send(shell: &mut Shell, alert: Option<RequestId>, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(alert) = alert else {
        return;
    };
    shell.decisions.hiding.sent.insert(alert.clone());
    let asked = alert.clone();
    shell.call_to(
        shell.machine_asking(&alert),
        window,
        cx,
        move |client| Ok(client.dismiss_alert(&asked)),
        move |shell, result, _, cx| {
            // Refused: it is not hidden, and the banner says why.
            if result.is_err() {
                shell.decisions.hiding.sent.remove(&alert);
            }
            shell.store.acted(result);
            cx.notify();
        },
    );
    cx.notify();
}

/// An alert that comes back has another id, or the same: what left the list is forgotten.
pub(super) fn prune(shell: &mut Shell) {
    let inbox = &shell.store.inbox;
    let sent = &mut shell.decisions.hiding.sent;
    sent.retain(|alert| inbox.iter().any(|decision| decision.id == *alert));
}
