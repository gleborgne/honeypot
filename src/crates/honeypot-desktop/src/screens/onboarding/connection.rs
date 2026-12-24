//! The panels of the service: connecting, and connection failed with its cause.

use gpui_kit::*;

#[cfg(test)]
use super::Step;
use super::{mono_meta, page, panel_title, scroll};
use crate::app::Shell;
use crate::service_process::{self, Cause, Failure};
use honeypot_client::http::DEFAULT_PORT;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

pub(super) fn connecting() -> AnyElement {
    let page = page().items_center().child(
        card()
            .w_full()
            .p_6()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(status_dot(Some(theme::RUNNING)))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("ui.service.connecting")),
                    ),
            )
            .child(muted(tr("ui.service.connecting_help"))),
    );
    scroll("connecting", page)
}

/// One line for the failure: the global settings screen shows it next to the service state.
pub fn failure_text(failure: &Failure) -> String {
    let t = |key: &str, args: &[(&str, String)]| trf(key, args).to_string();
    match failure {
        _ if failure.cause() == Cause::PortBusy => t("ui.service.failure.port_in_use", &[]),
        Failure::NoBinary => t("ui.service.failure.no_binary", &[]),
        Failure::Spawn(detail) => t("ui.service.failure.spawn", &[("detail", detail.clone())]),
        Failure::Exited(_) => t("ui.service.failure.exited", &[]),
        Failure::Timeout => t("ui.service.failure.timeout", &[]),
        Failure::Lost => t("ui.service.failure.lost", &[]),
        Failure::Remote(url) => t("ui.service.failure.remote", &[("url", url.clone())]),
        Failure::StopRefused => t("ui.service.failure.stop_refused", &[]),
        Failure::TokenRefused => t("ui.service.failure.token_refused", &[]),
    }
}

/// Title, what happened and what to do, for the connection screen.
struct Explained {
    title: SharedString,
    lines: Vec<SharedString>,
    next: Vec<SharedString>,
    /// Another root folder may help (not for a busy port or a foreign service).
    root_may_help: bool,
}

fn explain(failure: &Failure, port: u16) -> Explained {
    let port_text = || port.to_string();
    match failure.cause() {
        Cause::PortBusy => Explained {
            title: trf("ui.service.cause.port.title", &[("port", port_text())]),
            lines: vec![tr("ui.service.cause.port.text")],
            next: vec![
                tr("ui.service.cause.port.next"),
                trf(
                    "ui.service.cause.port.other_port",
                    &[("port", port.saturating_add(1).to_string())],
                ),
            ],
            root_may_help: false,
        },
        Cause::ServiceNotFound => Explained {
            title: tr("ui.service.cause.missing.title"),
            lines: vec![tr("ui.service.cause.missing.text")],
            next: vec![tr("ui.service.cause.missing.next")],
            root_may_help: false,
        },
        Cause::TokenRefused => Explained {
            title: tr("ui.service.cause.token.title"),
            lines: vec![tr("ui.service.cause.token.text")],
            next: vec![tr("ui.service.cause.token.next")],
            root_may_help: false,
        },
        Cause::Other => Explained {
            title: tr("ui.service.cause.other.title"),
            lines: vec![failure_text(failure).into()],
            next: vec![tr("ui.service.cause.other.next")],
            root_may_help: matches!(failure, Failure::Exited(_) | Failure::Timeout),
        },
    }
}

pub(super) fn failed(shell: &Shell, failure: &Failure, cx: &mut Context<Shell>) -> AnyElement {
    let port = shell
        .service
        .url()
        .as_deref()
        .and_then(service_process::local_port)
        .unwrap_or(DEFAULT_PORT);
    let explained = explain(failure, port);
    let mut panel = card()
        .w_full()
        .p_6()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(icon_colored(AppIcon::CircleAlert, ICON, theme::DANGER))
                .child(panel_title(explained.title)),
        )
        .children(explained.lines.into_iter().map(|l| div().child(l)));
    if failure.cause() == Cause::Other
        && let Failure::Exited(output) = failure
        && !output.is_empty()
    {
        panel = panel
            .child(section_label(tr("ui.service.failure.output")))
            .child(mono_block(output.clone()));
    }
    panel = panel.child(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .pt_1()
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .children(explained.next.into_iter().map(|l| div().child(l))),
    );
    let log = service_process::data_layout().map(|l| l.service_log());
    if let Some(log) = log.as_ref().filter(|l| l.is_file()) {
        panel = panel.child(mono_meta(trf(
            "ui.service.log",
            &[("path", log.display().to_string())],
        )));
    }
    let mut actions = div().flex().flex_wrap().gap_2().pt_1().child(
        button_with_icon(
            "service-retry",
            AppIcon::Refresh,
            tr("ui.service.retry"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.service.start();
            cx.notify();
        })),
    );
    if let Some(log) = log.filter(|l| l.is_file()) {
        actions = actions.child(
            button(
                "service-open-log",
                tr("ui.service.open_log"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(move |_, _, _, cx| crate::opener::open_with_system(&log, cx))),
        );
    }
    if explained.root_may_help {
        actions = actions.child(
            button(
                "service-choose-root",
                tr("ui.service.choose_root"),
                BtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, _, cx| {
                shell.startup.choosing = true;
                cx.notify();
            })),
        );
    }
    scroll("service-failed", page().child(panel.child(actions)))
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the GPUI prelude has a `test` macro of its own.
    use super::{Failure, Step, explain};

    #[test]
    fn each_cause_says_what_to_do() {
        let busy = Failure::Exited("address already in use (os error 10048)".into());
        let e = explain(&busy, 7420);
        assert!(e.title.contains("7420"), "{}", e.title);
        assert!(e.next.iter().any(|l| l.contains("7421")));
        assert!(!e.root_may_help);
        for failure in [Failure::NoBinary, Failure::TokenRefused] {
            let e = explain(&failure, 7420);
            assert!(!e.next.is_empty() && !e.root_may_help);
        }
        // An unknown exit may come from the root folder: the screen offers another one.
        assert!(explain(&Failure::Exited("invalid root folder".into()), 7420).root_may_help);
        assert!(!explain(&Failure::Remote("http://10.0.0.2:7420".into()), 7420).root_may_help);
    }

    #[test]
    fn the_steps_are_in_order() {
        assert!(Step::Welcome < Step::Agents && Step::Agents < Step::Root);
        assert!(Step::Root < Step::Projects && Step::Projects < Step::Tastes);
        assert!(Step::Tastes < Step::Ready);
    }
}
