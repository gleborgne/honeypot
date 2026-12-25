//! What waits for the human on the first page of a task, above what scrolls: one card each. The
//! questions of the documents are among them, and are answered here too.

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::*;
use honeypot_core::RequestId;

use super::ask_card::{frame, small};
use super::home_state::{self, Key};
use super::{ask_card, circles_card, open_tab, reload, talk};
use crate::app::{CloseDialog, Shell};
use crate::screens::decisions::alerts_card;
use crate::screens::{account_choice, cut_notice};
use honeypot_client::board::DocumentDetail;
use honeypot_client::results::QuestionReply;
use honeypot_client::{Answer, ClientError, ClientResult, ServiceClient};
use honeypot_core::TaskId;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::{Mood, Row};
use honeypot_view::documents::QuestionCard;
use honeypot_view::tabs::Tab;
use honeypot_view::thread::{Wait, WaitingCard, Waits, fits_one_line};

/// `alone`: over the conversation, in one column.
pub(super) fn cards(
    shell: &mut Shell,
    row: &Row,
    waits: Waits,
    alone: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut cards = Vec::new();
    if let Some(out) = account_choice::of_task(shell, cx) {
        cards.push(out.into_any_element());
    }
    // One card says by itself what it is.
    if let Some(title) = waits.title.filter(|_| waits.list.len() > 1) {
        cards.push(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x_2()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(waits.note.map(muted))
                .into_any_element(),
        );
    }
    for wait in waits.list {
        cards.extend(match wait {
            Wait::Question(card) => Some(question(shell, &card, alone, cx).into_any_element()),
            Wait::Card(WaitingCard::Ask { block, .. }) => {
                Some(talk::ask_view(shell, row, block, alone, window, cx))
            }
            Wait::Card(WaitingCard::Request { decision, held }) => {
                Some(ask_card::decision_view(shell, &decision, held, window, cx))
            }
            Wait::Card(WaitingCard::Circles(alert)) => {
                circles_card::circles_card(shell, &row.task, &alert, cx)
                    .map(IntoElement::into_any_element)
            }
            Wait::Card(WaitingCard::Alerts(alerts)) => {
                Some(alerts_card(&alerts, cx).into_any_element())
            }
        });
    }
    cards
}

fn place(card: &QuestionCard) -> (String, String) {
    (card.document.clone(), card.id.clone())
}

fn key(card: &QuestionCard) -> Key {
    Key::Question(card.document.clone(), card.id.clone())
}

/// A question written in a document.
fn question(shell: &Shell, card: &QuestionCard, alone: bool, cx: &mut Context<Shell>) -> Div {
    let held = card.head.mood == Mood::Yours;
    let name = format!("{}-{}", card.document, card.id);
    let failed = home_state::failed_line(shell, &key(card));
    if !card.is_open() {
        return answered(shell, card, &name, failed, cx);
    }
    let why = card.why.clone().unwrap_or_default();
    let labels: Vec<String> = card.choices.iter().map(|c| c.label.clone()).collect();
    let field = reply_field(shell, card, cx);
    if alone && !held && fits_one_line(&card.text, &why, &labels) {
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x_3()
            .gap_y_2()
            .w_full()
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w(px(260.))
                    .items_center()
                    .gap_2()
                    .child(icon(AppIcon::Asking, ICON))
                    .child(selectable(format!("doc-ask-{name}"), card.text.clone()).min_w_0())
                    .child(open_document(card, cx)),
            )
            .child(answers(shell, card, held, cx));
        return div()
            .flex()
            .flex_col()
            .w_full()
            .gap_2()
            .pl_4()
            .pr(px(10.))
            .py(px(9.))
            .rounded(theme::radius_section())
            .border_1()
            .border_color(c(theme::BORDER))
            .bg(c(theme::SURFACE))
            .children(failed)
            .child(line)
            .children(field);
    }
    frame(held)
        .child(selectable(format!("doc-ask-{name}"), card.text.clone()))
        .children((!why.is_empty()).then(|| {
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(selectable(format!("doc-why-{name}"), why))
        }))
        .child(asked_in(card, held, cx))
        .children(failed)
        .child(answers(shell, card, held, cx))
        .children(field)
}

/// "Asked by Dev, in Plan, version 3": a click opens the document.
fn asked_in(card: &QuestionCard, held: bool, cx: &mut Context<Shell>) -> Div {
    let document = card.document.clone();
    let link = div()
        .id(SharedString::from(format!(
            "asked-in-{}-{}",
            card.document, card.id
        )))
        .min_w_0()
        .rounded(theme::radius_tiny())
        .cursor_pointer()
        .role(Role::Link)
        .aria_label(card.asked.clone())
        .underline()
        .on_click(cx.listener(move |this, _, _, cx| {
            open_tab(this, Tab::Document(document.clone()), cx);
        }));
    let before = card.asked.strip_suffix(&card.place).unwrap_or_default();
    small(held)
        .flex()
        .flex_wrap()
        .child(div().whitespace_nowrap().child(before.to_owned()))
        .child(focusable(link).child(card.place.clone()))
}

/// The document of a question that takes one line.
fn open_document(card: &QuestionCard, cx: &mut Context<Shell>) -> Stateful<Div> {
    let document = card.document.clone();
    icon_button(
        SharedString::from(format!("ask-document-{}-{}", card.document, card.id)),
        AppIcon::FileRead,
        card.asked.clone(),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, _, cx| {
        open_tab(this, Tab::Document(document.clone()), cx);
    }))
}

/// The ready answers, the one its author would take in dark, then "Answer otherwise".
fn answers(shell: &Shell, card: &QuestionCard, held: bool, cx: &mut Context<Shell>) -> Div {
    let name = format!("{}-{}", card.document, card.id);
    if shell.thread.home().is_busy(&key(card)) {
        return home_state::busy_line(
            SharedString::from(format!("answering-{name}")),
            tr("ui.home.answering"),
        );
    }
    let mut row = div().flex().flex_wrap().items_center().min_w_0().gap_2();
    for choice in &card.choices {
        let kind = if choice.recommended.is_some() {
            BtnKind::Primary
        } else {
            BtnKind::Secondary
        };
        let label = match &choice.recommended {
            Some(said) => format!("{}, {said}", choice.label),
            None => choice.label.clone(),
        };
        let (card, id) = (card.clone(), choice.id.clone());
        let option = low(button(
            SharedString::from(format!("choice-{name}-{}", choice.id)),
            choice.label.clone(),
            kind,
        ))
        .aria_label(label)
        // A long answer is read whole.
        .h_auto()
        .min_h(px(28.))
        .py(px(3.))
        .flex_shrink_1()
        .whitespace_normal()
        .font_weight(FontWeight::SEMIBOLD)
        .on_click(cx.listener(move |this, _, window, cx| {
            answer(this, &card, QuestionReply::Option(id.clone()), window, cx);
        }));
        row = row.child(match &choice.recommended {
            Some(said) => with_tooltip(option, said.clone().into()),
            None => option,
        });
    }
    let open = shell.thread.home().replying.contains(&place(card));
    let id = SharedString::from(format!("choice-other-{name}"));
    let other = if card.choices.is_empty() {
        low(button(id, tr("ui.thread.ask.reply"), BtnKind::Secondary))
    } else {
        low(button(id, tr("ui.thread.ask.other"), BtnKind::Ghost))
            .px_2()
            .border_color(gpui_kit::transparent_black())
    };
    let target = card.clone();
    let row =
        row.child(other.aria_expanded(open).on_click(
            cx.listener(move |this, _, window, cx| toggle_reply(this, &target, window, cx)),
        ));
    let cut = card.refused.is_some() || cut_notice::open_is_quiet(shell);
    let why = cut.then(|| {
        let why = card.refused.clone().map(SharedString::from);
        small(held).child(why.unwrap_or_else(cut_notice::refused))
    });
    div()
        .flex()
        .flex_col()
        .min_w_0()
        .gap_1p5()
        .child(cut_notice::still(format!("cut-{name}"), row, cut))
        .children(why)
}

fn toggle_reply(
    shell: &mut Shell,
    card: &QuestionCard,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let place = place(card);
    let home = shell.thread.home_mut();
    if home.replying.remove(&place) {
        shell.thread.focus.focus(window, cx);
        cx.notify();
        return;
    }
    home.replying.insert(place.clone());
    let input = home.replies.get(&place).cloned().unwrap_or_else(|| {
        let input =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("ui.inbox.reply.placeholder")));
        let card = card.clone();
        cx.subscribe_in(
            &input,
            window,
            move |shell: &mut Shell, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    send_reply(shell, &card, window, cx);
                }
            },
        )
        .detach();
        input
    });
    input.focus_handle(cx).focus(window, cx);
    shell.thread.home_mut().replies.insert(place, input);
    cx.notify();
}

fn send_reply(
    shell: &mut Shell,
    card: &QuestionCard,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let input = shell.thread.home().replies.get(&place(card)).cloned();
    let text = input.map(|input| input.read(cx).value().trim().to_owned());
    if let Some(text) = text.filter(|text| !text.is_empty()) {
        answer(shell, card, QuestionReply::Text(text), window, cx);
    }
}

/// The field of the own words. Escape folds it, its words are kept.
fn reply_field(shell: &Shell, card: &QuestionCard, cx: &mut Context<Shell>) -> Option<Div> {
    let place = place(card);
    let home = shell.thread.home();
    let quiet = cut_notice::open_is_quiet(shell) || home.is_busy(&key(card));
    if quiet || !home.replying.contains(&place) {
        return None;
    }
    let input = home.replies.get(&place)?;
    let (send, fold) = (card.clone(), card.clone());
    Some(
        div()
            .flex()
            .w_full()
            .gap_2()
            .pt_1()
            .on_action(cx.listener(move |this, _: &CloseDialog, window, cx| {
                toggle_reply(this, &fold, window, cx);
            }))
            .child(div().flex_1().min_w_0().child(Input::new(input)))
            .child(
                button_with_icon(
                    SharedString::from(format!("send-{}-{}", card.document, card.id)),
                    AppIcon::Send,
                    tr("ui.inbox.reply.send"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    send_reply(this, &send, window, cx);
                })),
            ),
    )
}

/// Answers the document and, when the same question waits in the conversation, that one too.
fn answer(
    shell: &mut Shell,
    card: &QuestionCard,
    reply: QuestionReply,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let words = match &reply {
        QuestionReply::Option(id) => card.words_of(id).map(str::to_owned),
        QuestionReply::Text(text) => Some(text.clone()),
    };
    let also = card.request.clone().zip(words);
    let (document, id) = place(card);
    let done = place(card);
    home_state::ask(
        shell,
        key(card),
        window,
        cx,
        move |client, task| both(client, task, (&document, &id), &reply, also),
        move |shell, task, _, _, _| {
            if let Some(home) = shell.thread.home_of(task) {
                home.changing.remove(&done);
                home.replying.remove(&done);
                home.replies.remove(&done);
            }
            reload(shell);
        },
    );
}

fn both(
    client: &dyn ServiceClient,
    task: &TaskId,
    (document, id): (&str, &str),
    reply: &QuestionReply,
    also: Option<(RequestId, String)>,
) -> ClientResult<DocumentDetail> {
    let read = client.answer_question(task, document, id, reply)?;
    if let Some((request, words)) = also {
        match client.answer(&request, Answer::Reply(words).into()) {
            // It no longer waits: the agent already reads the answer of the document.
            Ok(()) | Err(ClientError::NotFound(_)) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(read)
}

/// Answered: what was chosen, what becomes of it, and "Change" while nobody read it.
fn answered(
    shell: &Shell,
    card: &QuestionCard,
    name: &str,
    failed: Option<Div>,
    cx: &mut Context<Shell>,
) -> Div {
    let Some(given) = &card.answered else {
        return div();
    };
    let changing = shell.thread.home().changing.contains(&place(card));
    let change = given.change.clone().map(|label| {
        let place = place(card);
        focusable(
            div()
                .id(SharedString::from(format!("change-{name}")))
                .flex_none()
                .rounded(theme::radius_tiny())
                .text_size(theme::text_secondary())
                .underline()
                .cursor_pointer()
                .role(Role::Button)
                .aria_label(label.clone())
                .aria_expanded(changing)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let changing = &mut this.thread.home_mut().changing;
                    if !changing.remove(&place) {
                        changing.insert(place.clone());
                    }
                    cx.notify();
                })),
        )
        .child(label)
    });
    div()
        .flex()
        .flex_col()
        .w_full()
        .gap_1p5()
        .px_4()
        .py(px(12.))
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().mt(px(3.)).child(icon_colored(
                    AppIcon::Check,
                    ICON,
                    theme::SUCCESS,
                )))
                .child(
                    selectable(format!("doc-answer-{name}"), given.text.clone())
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .children(change),
        )
        .child(
            div()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(selectable(format!("doc-ask-{name}"), card.text.clone())),
        )
        .children(given.note.clone().map(muted))
        .children(failed)
        .children(changing.then(|| answers(shell, card, false, cx)))
        .children(changing.then(|| reply_field(shell, card, cx)).flatten())
}
