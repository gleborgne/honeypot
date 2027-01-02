//! The message that starts a new agent: its page waits for that agent, so the words stay in the
//! field, greyed, until the service has them. In a conversation that is there already, a message
//! shows at once (`leaving.rs`).

use gpui_kit::*;

use super::{Composer, WriteTo};
use crate::app::Shell;
use crate::dictation;
use honeypot_client::{ClientResult, OutgoingMessage, ServiceClient};
use honeypot_core::MachineId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_view::message_box::after_sending;

pub(super) struct Sending {
    /// The field as it was.
    text: SharedString,
    images: usize,
    /// The human was writing in the field: they go on there.
    keyboard: bool,
}

impl Composer {
    /// A message is on its way: nothing is added to it, and the next one waits.
    pub fn is_sending(&self) -> bool {
        self.sending.is_some()
    }

    pub fn sending_text(&self) -> Option<String> {
        let sending = self.sending.as_ref()?;
        Some(sending.text.trim().to_owned())
    }

    /// A button of the box: off while a message is on its way.
    pub(super) fn while_free(
        &self,
        button: Stateful<Div>,
        cx: &mut Context<Shell>,
        to: &WriteTo,
        act: impl Fn(&WriteTo, &mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    ) -> Stateful<Div> {
        if self.is_sending() {
            return disabled(button);
        }
        let to = to.clone();
        button.on_click(cx.listener(move |shell, _, window, cx| act(&to, shell, window, cx)))
    }

    /// `side`: that of a large button, else a small one.
    pub(super) fn microphone(
        &self,
        id: &'static str,
        side: Option<Pixels>,
        cx: &mut Context<Shell>,
    ) -> Stateful<Div> {
        let id = SharedString::from(format!("{id}-dictate"));
        let (field, start) = (self.input.clone(), tr("ui.dictation.start"));
        match side {
            Some(side) if self.is_sending() => {
                disabled(square_button(id, AppIcon::Mic, vec![start], SquareKind::Ghost).size(side))
            }
            None if self.is_sending() => {
                disabled(icon_button(id, AppIcon::Mic, start, IconBtnKind::Ghost))
            }
            Some(side) => dictation::large_button(id, field, side, cx),
            None => dictation::button(id, field, cx),
        }
    }

    fn leaves(&mut self, window: &Window, cx: &mut Context<Shell>) {
        self.commands.close();
        self.sending = Some(Sending {
            text: self.input.read(cx).value(),
            images: self.images.len(),
            keyboard: self.input.focus_handle(cx).is_focused(window),
        });
    }

    /// The service answered. `taken`: it has the message, which leaves the field.
    fn answered(&mut self, taken: bool, window: &mut Window, cx: &mut Context<Shell>) {
        let Some(sent) = self.sending.take() else {
            return;
        };
        if taken {
            // A page may have written in the field meanwhile: only what was sent goes.
            let now = self.input.read(cx).value();
            let left = after_sending(&now, &sent.text).to_owned();
            self.images.drain(..sent.images.min(self.images.len()));
            self.previews.drain(..sent.images.min(self.previews.len()));
            self.input
                .update(cx, |input, cx| input.set_value(left, window, cx));
        }
        let nobody = window.focused(cx).is_none();
        if sent.keyboard && (nobody || self.input.focus_handle(cx).is_focused(window)) {
            self.input.update(cx, |input, cx| input.focus(window, cx));
        }
    }
}

/// The send button of a message on its way.
pub(super) fn turning(button: Stateful<Div>, id: &'static str) -> Stateful<Div> {
    disabled_primary(button)
        .aria_label(tr("ui.thread.sending"))
        .child(spinner(SharedString::from(format!("{id}-sending"))))
}

/// Sends what a box holds: `message` was read from it. The field is greyed until the service
/// answers, then `done` has what it said.
#[allow(clippy::too_many_arguments)]
pub fn deliver_then<T: Send + 'static>(
    shell: &mut Shell,
    to: WriteTo,
    machine: Option<MachineId>,
    message: OutgoingMessage,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, OutgoingMessage) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let Some(composer) = to.composer(shell) else {
        return;
    };
    if composer.is_sending() {
        return;
    }
    composer.leaves(window, cx);
    cx.notify();
    let refused = to.clone();
    shell.call_or(
        machine,
        window,
        cx,
        move |client| job(client, message),
        move |shell, answer, window, cx| {
            if let Some(composer) = to.composer(shell) {
                composer.answered(true, window, cx);
            }
            done(shell, answer, window, cx);
        },
        move |shell, window, cx| {
            if let Some(composer) = refused.composer(shell) {
                composer.answered(false, window, cx);
            }
        },
    );
}
