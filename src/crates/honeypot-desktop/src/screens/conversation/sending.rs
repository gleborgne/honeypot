//! A message on its way: it leaves the field at once and shows above it until the service has it.
//! When it is refused, its words and its pictures come back in the field.

use std::sync::Arc;

use gpui_kit::*;

use super::{Composer, WriteTo};
use crate::app::Shell;
use honeypot_client::{ClientResult, ImageAttachment, OutgoingMessage, ServiceClient};
use honeypot_core::MachineId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};

/// Lines shown of the message that leaves.
const LINES: usize = 3;

pub(super) struct Leaving {
    text: String,
    images: Vec<ImageAttachment>,
    previews: Vec<Arc<Image>>,
}

impl Composer {
    /// A message is on its way: the next one waits, so that they arrive in order.
    pub fn is_sending(&self) -> bool {
        self.leaving.is_some()
    }

    pub fn sending_text(&self) -> Option<String> {
        self.leaving.as_ref().map(|message| message.text.clone())
    }

    fn leave(&mut self, text: String, window: &mut Window, cx: &mut Context<Shell>) {
        self.leaving = Some(Leaving {
            text,
            images: std::mem::take(&mut self.images),
            previews: std::mem::take(&mut self.previews),
        });
        self.clear(window, cx);
    }

    /// Puts back what was refused, before what was written since.
    fn come_back(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        let Some(mut back) = self.leaving.take() else {
            return;
        };
        back.images.append(&mut self.images);
        back.previews.append(&mut self.previews);
        (self.images, self.previews) = (back.images, back.previews);
        let since = self.input.read(cx).value().trim().to_owned();
        let parts = [back.text, since];
        let parts: Vec<&str> = (parts.iter().map(String::as_str))
            .filter(|part| !part.is_empty())
            .collect();
        let text = parts.join("\n\n");
        self.input
            .update(cx, |input, cx| input.set_value(text, window, cx));
    }

    /// The message on its way, drawn like one of yours but pale.
    pub(super) fn leaving_view(&self, id: &'static str) -> Option<Div> {
        let leaving = self.leaving.as_ref()?;
        let text = (!leaving.text.is_empty()).then(|| {
            div()
                .max_w(relative(0.8))
                .px_3()
                .py_2()
                .rounded(theme::radius())
                .bg(c(theme::SURFACE_SOFT))
                .text_color(c(theme::TEXT_SUBTLE))
                .line_clamp(LINES)
                .child(leaving.text.clone())
        });
        let state = div()
            .flex()
            .items_center()
            .gap_1p5()
            .text_size(theme::text_meta())
            .text_color(c(theme::TEXT_SUBTLE))
            .child(spinner(SharedString::from(format!("{id}-leaving"))))
            .child(tr("ui.thread.sending"));
        Some(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap_1()
                .children(text)
                .child(state),
        )
    }
}

/// Sends what a box holds: `message` was read from it. The field is free at once.
pub fn deliver<T: Send + 'static>(
    shell: &mut Shell,
    to: WriteTo,
    machine: Option<MachineId>,
    message: OutgoingMessage,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, OutgoingMessage) -> ClientResult<T> + Send + 'static,
) {
    deliver_then(
        shell,
        to,
        machine,
        message,
        window,
        cx,
        job,
        |_, _, _, _| {},
    );
}

/// [`deliver`], then `done` with what the service answered.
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
    composer.leave(message.text.clone(), window, cx);
    cx.notify();
    let refused = to.clone();
    shell.call_or(
        machine,
        window,
        cx,
        move |client| job(client, message),
        move |shell, answer, window, cx| {
            if let Some(composer) = to.composer(shell) {
                composer.leaving = None;
            }
            done(shell, answer, window, cx);
        },
        move |shell, window, cx| {
            if let Some(composer) = refused.composer(shell) {
                composer.come_back(window, cx);
            }
        },
    );
}
