//! The paired phones, then what a phone can and cannot do.

use gpui_kit::*;
use honeypot_core::mobile::{MobileDevice, MobileStatus};
use jiff::Timestamp;

use super::named;
use crate::app::Shell;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::phones::phone_line;

pub(super) fn list(shell: &Shell, status: &MobileStatus, cx: &mut Context<Shell>) -> Div {
    let title = section_label(tr("phones.list.title"));
    if status.devices.is_empty() {
        return card()
            .p_4()
            .gap_3()
            .child(title)
            .child(muted(tr("phones.list.empty")));
    }
    let mut rows = card().child(title.px_4().pt_4().pb_3());
    let now = Timestamp::now();
    for device in &status.devices {
        rows = rows.child(row(shell, device, now, cx));
    }
    rows
}

fn row(shell: &Shell, device: &MobileDevice, now: Timestamp, cx: &mut Context<Shell>) -> Div {
    let mut revoke = icon_button(
        SharedString::from(format!("phones-revoke-{}", device.id)),
        AppIcon::Trash,
        named("phones.list.revoke", &device.name),
        IconBtnKind::Danger,
    );
    if shell.phones.busy {
        revoke = disabled(revoke);
    } else {
        let device = device.clone();
        revoke = revoke.on_click(cx.listener(move |shell, _, _, cx| {
            shell.phones.revoke = Some(device.clone());
            cx.notify();
        }));
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .px_4()
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .child(icon_colored(AppIcon::Phone, ICON, theme::TEXT_SUBTLE))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(device.name.clone()),
                )
                .child(muted(phone_line(device, now))),
        )
        .child(revoke)
}

pub(super) fn rights() -> Div {
    let column = |title: &str, text: &str| {
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w(px(280.))
            .gap_1()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(tr(title)))
            .child(muted(tr(text)))
    };
    div()
        .flex()
        .flex_wrap()
        .gap_6()
        .child(column("phones.can.title", "phones.can.text"))
        .child(column("phones.cannot.title", "phones.cannot.text"))
}
