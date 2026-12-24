//! The two network cards, what is wrong with a channel, and the firewall of Windows.

use gpui_kit::*;
use honeypot_core::mobile::{MobileChannel, MobileChannelState, MobileStatus};

use super::requests::set_channel;
use crate::app::Shell;
use crate::screens::global_settings::{mono, toggle};
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::phones::{
    ChannelLook, channel_look, channel_name, lan_port, retry_wants, trouble_text,
};

pub(super) fn cards(shell: &Shell, status: &MobileStatus, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(channel_card(
            shell,
            MobileChannel::Tailscale,
            &status.tailscale,
            cx,
        ))
        .child(channel_card(shell, MobileChannel::Lan, &status.lan, cx))
}

fn channel_card(
    shell: &Shell,
    channel: MobileChannel,
    state: &MobileChannelState,
    cx: &mut Context<Shell>,
) -> Div {
    let (key, icon_name) = match channel {
        MobileChannel::Tailscale => ("tailscale", AppIcon::Web),
        MobileChannel::Lan => ("lan", AppIcon::Wifi),
    };
    let look = channel_look(state);
    let word = match look {
        ChannelLook::Off => tr("phones.switch.closed"),
        ChannelLook::Opening => tr("phones.switch.opening"),
        ChannelLook::Open => tr("phones.switch.open"),
        ChannelLook::Failing(_) if state.on => tr("phones.switch.failing"),
        ChannelLook::Failing(_) => tr("phones.switch.closed"),
    };
    let (on, enabled) = (state.on, !shell.phones.switching(channel));
    let mut switch = toggle(
        SharedString::from(format!("phones-switch-{key}")),
        on,
        enabled,
    )
    .role(Role::CheckBox)
    .aria_toggled(if on { Toggled::True } else { Toggled::False })
    .aria_label(trf(
        "phones.switch.tip",
        &[("channel", channel_name(channel))],
    ));
    if enabled {
        switch = switch.on_click(cx.listener(move |shell, _, window, cx| {
            // Opening Tailscale publishes a name: asked first.
            if channel == MobileChannel::Tailscale && !on {
                shell.phones.confirm_tailscale = true;
                cx.notify();
            } else {
                set_channel(shell, window, cx, channel, !on);
            }
        }));
    }
    let mut card = card().flex_1().min_w(px(320.)).p_4().gap_3().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(icon_colored(icon_name, ICON, theme::TEXT_SUBTLE))
            .child(
                div()
                    .flex_1()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(channel_name(channel)),
            )
            .child(muted(word))
            .child(switch),
    );
    if let Some(url) = &state.url {
        card = card.child(mono(url.clone()));
    }
    card = card
        .child(div().min_w_0().child(tr(&format!("phones.about.{key}"))))
        .child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .child(div().flex_none().pt(px(1.)).child(icon_colored(
                    AppIcon::Failure,
                    ICON,
                    theme::TEXT_SUBTLE,
                )))
                .child(
                    muted(tr(&format!("phones.warning.{key}")))
                        .flex_1()
                        .min_w_0(),
                ),
        );
    if let Some((what, todo)) = trouble_text(state) {
        let wanted = retry_wants(state);
        let mut retry = icon_button(
            SharedString::from(format!("phones-retry-{key}")),
            AppIcon::Refresh,
            tr("phones.retry"),
            IconBtnKind::Ghost,
        );
        if enabled {
            retry = retry.on_click(cx.listener(move |shell, _, window, cx| {
                set_channel(shell, window, cx, channel, wanted);
            }));
        }
        card = card.child(
            div()
                .flex()
                .items_start()
                .gap_2()
                .p_3()
                .rounded(theme::radius_small())
                .bg(c(theme::DANGER_BG))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(c(theme::DANGER))
                                .child(what),
                        )
                        .child(div().text_size(theme::text_secondary()).child(todo))
                        .children(state.detail.clone().map(detail)),
                )
                .child(retry),
        );
    }
    card
}

/// What the service or Tailscale answered, as it is.
pub(super) fn detail(text: String) -> Div {
    mono(text).min_w_0()
}

/// Windows blocks what listens on the network until a rule lets it in.
pub(super) fn firewall_card(
    shell: &Shell,
    status: &MobileStatus,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    if !cfg!(windows) || !status.lan.on {
        return None;
    }
    let port = lan_port(&status.lan);
    let allow = button_with_icon(
        "phones-firewall",
        AppIcon::Shield,
        tr("phones.firewall.allow"),
        BtnKind::Secondary,
    )
    .on_click(cx.listener(move |shell, _, _, cx| {
        shell.phones.firewall = Some(match crate::service_process::find_service_binary() {
            Some(program) => crate::opener::allow_in_firewall(&program, port),
            None => Err(tr("phones.firewall.no_program").to_string()),
        });
        cx.notify();
    }));
    let note = shell.phones.firewall.as_ref().map(|asked| match asked {
        Ok(()) => muted(tr("phones.firewall.asked")),
        Err(e) => muted(e.clone()).text_color(c(theme::DANGER)),
    });
    Some(
        card()
            .p_4()
            .gap_2()
            .child(section_label(tr("phones.firewall.title")))
            .child(div().child(trf("phones.firewall.text", &[("port", port.to_string())])))
            .child(muted(tr("phones.firewall.blocked")))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(allow)
                    .children(note),
            ),
    )
}
