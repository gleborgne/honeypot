//! "Pair a phone": the network, then the QR code of the address, the six digits and the time
//! they have left. The code is never in the QR: the person types it in the installed app.

use gpui_kit::*;
use honeypot_core::mobile::{MobileChannel, MobilePairing, MobileStatus};
use jiff::Timestamp;

use super::requests::{cancel_pairing, start_pairing};
use super::{Outcome, qr};
use crate::app::Shell;
use crate::screens::global_settings::mono;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::phones::{
    channel_name, code_groups, nothing_to_pair, pairable, picked, time_left,
};

pub(super) fn card_of(shell: &Shell, status: &MobileStatus, cx: &mut Context<Shell>) -> Div {
    let now = Timestamp::now();
    if let Some(window) = &status.pairing
        && let Some(left) = time_left(window.expires_at, now)
    {
        return open_window(shell, window, left, cx);
    }
    let open = pairable(status);
    let mut card = card()
        .p_4()
        .gap_3()
        .child(heading())
        .child(muted(tr("phones.pair.one_network")));
    match &shell.phones.outcome {
        Some(Outcome::Paired(name)) => {
            card = card.child(said(
                AppIcon::CircleCheck,
                theme::SUCCESS_TEXT,
                trf("phones.pair.paired", &[("name", name.clone())]),
            ));
        }
        Some(Outcome::Expired) => {
            card = card.child(said(
                AppIcon::Clock,
                theme::DANGER,
                tr("phones.pair.expired"),
            ));
        }
        None => {}
    }
    let Some(chosen) = picked(&open, shell.phones.choice) else {
        return card.child(div().child(SharedString::from(nothing_to_pair(status))));
    };
    if open.len() > 1 {
        card = card.child(
            div().flex().flex_wrap().gap_3().children(
                open.iter()
                    .map(|channel| network(*channel, *channel == chosen, cx)),
            ),
        );
    }
    let busy = shell.phones.busy;
    let mut show = button_with_icon(
        "phones-show-code",
        AppIcon::Phone,
        tr("phones.pair.show"),
        BtnKind::Primary,
    );
    show = if busy {
        show.opacity(0.6)
    } else {
        show.on_click(cx.listener(move |shell, _, window, cx| {
            start_pairing(shell, window, cx, chosen);
        }))
    };
    card.child(div().flex().child(show))
}

fn heading() -> Div {
    div()
        .text_size(theme::text_heading())
        .font_weight(FontWeight::SEMIBOLD)
        .child(tr("phones.pair.title"))
}

fn said(name: AppIcon, color: theme::Color, text: SharedString) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon_colored(name, ICON, color))
        .child(div().flex_1().font_weight(FontWeight::MEDIUM).child(text))
}

/// One of the two networks a phone can be paired on.
fn network(channel: MobileChannel, on: bool, cx: &mut Context<Shell>) -> Stateful<Div> {
    let (id, note) = match channel {
        MobileChannel::Tailscale => ("phones-network-tailscale", "phones.pair.note_tailscale"),
        MobileChannel::Lan => ("phones-network-lan", "phones.pair.note_lan"),
    };
    let dot = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(16.))
        .rounded_full()
        .border_1()
        .border_color(c(if on {
            theme::TEXT
        } else {
            theme::BORDER_STRONG
        }))
        .children(on.then(|| div().size(px(8.)).rounded_full().bg(c(theme::TEXT))));
    focusable(
        div()
            .id(id)
            .flex()
            .flex_1()
            .min_w(px(260.))
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .border_1()
            .border_color(c(if on { theme::TEXT } else { theme::BORDER }))
            .rounded(theme::radius())
            .cursor_pointer()
            .role(Role::RadioButton)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .aria_label(channel_name(channel)),
    )
    .child(dot)
    .child(
        div()
            .flex()
            .flex_col()
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(channel_name(channel)),
            )
            .child(muted(tr(note))),
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.phones.choice = Some(channel);
        cx.notify();
    }))
}

/// The six digits, large and spread out, in two halves.
fn digits(code: &str) -> Div {
    let halves = code_groups(code);
    div()
        .flex()
        .gap_4()
        .font_family(theme::mono())
        .text_size(theme::text_page_title())
        .font_weight(FontWeight::SEMIBOLD)
        .children(halves.split(' ').map(|half| {
            div()
                .flex()
                .gap_2()
                .children(half.chars().map(|digit| div().child(digit.to_string())))
        }))
}

fn open_window(
    shell: &Shell,
    window: &MobilePairing,
    left: String,
    cx: &mut Context<Shell>,
) -> Div {
    let channel = window.channel;
    let busy = shell.phones.busy;
    let mut renew = icon_button(
        "phones-new-code",
        AppIcon::Refresh,
        tr("phones.pair.new_code"),
        IconBtnKind::Ghost,
    );
    let mut close = icon_button(
        "phones-cancel-code",
        AppIcon::Close,
        tr("phones.pair.cancel"),
        IconBtnKind::Ghost,
    );
    if !busy {
        renew = renew.on_click(cx.listener(move |shell, _, window, cx| {
            start_pairing(shell, window, cx, channel);
        }));
        close = close.on_click(cx.listener(|shell, _, window, cx| {
            cancel_pairing(shell, window, cx);
        }));
    }
    // Only an HTTPS page can be added to the home screen as an app.
    let steps: &[&str] = match channel {
        MobileChannel::Tailscale => &[
            "phones.pair.scan",
            "phones.pair.install",
            "phones.pair.type_app",
        ],
        MobileChannel::Lan => &["phones.pair.scan", "phones.pair.type_page"],
    };
    let label = trf("phones.pair.qr", &[("url", window.url.clone())]);
    card().p_4().child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_6()
            .children(qr::picture(&window.url, label))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w(px(320.))
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(heading())
                            .child(muted(channel_name(channel)).flex_1())
                            .child(renew)
                            .child(close),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(steps.iter().enumerate().map(|(n, step)| {
                                div()
                                    .flex()
                                    .gap_2()
                                    .child(div().flex_none().child(format!("{}.", n + 1)))
                                    .child(div().flex_1().child(tr(step)))
                            })),
                    )
                    .child(digits(&window.code))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(icon_colored(AppIcon::Clock, ICON, theme::TEXT_SUBTLE))
                            .child(muted(trf("phones.pair.time_left", &[("time", left)]))),
                    )
                    .child(mono(window.url.clone())),
            ),
    )
}
