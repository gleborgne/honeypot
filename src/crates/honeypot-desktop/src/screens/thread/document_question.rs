//! A question of the human about a decision a document asks for: what they need to know before they
//! choose. It leaves for the author of the document; the decision stays open.

use std::sync::Arc;

use gpui_kit::component::input::TextareaState;
use gpui_kit::*;

use super::document_answers::{
    answering, failure, not_sent, send_keys, small, words_box, words_field, written,
};
use super::document_state::shown;
use crate::app::Shell;
use crate::screens::cut_notice::{open_is_quiet, writing};
use crate::screens::description::spawn_on;
use honeypot_client::ReactionKind;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;
use honeypot_view::documents::{QuestionCard, confirmed, reaction};
use honeypot_view::tabs::Tab;

#[derive(Default)]
pub struct Asking {
    open: bool,
    words: Option<Entity<TextareaState>>,
    sending: bool,
    failed: Option<String>,
    /// "Your question went to Dev".
    said: Option<String>,
}

impl Asking {
    pub(super) fn has_words(&self, cx: &App) -> bool {
        self.words.as_ref().is_some_and(|words| written(words, cx))
    }
}

/// Beside the choices.
pub(super) fn ask_button(
    tab: &Tab,
    card: &QuestionCard,
    cut: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let button = low(button_with_icon(
        SharedString::from(format!("ask-about-{}", card.id)),
        AppIcon::Question,
        tr("ui.document.question.ask"),
        BtnKind::Ghost,
    ));
    let (tab, card) = (tab.clone(), card.clone());
    writing(button, cut, cx, move |shell, window, cx| {
        open(shell, &tab, &card, window, cx);
    })
}

fn open(
    shell: &mut Shell,
    tab: &Tab,
    card: &QuestionCard,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let known = answering(shell, tab, &card.id).asking.words.clone();
    let words = known.unwrap_or_else(|| {
        let (tab, card) = (tab.clone(), card.clone());
        words_field(
            tr("ui.document.question.ask_hint"),
            window,
            cx,
            move |shell, window, cx| send(shell, &tab, &card, window, cx),
        )
    });
    words.read(cx).focus_handle(cx).focus(window, cx);
    let state = &mut answering(shell, tab, &card.id).asking;
    state.words = Some(words);
    state.open = true;
    state.failed = None;
    state.said = None;
    cx.notify();
}

fn send(
    shell: &mut Shell,
    tab: &Tab,
    card: &QuestionCard,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (Some(task), Tab::Document(name)) = (shell.thread.task.clone(), tab) else {
        return;
    };
    let version = shown(shell, tab).map(|detail| detail.shown_version);
    let Some(version) = version.filter(|_| !open_is_quiet(shell)) else {
        return;
    };
    let state = &mut answering(shell, tab, &card.id).asking;
    let Some(words) = state.words.clone().filter(|_| !state.sending) else {
        return;
    };
    let sent = words.read(cx).value();
    if sent.trim().is_empty() {
        state.failed = Some(tr("ui.document.question.ask_empty").into());
        cx.notify();
        return;
    }
    // The passage it is about is the decision itself.
    let reaction = match reaction(ReactionKind::Ask, version, &card.text, &sent) {
        Ok(reaction) => reaction,
        Err(fault) => {
            state.failed = Some(fault);
            cx.notify();
            return;
        }
    };
    state.sending = true;
    state.failed = None;
    cx.notify();
    let (to, name, tab, id) = (task.clone(), name.clone(), tab.clone(), card.id.clone());
    spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.react(&to, &name, &reaction),
        move |shell, result, window, cx| {
            let result = result.map_err(|error| not_sent(shell, error));
            let page = shell.thread.page_of(&task, &tab);
            let Some(state) = page.and_then(|page| page.paper.answers.get_mut(&id)) else {
                return;
            };
            let state = &mut state.asking;
            state.sending = false;
            match result {
                Ok(reacted) => {
                    state.said = Some(confirmed(ReactionKind::Ask, &reacted).text);
                    // Words typed since are the next question.
                    if words.read(cx).value() == sent {
                        state.open = false;
                        words.update(cx, |field, cx| field.set_value("", window, cx));
                    }
                }
                Err(why) => state.failed = Some(why),
            }
            cx.notify();
        },
    );
}

/// The field, or what became of the question.
pub(super) fn asked(
    tab: &Tab,
    card: &QuestionCard,
    state: &Asking,
    cut: bool,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let view = div().flex().flex_col().gap_2();
    let said = state.said.clone().map(|said| {
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(AppIcon::Check, ICON, theme::SUCCESS))
            .child(small(said))
    });
    let Some(words) = state.words.as_ref().filter(|_| state.open) else {
        return said.map(|said| view.child(said));
    };
    let send_id = SharedString::from(format!("ask-send-{}", card.id));
    if state.sending {
        let sending = div().flex().items_center().gap_2();
        let sending = sending
            .child(spinner(send_id))
            .child(muted(tr("ui.document.sending")));
        return Some(view.child(sending));
    }
    let label = tr("ui.document.question.ask_send");
    let button_send = low(button(send_id, label.clone(), BtnKind::Secondary));
    let (to, about) = (tab.clone(), card.clone());
    let go = writing(button_send, cut, cx, move |shell, window, cx| {
        send(shell, &to, &about, window, cx);
    });
    let (tab, id) = (tab.clone(), card.id.clone());
    let close = low(button(
        SharedString::from(format!("ask-close-{id}")),
        tr("ui.project.cancel"),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(move |shell, _, _, cx| {
        answering(shell, &tab, &id).asking.open = false;
        cx.notify();
    }));
    let foot = div().flex().items_center().gap_2();
    let foot = foot.child(go).child(close).child(send_keys());
    Some(
        view.child(words_box(words, label, cx))
            .child(foot)
            .children(state.failed.as_deref().map(failure)),
    )
}
