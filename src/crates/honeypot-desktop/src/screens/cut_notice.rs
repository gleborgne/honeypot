//! The grey band of a service that no longer answers: what is on screen is the last state known,
//! from when it is, and when the app tries again. It hides nothing. A screen reads the cut itself
//! with [`crate::store::Store::known`].

use std::time::Instant;

use gpui_kit::*;
use jiff::Timestamp;

use crate::app::Shell;
use crate::service_process::ServiceState;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::KnownState;

/// On the Board, between its title and the rest of the page.
pub fn band(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let band = words(shell, cx)?;
    Some(
        band.border_1()
            .border_color(c(theme::BORDER))
            .rounded(theme::radius_section()),
    )
}

/// On the other screens, under the header.
pub fn strip(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let band = words(shell, cx)?;
    Some(band.flex_none().border_b_1().border_color(c(theme::BORDER)))
}

fn words(shell: &Shell, cx: &mut Context<Shell>) -> Option<Div> {
    let known = shell.store.known()?;
    let outage = shell.store.outage.as_ref()?;
    let trying = shell.service.state() == ServiceState::Connecting;
    let next = if trying {
        tr("ui.board.cut.trying").to_string()
    } else {
        outage.next_try(Instant::now())
    };
    let retry = button("cut-retry", tr("ui.machines.retry"), BtnKind::Secondary)
        .flex_none()
        .font_weight(FontWeight::SEMIBOLD);
    let retry = if trying {
        disabled(retry)
    } else {
        retry.on_click(cx.listener(|this, _, _, cx| {
            this.retry_service();
            cx.notify();
        }))
    };
    Some(
        div()
            .flex()
            .items_center()
            .gap_3()
            .pl_4()
            .pr_3()
            .py(px(11.))
            .bg(c(theme::SURFACE_SOFT))
            .child(icon_colored(AppIcon::Offline, ICON, theme::DANGER).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .child(known.band(Timestamp::now()))
                    .child(
                        div()
                            .text_size(theme::text_meta())
                            .text_color(c(theme::TEXT_SUBTLE))
                            .child(format!("{} {next}", KnownState::hint())),
                    ),
            )
            .child(retry),
    )
}

/// Why a button that writes does nothing now.
pub fn refused() -> SharedString {
    KnownState::refused().into()
}

/// The tooltip of an icon that writes: its name, then why it does nothing.
pub fn named(label: SharedString, cut: bool) -> Vec<SharedString> {
    let why = cut.then(refused);
    [label].into_iter().chain(why).collect()
}

/// [`writing`] for the dark button of a card.
pub fn writing_main(
    button: Stateful<Div>,
    cut: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    if cut {
        let button = with_tooltip(disabled_primary(button), refused());
        button.on_click(|_, _, cx| cx.stop_propagation())
    } else {
        writing(button, false, cx, act)
    }
}

/// A text button that writes, inside something that takes the clicks too. While nobody would take
/// the answer it stays where it is, faded, and says why.
pub fn writing(
    button: Stateful<Div>,
    cut: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let button = writing_icon(button, cut, cx, act);
    if cut {
        with_tooltip(button, refused())
    } else {
        button
    }
}

/// The same for an icon button, whose tooltip is [`named`].
pub fn writing_icon(
    button: Stateful<Div>,
    cut: bool,
    cx: &mut Context<Shell>,
    act: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let button = if cut { disabled(button) } else { button };
    button.on_click(cx.listener(move |this, _, window, cx| {
        cx.stop_propagation();
        if !cut {
            act(this, window, cx);
        }
    }))
}
