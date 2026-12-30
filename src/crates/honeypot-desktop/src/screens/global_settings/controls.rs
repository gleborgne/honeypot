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

/// An on/off switch, `name` for a screen reader. Disabled while a save is on its way.
pub(crate) fn toggle(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    on: bool,
    enabled: bool,
) -> Stateful<Div> {
    let track = div()
        .id(id)
        .role(Role::Switch)
        .aria_label(name)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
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
        disabled(track)
    }
}

/// Which sides of a stepper still move `value`: neither while a save is on its way.
pub(crate) fn can_step(live: bool, value: u32, range: (u32, u32)) -> (bool, bool) {
    (live && value > range.0, live && value < range.1)
}

/// The same for a limit that starts at "no limit".
pub(super) fn can_step_limit(live: bool, limit: Option<u32>, max: u32) -> (bool, bool) {
    can_step(live, limit.unwrap_or(0), (0, max))
}

/// `−  value  +` for the setting `name`. `change` gets `true` for more, `false` for less; the
/// buttons are `{id}-minus` and `{id}-plus`.
pub(crate) fn stepper(
    id: &str,
    name: SharedString,
    value: SharedString,
    can: (bool, bool),
    change: impl Fn(&mut Shell, bool, &mut Window, &mut Context<Shell>) + 'static,
    cx: &mut Context<Shell>,
) -> Div {
    let change = std::rc::Rc::new(change);
    let side = |suffix: &str, glyph: AppIcon, label: &'static str, up: bool, live: bool| {
        let label = tr(label);
        let side = square_button(
            SharedString::from(format!("{id}-{suffix}")),
            glyph,
            vec![label.clone()],
            SquareKind::Outline,
        )
        .size(px(32.))
        .aria_label(SharedString::from(format!("{label} · {name}")));
        if !live {
            return disabled(side);
        }
        let change = change.clone();
        side.on_click(cx.listener(move |shell, _, window, cx| change(shell, up, window, cx)))
    };
    let less = side("minus", AppIcon::Less, "ui.stepper.less", false, can.0);
    let more = side("plus", AppIcon::Plus, "ui.stepper.more", true, can.1);
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_2()
        .child(less)
        .child(
            div()
                // Room for the longest value: the buttons of a card line up.
                .min_w(px(116.))
                .text_center()
                .font_weight(FontWeight::MEDIUM)
                .child(value),
        )
        .child(more)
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

/// A setting: its name and its help at the left, what changes it at the right.
pub(crate) fn setting_row(
    label: &'static str,
    help: &'static str,
    control: impl IntoElement,
) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .min_h(px(32.))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
                .child(muted(tr(help))),
        )
        .child(control)
}
