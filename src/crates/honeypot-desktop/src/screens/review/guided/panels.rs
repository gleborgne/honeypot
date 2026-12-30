//! What takes the place of the buttons of the bottom: the corrections before they leave, and what
//! becomes of the points an approval leaves open.

use gpui_kit::component::input::Textarea;
use gpui_kit::*;

use super::decide::{self, Asked};
use super::foot::{frame, is_sending, left, settling};
use super::screen::{Shown, small_words};
use super::{close, column};
use crate::app::Shell;
use crate::dictation;
use crate::screens::cut_notice;
use honeypot_core::review_guide::RequestState;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::review::{
    CorrectionsPanel, Leaving, OpenLine, OpenPointsPanel, Panel, state_icon,
};

pub(super) fn render(shell: &Shell, shown: &Shown, cx: &mut Context<Shell>) -> Div {
    let frame = frame().children(settling(shell, shown, cx));
    if let Some(panel) = &shown.corrections {
        corrections(shell, shown, panel, frame, cx)
    } else if let Some(panel) = &shown.open_points {
        choices(shell, shown, panel, frame, cx)
    } else {
        frame
    }
}

/// The title and the cross that goes back to the review.
fn head(title: &str, back: impl Into<SharedString>, cx: &mut Context<Shell>) -> Div {
    let cross = icon_button(
        "review-panel-close",
        AppIcon::Close,
        back,
        IconBtnKind::Ghost,
    );
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_family(theme::display())
                .text_size(theme::text_heading())
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.to_owned()),
        )
        .child(cross.on_click(cx.listener(|shell, _, window, cx| {
            close(shell, window, cx);
        })))
}

fn corrections(
    shell: &Shell,
    shown: &Shown,
    panel: &CorrectionsPanel,
    frame: Div,
    cx: &mut Context<Shell>,
) -> Div {
    let leaving = panel.leaving.iter().map(leaves);
    let leaving = (!panel.leaving.is_empty()).then(|| {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(small_words(panel.also.clone()))
            .children(leaving)
    });
    let edits = panel.edits.as_ref().map(|edits| {
        let sentences = edits.sentences.iter().map(|one| small_words(one.clone()));
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(
                column::sign(AppIcon::Edit, theme::TEXT, edits.title.clone())
                    .text_size(theme::text_secondary()),
            )
            .children(sentences)
    });
    let send = card_button(button_with_icon(
        "review-send-changes",
        state_icon(RequestState::Redo),
        panel.send.clone(),
        BtnKind::Primary,
    ));
    let busy = is_sending(shell);
    let off = !panel.can_send || !shown.can_answer || busy;
    let send = if off {
        let why = panel.why.clone().unwrap_or_default();
        let send = disabled_primary(send);
        if why.is_empty() {
            send
        } else {
            with_tooltip(send, why.into())
        }
    } else {
        cut_notice::writing_main(send, shown.cut, cx, |shell, window, cx| {
            decide::ask(shell, Asked::Corrections, window, cx);
        })
    };
    let cancel = card_button(button(
        "review-changes-cancel",
        tr("ui.review.cancel_changes"),
        BtnKind::Ghost,
    ));
    // Once it left, nothing here takes it back.
    let cancel = match left(shell) {
        true => disabled(cancel),
        false => cancel.on_click(cx.listener(|shell, _, window, cx| {
            close(shell, window, cx);
        })),
    };
    let message = Textarea::new(&shell.review.guided.message)
        .aria_label(panel.placeholder.clone())
        .disabled(busy);
    let message = dictation::beside(&shell.review.guided.message, message, cx);
    let room = (leaving.is_some() || edits.is_some()).then(|| {
        div()
            .id("review-corrections")
            .max_h(px(360.))
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(leaving)
            .children(edits)
    });
    frame
        .child(head(&panel.title, tr("ui.guided.open.back"), cx))
        .child(message)
        .children(room)
        .child(div().flex().justify_end().gap_2().child(cancel).child(send))
        .children(panel.stays.clone().map(small_words))
}

fn leaves(leaving: &Leaving) -> Div {
    let words = div()
        .flex_1()
        .min_w_0()
        .child(leaving.text.clone())
        .children(leaving.note.clone().map(small_words));
    div()
        .flex()
        .items_start()
        .gap(px(6.))
        .text_size(theme::text_secondary())
        .child(div().flex_none().pt(px(3.)).child(icon_colored(
            leaving.icon,
            ICON_SMALL,
            theme::TEXT,
        )))
        .child(words)
}

fn choices(
    shell: &Shell,
    shown: &Shown,
    panel: &OpenPointsPanel,
    frame: Div,
    cx: &mut Context<Shell>,
) -> Div {
    let off = !shown.can_answer || shown.cut || is_sending(shell);
    let closes = shown.panel.is_some_and(Panel::closes);
    let lines: Vec<_> = (panel.choices.iter())
        .map(|line| choice(line, closes, off, shown.cut, cx))
        .collect();
    frame
        .child(head(&panel.title, panel.back.clone(), cx))
        .children(panel.note.clone().map(small_words))
        .children(lines)
}

fn choice(
    line: &OpenLine,
    closes: bool,
    off: bool,
    cut: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let choice = line.choice;
    let made = open_line(line);
    if off {
        let made = disabled(made);
        return match cut {
            true => with_tooltip(made, cut_notice::refused()),
            false => made,
        };
    }
    made.cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_SOFT)))
        .on_click(cx.listener(move |shell, _, window, cx| {
            let asked = Asked::Approve {
                choice: Some(choice),
                closes,
            };
            decide::ask(shell, asked, window, cx);
        }))
}

/// One choice for the points still open, without its click.
pub fn open_line(line: &OpenLine) -> Stateful<Div> {
    let id = SharedString::from(format!("review-open-{:?}", line.choice).to_lowercase());
    focusable(
        div()
            .id(id)
            .w_full()
            .flex()
            .items_start()
            .gap(px(10.))
            .px_3()
            .py(px(9.))
            .rounded(theme::radius())
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .bg(c(theme::SURFACE))
            .role(Role::Button)
            .aria_label(format!("{}. {}", line.label, line.detail)),
    )
    .child(
        div()
            .flex_none()
            .pt(px(3.))
            .child(icon_colored(line.icon, ICON, theme::TEXT)),
    )
    .child(
        div()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(line.label.clone()),
            )
            .child(small_words(line.detail.clone())),
    )
}
