//! "Answer something else": the field of a question that offers answers, folded until it is asked
//! for. It is the same field as on the other cards of the question: its words follow.

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::RequestId;

use crate::app::Shell;
use honeypot_client::*;

impl super::DecisionsState {
    /// The field of this question is open.
    pub fn is_replying(&self, id: &str) -> bool {
        self.replying.contains_key(id)
    }

    pub fn reply(&self, id: &str) -> Option<Entity<InputState>> {
        self.replies.get(id).cloned()
    }
}

/// Opens the field with the keyboard in it, or folds it. Its words are kept.
pub fn toggle_reply(
    shell: &mut Shell,
    request: &RequestId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let key = request.to_string();
    if shell.decisions.replying.remove(&key).is_some() {
        shell.thread.focus.focus(window, cx);
    } else {
        let input = shell.decisions.reply_input(request, window, cx);
        input.focus_handle(cx).focus(window, cx);
        let to = request.clone();
        let enter = cx.subscribe_in(
            &input,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    send_reply(shell, &to, window, cx);
                }
            },
        );
        shell.decisions.replying.insert(key, enter);
    }
    cx.notify();
}

/// Sends the words typed in the field. Empty, nothing leaves.
pub fn send_reply(
    shell: &mut Shell,
    request: &RequestId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let input = shell.decisions.reply(&request.to_string());
    let text = input.map(|input| input.read(cx).value().trim().to_owned());
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        super::answer(shell, request, Answer::Reply(text), window, cx);
    }
}
