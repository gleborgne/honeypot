//! The band of the Board about the update: who is waited for, then how it went.

use gpui_kit::*;
use jiff::Timestamp;

use super::{begin, open_page, page_of};
use crate::app::Shell;
use crate::updates::Updater;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::app_update::{Ending, Line, LineState, Stage, lines};

/// At the top of the Board, above its title.
pub fn board_band(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    match shell.update.view.stage {
        Stage::Waiting | Stage::Installing => Some(waiting(shell, cx)),
        _ => ending(shell, cx),
    }
}

fn shape() -> Div {
    card().px_5().py_4().gap_0()
}

/// The icon, the two lines of words, and what can be done.
fn head(sign: impl IntoElement, title: String, text: String, buttons: Vec<AnyElement>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_x_4()
        .gap_y_3()
        .child(
            div()
                .flex()
                .flex_1()
                .min_w(px(260.))
                .items_center()
                .gap_3()
                .child(div().flex_none().child(sign))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_family(theme::display())
                                .text_size(theme::text_lead())
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .children((!text.is_empty()).then(|| muted(text))),
                ),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_3()
                .children(buttons),
        )
}

fn waiting(shell: &Shell, cx: &mut Context<Shell>) -> Div {
    let view = &shell.update.view;
    let sign = icon(AppIcon::Update, ICON);
    if view.stage == Stage::Installing {
        let text = tr("ui.update.band.installing_text").to_string();
        return shape().child(head(sign, view.waiting_title(), text, Vec::new()));
    }
    let lines = (view.hold.as_ref()).map_or(Vec::new(), |hold| lines(hold, view.resume));
    let someone = lines.iter().any(Line::works);
    // Only the writing of the person holds it: nobody is cut.
    let now = !someone && view.writing;
    let label = if now {
        tr("ui.update.band.now")
    } else {
        tr("ui.update.band.cut")
    };
    let kind = if now {
        BtnKind::Secondary
    } else {
        BtnKind::Danger
    };
    let cut = (someone || now).then(|| {
        card_button(button("update-cut-open", label, kind))
            .on_click(cx.listener(move |this, _, _, cx| {
                if now {
                    cx.global::<Updater>().cut();
                } else {
                    this.update.asks = true;
                }
                cx.notify();
            }))
            .into_any_element()
    });
    let cancel = card_button(button(
        "update-cancel",
        tr("ui.update.band.cancel"),
        BtnKind::Secondary,
    ))
    .on_click(cx.listener(|_, _, _, cx| {
        cx.global::<Updater>().cancel();
        cx.notify();
    }))
    .into_any_element();
    let buttons = cut.into_iter().chain([cancel]).collect();
    let text = tr("ui.update.band.text").to_string();
    let at = Timestamp::now();
    let rows = lines
        .iter()
        .enumerate()
        .map(|(place, line)| row(place, line, at));
    let list = (!lines.is_empty()).then(|| {
        div()
            .id("update-lines")
            .flex()
            .flex_col()
            .mt_3()
            .max_h(px(240.))
            .overflow_y_scroll()
            .children(rows)
    });
    shape()
        .child(head(sign, view.waiting_title(), text, buttons))
        .children(list)
}

fn row(place: usize, line: &Line, now: Timestamp) -> Div {
    let (sign, color) = match line.state {
        LineState::Works { .. } => (
            spinner(("update-line", place)).into_any_element(),
            theme::RUNNING_TEXT,
        ),
        LineState::Ready => (
            icon(AppIcon::Check, ICON_SMALL).into_any_element(),
            theme::SUCCESS_TEXT,
        ),
        LineState::WaitsForHuman => (
            icon(AppIcon::HumanGate, ICON_SMALL).into_any_element(),
            theme::TEXT_SUBTLE,
        ),
    };
    let agent = (!line.agent.is_empty()).then(|| {
        div()
            .flex_none()
            .w(px(150.))
            .truncate()
            .font_family(theme::mono())
            .text_size(theme::text_secondary())
            .child(line.agent.clone())
    });
    div()
        .flex()
        .items_center()
        .gap_3()
        .py(px(9.))
        .border_t_1()
        .border_color(c(theme::BORDER))
        .children(agent)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(c(theme::TEXT_SUBTLE))
                .child(line.what.clone()),
        )
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .text_color(c(color))
                .child(sign)
                .child(line.words(now)),
        )
}

/// After the restart, until it is dismissed.
fn ending(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let view = &shell.update.view;
    let (title, text) = view.ending_words()?;
    let (ending, _) = view.ending.as_ref()?;
    let dismiss = icon_button(
        "update-dismiss",
        AppIcon::Close,
        tr("ui.lifecycle.notice.dismiss"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(|this, _, _, cx| {
        this.update.detail = false;
        cx.global::<Updater>().dismiss();
        cx.notify();
    }))
    .into_any_element();
    let secondary =
        |id: &'static str, key: &str| card_button(button(id, tr(key), BtnKind::Secondary));
    Some(match ending {
        Ending::Updated => {
            let page = page_of(&view.current);
            let see = secondary("update-see", "ui.update.done.see")
                .on_click(cx.listener(move |this, _, _, cx| open_page(this, &page, cx)));
            let sign = icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS);
            shape().child(head(
                sign,
                title,
                text,
                vec![see.into_any_element(), dismiss],
            ))
        }
        Ending::Failed { detail } => {
            let retry = secondary("update-retry", "ui.update.failed.retry")
                .on_click(cx.listener(|this, _, _, cx| begin(this, cx)));
            let open = shell.update.detail;
            let label = if open {
                "ui.update.failed.hide"
            } else {
                "ui.update.failed.detail"
            };
            let more = secondary("update-detail", label)
                .aria_expanded(open)
                .on_click(cx.listener(|this, _, _, cx| {
                    this.update.detail = !this.update.detail;
                    cx.notify();
                }));
            let sign = icon_colored(AppIcon::CircleAlert, ICON, theme::DANGER);
            let words = if detail.is_empty() {
                tr("ui.update.failed.no_detail")
            } else {
                detail.clone().into()
            };
            let words = open.then(|| {
                let words = selectable("update-detail-text", words);
                div().mt_3().child(mono_block(words))
            });
            let buttons = vec![retry.into_any_element(), more.into_any_element(), dismiss];
            shape()
                .child(head(sign, title, text, buttons))
                .children(words)
        }
    })
}
