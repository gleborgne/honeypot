//! What waits for the human on the first page of a task, above what scrolls: one card each. The
//! questions of a document take one line, that opens it: they are answered beside its text.

use gpui_kit::*;

use super::ask_card::{frame, one_line};
use super::{ask_card, circles_card, document_page, talk};
use crate::app::Shell;
use crate::screens::account_choice;
use crate::screens::decisions::alerts_card;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme;
use honeypot_view::board::Row;
use honeypot_view::thread::{DocumentAsks, WaitingCard, Waits};

/// `on_lines`: the page has the room for one line each.
pub(super) fn cards(
    shell: &mut Shell,
    row: &Row,
    mut waits: Waits,
    on_lines: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let mut cards = Vec::new();
    let documents = waits.take_documents();
    let mut grouped = waits.take_cards();
    if let Some(id) = &shell.board.selected_request {
        grouped.sort_by_key(|(wait, _)| !wait.concerns(id));
    }
    let count = grouped.len() + documents.len();
    let asked = count > 0;
    // One card says by itself what it is.
    if let Some(title) = waits.title.filter(|_| count > 1) {
        cards.push(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .gap_x_2()
                .child(
                    div()
                        .font_family(theme::display())
                        .text_size(theme::text_heading())
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title),
                )
                .children(waits.note.map(muted))
                .into_any_element(),
        );
    }
    let (held, later): (Vec<_>, Vec<_>) = documents.into_iter().partition(|asks| asks.held);
    cards.extend(
        held.iter()
            .map(|asks| document(asks, cx).into_any_element()),
    );
    for (wait, alerts) in grouped {
        let close = wait.dismissible().cloned().map(|request| {
            square_button(
                SharedString::from(format!("hide-request-{request}")),
                AppIcon::Close,
                vec![tr("ui.waits.hide")],
                SquareKind::Ghost,
            )
            .size(px(28.))
            .on_click(cx.listener(move |_, _, _, cx| {
                crate::prefs::hide_request(request.clone());
                cx.notify();
            }))
        });
        let card = match wait {
            WaitingCard::Ask { block, .. } => Some(talk::ask_view(
                shell, row, block, on_lines, &alerts, window, cx,
            )),
            WaitingCard::Request { decision, held } => Some(ask_card::decision_view(
                shell, &decision, held, &alerts, window, cx,
            )),
            WaitingCard::Circles(alert) => circles_card::circles_card(shell, &row.task, &alert, cx)
                .map(IntoElement::into_any_element),
            WaitingCard::Alerts(alerts) => Some(alerts_card(&alerts, cx).into_any_element()),
        };
        if let Some(card) = card {
            cards.push(match close {
                Some(close) => div()
                    .flex()
                    .items_start()
                    .gap_1()
                    .child(div().flex_1().min_w_0().child(card))
                    .child(close)
                    .into_any_element(),
                None => card,
            });
        }
    }
    cards.extend(
        later
            .iter()
            .map(|asks| document(asks, cx).into_any_element()),
    );
    // What is asked comes first, whole: the credit takes one line under it.
    let out = if asked {
        account_choice::beside_requests(shell, cx)
    } else {
        account_choice::of_task(shell, cx)
    };
    cards.extend(out.map(IntoElement::into_any_element));
    cards
}

/// "3 decisions on Menu plan": a click opens the document, where they are taken.
fn document(asks: &DocumentAsks, cx: &mut Context<Shell>) -> Div {
    let kind = match asks.held {
        true => BtnKind::Primary,
        false => BtnKind::Secondary,
    };
    let name = asks.document.clone();
    let read = low(button(
        SharedString::from(format!("decide-in-{name}")),
        tr("ui.waits.read_and_decide"),
        kind,
    ))
    .on_click(cx.listener(move |this, _, _, cx| {
        document_page::open_to_decide(this, &name, cx);
    }));
    let head = div()
        .font_weight(FontWeight::SEMIBOLD)
        .child(asks.text.clone());
    let sign = icon(AppIcon::Asking, ICON);
    if asks.held {
        let line = div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(head.min_w_0())
            .child(read);
        return frame(true).child(line);
    }
    one_line(sign, head, read, None)
}
