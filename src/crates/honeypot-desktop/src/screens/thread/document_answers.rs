//! The questions of a document, answered where they are read: one click on a choice, or the words of
//! the human. An answer no agent read yet can be changed.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, Textarea, TextareaState};
use gpui_kit::*;

use super::document_question::{self, Asking};
use super::document_state::shown;
use crate::app::Shell;
use crate::dictation;
use crate::screens::cut_notice::{writing, writing_main};
use crate::screens::description::spawn_on;
use honeypot_client::{ClientError, QuestionReply};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::documents::{Choice, QuestionCard};
use honeypot_view::tabs::Tab;

/// The answer the human is giving to one question.
#[derive(Default)]
pub struct Answering {
    /// They answer in their own words.
    writing: bool,
    /// They change an answer already given.
    changing: bool,
    words: Option<Entity<TextareaState>>,
    /// What they ask before they decide.
    pub(super) asking: Asking,
    sending: bool,
    failed: Option<String>,
}

impl Answering {
    pub(super) fn has_words(&self, cx: &App) -> bool {
        self.asking.has_words(cx) || self.words.as_ref().is_some_and(|words| written(words, cx))
    }
}

pub(super) fn written(field: &Entity<TextareaState>, cx: &App) -> bool {
    !field.read(cx).value().trim().is_empty()
}

/// A field of a few lines; `send` on Ctrl+Enter.
pub(super) fn words_field(
    hint: SharedString,
    window: &mut Window,
    cx: &mut Context<Shell>,
    send: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Entity<TextareaState> {
    let field = cx.new(|cx| {
        TextareaState::new(window, cx)
            .auto_grow(2, 8)
            .placeholder(hint)
    });
    cx.subscribe_in(
        &field,
        window,
        move |shell: &mut Shell, _, event: &InputEvent, window, cx| match event {
            InputEvent::PressEnter {
                secondary: true, ..
            } => send(shell, window, cx),
            InputEvent::Change => cx.notify(),
            _ => {}
        },
    )
    .detach();
    field
}

/// The field, in the frame of the mockups.
pub(super) fn words_box(
    field: &Entity<TextareaState>,
    label: SharedString,
    cx: &mut Context<Shell>,
) -> Div {
    let area = Textarea::new(field)
        .appearance(false)
        .bordered(false)
        .aria_label(label);
    div()
        .min_h(px(62.))
        .px(px(4.))
        .py(px(2.))
        .rounded(theme::radius_small())
        .border(px(1.5))
        .border_color(c(theme::FOCUS_RING))
        .child(dictation::beside(field, area, cx))
}

/// "Ctrl + Enter", at the right of the buttons that send.
pub(super) fn send_keys() -> Div {
    div()
        .ml_auto()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(tr("ui.document.ctrl_enter"))
}

/// What went wrong, next to what was not sent.
pub(super) fn failure(why: &str) -> Div {
    div()
        .flex()
        .items_start()
        .gap_1p5()
        .text_size(theme::text_secondary())
        .text_color(c(theme::DANGER))
        .child(div().flex_none().mt(px(2.)).child(icon_colored(
            AppIcon::CircleAlert,
            ICON_SMALL,
            theme::DANGER,
        )))
        .child(div().flex_1().min_w_0().child(why.to_owned()))
}

/// Why something did not leave, in a sentence.
pub(super) fn not_sent(shell: &Shell, error: ClientError) -> String {
    let machine = shell.open_machine();
    let problem = shell.store.refusal(error, machine.as_ref());
    let why = problem.map(|problem| problem.text).unwrap_or_default();
    trf("ui.document.not_sent", &[("why", why)]).into()
}

pub(super) fn answering<'a>(shell: &'a mut Shell, tab: &Tab, question: &str) -> &'a mut Answering {
    let answers = &mut shell.thread.page_mut(tab).paper.answers;
    answers.entry(question.to_owned()).or_default()
}

fn send(
    shell: &mut Shell,
    tab: &Tab,
    question: &str,
    reply: QuestionReply,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let (Some(task), Tab::Document(name)) = (shell.thread.task.clone(), tab) else {
        return;
    };
    let state = answering(shell, tab, question);
    if state.sending {
        return;
    }
    state.sending = true;
    state.failed = None;
    cx.notify();
    let (to, name, asked) = (task.clone(), name.clone(), question.to_owned());
    // Of the question on screen now.
    let mark = shown(shell, tab).and_then(|detail| {
        let mut on_screen = detail.questions.iter();
        on_screen.find(|q| q.question.id == asked)?.mark.clone()
    });
    let (tab, question) = (tab.clone(), asked.clone());
    let free = matches!(reply, QuestionReply::Text(_));
    spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| {
            let asked = (asked.as_str(), mark.as_deref());
            client.answer_question_seen(&to, &name, asked, &reply)
        },
        move |shell, result, window, cx| {
            let failed = match result {
                Ok(_) => None,
                Err(ClientError::Api { code, .. }) if code == "answer_delivered" => {
                    Some(tr("ui.document.answer_read").to_string())
                }
                Err(error) => Some(not_sent(shell, error)),
            };
            let page = shell.thread.page_of(&task, &tab);
            let Some(state) = page.and_then(|page| page.paper.answers.get_mut(&question)) else {
                return;
            };
            state.sending = false;
            if failed.is_none() {
                state.changing = false;
                state.writing = false;
                if free && let Some(words) = &state.words {
                    words.update(cx, |field, cx| field.set_value("", window, cx));
                }
            }
            state.failed = failed;
            cx.notify();
        },
    );
}

fn send_words(
    shell: &mut Shell,
    tab: &Tab,
    question: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if crate::screens::cut_notice::open_is_quiet(shell) {
        return;
    }
    let state = answering(shell, tab, question);
    let Some(words) = state.words.clone() else {
        return;
    };
    let text = words.read(cx).value().trim().to_owned();
    if text.is_empty() {
        state.failed = Some(tr("ui.document.answer.empty").into());
        cx.notify();
        return;
    }
    send(shell, tab, question, QuestionReply::Text(text), window, cx);
}

/// Opens the field of an answer, with the keyboard in it.
pub(super) fn write(
    shell: &mut Shell,
    tab: &Tab,
    question: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let known = answering(shell, tab, question).words.clone();
    let words = known.unwrap_or_else(|| {
        let (tab, question) = (tab.clone(), question.to_owned());
        words_field(
            tr("ui.document.answer.placeholder"),
            window,
            cx,
            move |shell, window, cx| send_words(shell, &tab, &question, window, cx),
        )
    });
    words.read(cx).focus_handle(cx).focus(window, cx);
    let state = answering(shell, tab, question);
    state.words = Some(words);
    state.writing = true;
    state.failed = None;
    cx.notify();
}

/// The question that has the only dark button of the page: the one the human writes to, else the
/// first one with choices on screen.
pub(super) fn main_question(shell: &Shell, tab: &Tab, cards: &[QuestionCard]) -> Option<usize> {
    let answers = &shell.thread.page(tab).paper.answers;
    let open = |card: &QuestionCard| {
        card.answered.is_none() || answers.get(&card.id).is_some_and(|state| state.changing)
    };
    let written = |card: &QuestionCard| answers.get(&card.id).is_some_and(|state| state.writing);
    (cards.iter().position(|card| open(card) && written(card)))
        .or_else(|| cards.iter().position(open))
}

/// One question: its choices, or what was answered.
pub(super) fn question(
    shell: &Shell,
    tab: &Tab,
    card: &QuestionCard,
    main: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let state = shell.thread.page(tab).paper.answers.get(&card.id);
    let blank = Answering::default();
    let state = state.unwrap_or(&blank);
    let mut view = div().flex().flex_col().min_w_0().gap_2();
    if let Some(answered) = card.answered.as_ref().filter(|_| !state.changing) {
        let change = (answered.change.as_ref()).map(|label| {
            let (tab, id) = (tab.clone(), card.id.clone());
            let link = text_link(format!("change-{}", card.id), label.clone());
            writing(link, card.refused.is_some(), cx, move |shell, _, cx| {
                answering(shell, &tab, &id).changing = true;
                cx.notify();
            })
        });
        let line = format!("{} {}", card.text, answered.text);
        let emphasis = HighlightStyle {
            font_weight: Some(FontWeight::SEMIBOLD),
            ..HighlightStyle::default()
        };
        let answer = card.text.len() + 1..line.len();
        view = view
            .gap_0()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_2()
                    .text_size(theme::text_secondary())
                    .child(icon_colored(AppIcon::Check, ICON, theme::SUCCESS))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(StyledText::new(line).with_highlights([(answer, emphasis)])),
                    )
                    .children(change),
            )
            .children(answered.note.clone().map(|note| small(note).pl(px(24.))));
        return view.children(state.failed.as_deref().map(failure));
    }
    let ink = if main {
        theme::ON_ACCENT
    } else {
        theme::TEXT_STRONG_MUTED
    };
    view = view.child(
        div()
            .font_family(theme::display())
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(if main {
                theme::text_headline()
            } else {
                theme::text_title()
            })
            .child(card.text.clone()),
    );
    view = view.children(card.why.clone().map(|why| {
        div()
            .text_size(theme::text_lead())
            .text_color(c(ink))
            .child(selectable(format!("why-{}", card.id), why))
    }));
    view = view.children(card.talk.clone().map(|talk| small(talk).text_color(c(ink))));
    let buttons = div().flex().flex_wrap().items_center().gap_2();
    if state.sending {
        return view.child(
            buttons
                .child(spinner(SharedString::from(format!("sending-{}", card.id))))
                .child(small(tr("ui.document.sending")).text_color(c(ink))),
        );
    }
    let cut = card.refused.is_some();
    // The dark button: the choice of the author, unless the human writes their own.
    let own = state.writing || card.choices.is_empty();
    let mut buttons = buttons;
    for choice in &card.choices {
        let kind = match (main, !own && choice.recommended.is_some()) {
            (true, true) => BtnKind::HoneyMain,
            (true, false) => BtnKind::Honey,
            _ => BtnKind::Secondary,
        };
        buttons = buttons.child(choice_button(tab, &card.id, choice, kind, cut, cx));
    }
    if !own {
        let (tab, id) = (tab.clone(), card.id.clone());
        buttons = buttons.child(
            action_link(
                format!("other-{}", card.id),
                tr("ui.document.answer_other"),
                main,
            )
            .on_click(cx.listener(move |shell, _, window, cx| write(shell, &tab, &id, window, cx))),
        );
    }
    buttons = buttons.child(document_question::ask_button(tab, card, main, cut, cx));
    let keep = card.answered.is_some().then(|| {
        let (tab, id) = (tab.clone(), card.id.clone());
        action_link(
            format!("keep-{}", card.id),
            tr("ui.document.answer.keep"),
            main,
        )
        .on_click(cx.listener(move |shell, _, _, cx| {
            let state = answering(shell, &tab, &id);
            state.changing = false;
            state.writing = false;
            cx.notify();
        }))
    });
    buttons = buttons.children(keep);
    view = view.child(buttons);
    let asked = document_question::asked(tab, card, &state.asking, cut, cx);
    if own || asked.is_some() || state.failed.is_some() {
        let panel = div()
            .flex()
            .flex_col()
            .gap_2()
            .bg(c(theme::SURFACE))
            .text_color(c(theme::TEXT))
            .rounded(theme::radius_small())
            .p_3()
            .children(own.then(|| own_words(tab, card, state, main, cut, cx)))
            .children(asked)
            .children(state.failed.as_deref().map(failure));
        view = view.child(panel);
    }
    view
}

pub(super) fn action_link(id: String, label: SharedString, main: bool) -> Stateful<Div> {
    let link = text_link(id, label)
        .text_size(theme::text_secondary())
        .font_weight(FontWeight::MEDIUM);
    if main {
        link.text_color(c(theme::ON_ACCENT))
            .border_color(c(theme::ON_ACCENT_MUTED))
    } else {
        link
    }
}

fn choice_button(
    tab: &Tab,
    question: &str,
    choice: &Choice,
    kind: BtnKind,
    cut: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let dark = matches!(kind, BtnKind::HoneyMain);
    let id = SharedString::from(format!("choice-{question}-{}", choice.id));
    let view = button(id, choice.label.clone(), kind).h(px(36.));
    let view = match &choice.recommended {
        Some(why) => with_tooltip(
            view.aria_label(format!("{}, {why}", choice.label)),
            why.clone().into(),
        ),
        None => view,
    };
    let (tab, question, id) = (tab.clone(), question.to_owned(), choice.id.clone());
    let act = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        let reply = QuestionReply::Option(id.clone());
        send(shell, &tab, &question, reply, window, cx);
    };
    if dark {
        writing_main(view, cut, cx, act)
    } else {
        writing(view, cut, cx, act)
    }
}

/// The answer in the words of the human. A question without any choice shows the way in only.
fn own_words(
    tab: &Tab,
    card: &QuestionCard,
    state: &Answering,
    main: bool,
    cut: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let kind = if main {
        BtnKind::Primary
    } else {
        BtnKind::Secondary
    };
    let Some(words) = state.words.as_ref().filter(|_| state.writing) else {
        let (tab, id) = (tab.clone(), card.id.clone());
        let open = low(button(
            SharedString::from(format!("write-{}", card.id)),
            tr("ui.document.answer.send"),
            kind,
        ));
        return div().flex().child(open.on_click(
            cx.listener(move |shell, _, window, cx| write(shell, &tab, &id, window, cx)),
        ));
    };
    let (tab_send, id_send) = (tab.clone(), card.id.clone());
    let (tab_close, id_close) = (tab.clone(), card.id.clone());
    let reply = low(button(
        SharedString::from(format!("send-{}", card.id)),
        tr("ui.document.answer.send"),
        kind,
    ));
    let send = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        send_words(shell, &tab_send, &id_send, window, cx);
    };
    let reply = if main {
        writing_main(reply, cut, cx, send)
    } else {
        writing(reply, cut, cx, send)
    };
    let close = low(button(
        SharedString::from(format!("unwrite-{}", card.id)),
        tr("ui.project.cancel"),
        BtnKind::Ghost,
    ))
    .on_click(cx.listener(move |shell, _, _, cx| {
        let state = answering(shell, &tab_close, &id_close);
        state.writing = false;
        state.failed = None;
        cx.notify();
    }));
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(words_box(words, card.text.clone().into(), cx))
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(reply)
                .child(close)
                .child(send_keys()),
        )
}

pub(super) fn small(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// A few underlined words that act: "Change", "See the 3 changes".
pub(super) fn text_link(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
) -> Stateful<Div> {
    let label = label.into();
    focusable(
        div()
            .id(id.into())
            .flex_none()
            .border_b_1()
            .border_color(c(theme::BORDER_STRONG))
            .cursor_pointer()
            .role(Role::Button)
            .aria_label(label.clone())
            .hover(|s| s.border_color(c(theme::TEXT))),
    )
    .child(label)
}
