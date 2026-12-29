//! What the human may answer, in grey in an empty message box: Tab writes it there. Nothing is sent
//! before Enter.

use gpui_kit::*;

use super::{Composer, WriteTo, slash_menu};
use crate::app::Shell;
use crate::screens::{chats, thread};
use honeypot_ui::i18n::trf;
use honeypot_ui::theme::{self, c};

/// What an empty box shows.
pub(super) struct Suggestion {
    /// What the box is for, when nothing is proposed.
    hint: SharedString,
    pub(super) text: Option<SharedString>,
}

impl Suggestion {
    pub(super) fn new(hint: SharedString) -> Self {
        Self { hint, text: None }
    }
}

impl Composer {
    /// The same hint in another language.
    pub fn say_hint(&mut self, hint: SharedString, window: &mut Window, cx: &mut App) {
        self.reply.hint = hint;
        self.show_hint(window, cx);
    }

    fn show_hint(&self, window: &mut Window, cx: &mut App) {
        // The proposed text takes its place.
        let hint = match self.reply.text {
            Some(_) => SharedString::default(),
            None => self.reply.hint.clone(),
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(hint, window, cx));
    }

    /// What Tab would write now.
    fn proposed(&self, cx: &App) -> Option<SharedString> {
        let empty = self.input.read(cx).value().is_empty();
        self.reply.text.clone().filter(|_| empty)
    }
}

/// Takes what is proposed now for this box.
pub(super) fn follow(
    shell: &mut Shell,
    to: &WriteTo,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let text = match to {
        WriteTo::Chat => chats::suggestion(shell),
        WriteTo::Task(task, tab) => thread::suggestion(shell, task, tab),
        WriteTo::Run | WriteTo::Project => None,
    };
    let Some(composer) = to.composer(shell) else {
        return;
    };
    let text = text.map(SharedString::from);
    if composer.reply.text != text {
        composer.reply.text = text;
        composer.show_hint(window, cx);
    }
}

/// Writes the proposed text in the box. `false`: there is none.
pub(super) fn take(
    shell: &mut Shell,
    to: &WriteTo,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let Some(composer) = to.composer(shell) else {
        return false;
    };
    let Some(text) = composer.proposed(cx) else {
        return false;
    };
    slash_menu::write(composer, text.to_string(), window, cx);
    cx.notify();
    true
}

/// The proposed text over the empty field, and the key that takes it.
pub(super) fn ghost(composer: &Composer, to: &WriteTo, cx: &mut Context<Shell>) -> Option<Div> {
    let text = composer.proposed(cx)?;
    let to = to.clone();
    let input = composer.input.clone();
    let label = trf("ui.chats.suggestion", &[("text", text.to_string())]);
    let key = div()
        .id(SharedString::from(format!(
            "suggestion-{}",
            input.entity_id()
        )))
        .flex_none()
        .px(px(5.))
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER_STRONG))
        .text_size(theme::text_meta())
        .cursor_pointer()
        .role(Role::Button)
        .aria_label(label)
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |shell, _, window, cx| {
            take(shell, &to, window, cx);
            input.update(cx, |input, cx| input.focus(window, cx));
        }))
        .child("Tab");
    let line = text.lines().next().unwrap_or_default().to_owned();
    Some(
        div()
            .absolute()
            .inset_0()
            .px_3()
            .flex()
            .items_center()
            .gap_2()
            .text_color(c(theme::TEXT_SUBTLE))
            .child(div().min_w_0().truncate().child(line))
            .child(key),
    )
}
