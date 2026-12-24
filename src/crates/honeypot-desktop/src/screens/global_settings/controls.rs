//! The rows, switches and steppers of the settings cards.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_ui::theme::{self, c};

/// Highest limit the steppers offer.
pub(super) const MAX_LIMIT: u32 = 32;

pub(crate) fn page_card(label: &'static str) -> Div {
    card().p_4().gap_3().child(section_label(tr(label)))
}

pub(crate) fn row(label: impl Into<SharedString>) -> Div {
    div().flex().items_center().gap_3().min_h(px(32.)).child(
        div()
            .w(px(180.))
            .flex_none()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(label.into()),
    )
}

pub(crate) fn mono(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::mono())
        .text_size(theme::text_meta())
        .text_color(c(theme::TEXT_SUBTLE))
        .child(text.into())
}

/// An on/off switch. Disabled while a save is on its way.
pub(crate) fn toggle(id: impl Into<ElementId>, on: bool, enabled: bool) -> Stateful<Div> {
    let track = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .w(px(36.))
        .h(px(20.))
        .p(px(2.))
        .rounded_full()
        .bg(c(if on {
            // Neutral: the accent is kept for "your turn".
            theme::TEXT
        } else {
            theme::BORDER_STRONG
        }))
        .child(
            div()
                .size(px(16.))
                .rounded_full()
                .bg(c(theme::SURFACE))
                .shadow(theme::shadow_raised()),
        );
    let track = if on { track.justify_end() } else { track };
    if enabled {
        focusable(track).cursor_pointer().hover(|s| s.opacity(0.85))
    } else {
        track.opacity(0.5)
    }
}

/// `−  value  +`. The caller adds the clicks on `{id}-minus` and `{id}-plus`.
pub(crate) fn stepper(
    id: &str,
    value: SharedString,
    enabled: bool,
    minus: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    plus: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let side = |suffix: &str, label: &'static str| {
        let b = button(
            SharedString::from(format!("{id}-{suffix}")),
            label,
            BtnKind::Secondary,
        )
        .w(px(32.))
        .px_0();
        if enabled { b } else { b.opacity(0.5) }
    };
    let mut minus_btn = side("minus", "−");
    let mut plus_btn = side("plus", "+");
    if enabled {
        minus_btn =
            minus_btn.on_click(cx.listener(move |shell, _, window, cx| minus(shell, window, cx)));
        plus_btn =
            plus_btn.on_click(cx.listener(move |shell, _, window, cx| plus(shell, window, cx)));
    }
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(minus_btn)
        .child(
            div()
                .min_w(px(96.))
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
        .child(plus_btn)
}

pub(super) fn limit_text(limit: Option<u32>) -> SharedString {
    match limit {
        Some(n) => trn("ui.global.limit.n", n),
        None => tr("ui.global.limit.none"),
    }
}

/// One more, from "no limit" to 1.
pub(super) fn more(limit: Option<u32>) -> Option<u32> {
    Some(limit.map_or(1, |n| (n + 1).min(MAX_LIMIT)))
}

/// One less, from 1 to "no limit".
pub(super) fn less(limit: Option<u32>) -> Option<u32> {
    limit.and_then(|n| (n > 1).then(|| n - 1))
}

pub(crate) fn harness_label(harness: &str) -> SharedString {
    // Product names: not translated.
    match harness {
        "claude" => "Claude Code".into(),
        "codex" => "Codex".into(),
        other => other.to_owned().into(),
    }
}

/// A labelled switch row with its help line.
pub(crate) fn switch_row(label: &'static str, help: &'static str, switch: Stateful<Div>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
                .child(muted(tr(help))),
        )
        .child(switch)
}

/// A labelled stepper row with its help line.
pub(crate) fn stepper_row(label: &'static str, help: &'static str, stepper: Div) -> Div {
    div()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::MEDIUM)
                        .child(tr(label)),
                )
                .child(stepper),
        )
        .child(muted(tr(help)))
}
