//! The cards of the service, the language and the notifications.

use gpui_kit::*;

use super::controls::{mono, page_card, row, toggle};
use super::requests::{change_root, save, set_language};
use crate::app::Shell;
use crate::screens::onboarding;
use crate::screens::startup_switch::startup_switch;
use crate::service_process::ServiceState;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{LANGUAGES, tr, trf};
use honeypot_ui::theme::{self, c};

/// Step of the long-wait delay, in minutes.
pub(super) const LONG_WAIT_STEP: u32 = 5;

pub(super) fn service_card(
    shell: &Shell,
    view: &GlobalSettings,
    busy: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let state = shell.service.state();
    let attached = shell.service.is_attached();
    let state_text = match &state {
        ServiceState::Running { .. } if attached => match shell.service.machine() {
            Some(m) => trf("ui.global.service.on_machine", &[("name", m.name)]),
            None => tr("ui.global.service.external"),
        },
        ServiceState::Connecting if attached => tr("ui.service.reaching"),
        ServiceState::Running { managed: true } => tr("ui.global.service.managed"),
        ServiceState::Running { managed: false } => tr("ui.global.service.external"),
        ServiceState::Connecting => tr("ui.service.connecting"),
        ServiceState::NeedsRoot => tr("ui.service.needs_root"),
        ServiceState::Failed(f) => onboarding::failure_text(f).into(),
    };
    let root_name = view
        .active_root
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| view.active_root.display().to_string());
    let overridden = view.root_source == RootSource::Override;

    let mut change = button(
        "global-root-change",
        tr("ui.global.root.change"),
        BtnKind::Secondary,
    );
    if overridden || busy {
        change = change.opacity(0.5);
    } else {
        change = change.on_click(cx.listener(|_, _, window, cx| change_root(window, cx)));
    }
    let data_dir = view.data_dir.clone();
    let mut card = page_card("ui.global.service")
        .child(
            row(tr("ui.global.service.state"))
                .child(onboarding::service_chip_content(shell))
                .child(muted(state_text)),
        )
        .child(
            row(tr("ui.global.root"))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(div().font_weight(FontWeight::MEDIUM).child(root_name))
                        .child(mono(view.active_root.display().to_string())),
                )
                // The folder is on the other machine: no dialog of this computer can choose it.
                .children((!attached).then_some(change)),
        );
    if attached {
        card = card.child(muted(tr("ui.global.service.attached_help")));
    } else if overridden {
        card = card.child(muted(tr("ui.global.root.overridden")));
    }
    if let Some(error) = &shell.global.root_error {
        card = card.child(
            div()
                .text_color(c(theme::DANGER))
                .text_size(theme::text_secondary())
                .child(error.clone()),
        );
    }
    if view.restart_required {
        let saved = view
            .settings
            .root
            .as_ref()
            .map(|r| r.display().to_string())
            .unwrap_or_default();
        let restarting = matches!(state, ServiceState::Connecting);
        let mut restart = button(
            "global-restart",
            tr("ui.global.restart.action"),
            BtnKind::Primary,
        );
        restart = if restarting {
            restart.opacity(0.5)
        } else {
            restart.on_click(cx.listener(|shell, _, _, cx| {
                shell.service.restart();
                cx.notify();
            }))
        };
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .p_3()
                .rounded(theme::radius_small())
                .bg(theme::accent_soft())
                .border_1()
                .border_color(c(theme::ACCENT))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(c(theme::ACCENT_TEXT_ON_SOFT))
                                .child(tr("ui.global.restart.title")),
                        )
                        .child(mono(trf("ui.global.restart.detail", &[("path", saved)]))),
                )
                .children((!attached).then_some(restart)),
        );
    }
    let card = card.child(
        row(tr("ui.global.data_dir"))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(mono(view.data_dir.display().to_string())),
            )
            .children((!attached).then(|| {
                button("global-data-open", tr("ui.global.open"), BtnKind::Secondary).on_click(
                    cx.listener(move |_, _, _, cx| crate::opener::open_with_system(&data_dir, cx)),
                )
            })),
    );
    // The guide and the start with the session set up this computer.
    if attached {
        return card;
    }
    card.children(startup_switch(cx)).child(
        div().flex().child(
            button_with_icon(
                "global-guide",
                AppIcon::Home,
                tr("ui.guide.again"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|shell, _, _, cx| onboarding::open_again(shell, cx))),
        ),
    )
}

pub(super) fn language_card(view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let current = view.settings.language.clone();
    let mut choices = div().flex().gap_2();
    let mut options: Vec<(Option<&'static str>, SharedString)> =
        vec![(None, tr("ui.global.language.system"))];
    options.extend(
        LANGUAGES
            .iter()
            .map(|(code, label)| (Some(*code), SharedString::from(*label))),
    );
    for (code, label) in options {
        let selected = current.as_deref() == code;
        let mut item = choice(
            SharedString::from(format!("lang-{}", code.unwrap_or("system"))),
            label,
            selected,
        );
        if !busy && !selected {
            item = item.on_click(
                cx.listener(move |shell, _, window, cx| set_language(shell, code, window, cx)),
            );
        }
        choices = choices.child(item);
    }
    page_card("ui.global.language")
        .child(choices)
        .child(muted(tr("ui.global.language.help")))
}

pub(super) fn notifications_card(
    view: &GlobalSettings,
    busy: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let n = view.settings.notifications;
    type Flip = fn(&mut NotificationSettings);
    let switches: [(&str, &str, &str, bool, Flip); 5] = [
        (
            "approval",
            "ui.global.notify.approval",
            "ui.global.notify.approval_help",
            n.approval,
            |n| n.approval = !n.approval,
        ),
        (
            "question",
            "ui.global.notify.question",
            "ui.global.notify.question_help",
            n.question,
            |n| n.question = !n.question,
        ),
        (
            "review",
            "ui.global.notify.review",
            "ui.global.notify.review_help",
            n.review,
            |n| n.review = !n.review,
        ),
        (
            "finished",
            "ui.global.notify.finished",
            "ui.global.notify.finished_help",
            n.finished,
            |n| n.finished = !n.finished,
        ),
        (
            "stalled",
            "ui.global.notify.stalled",
            "ui.global.notify.stalled_help",
            n.stalled,
            |n| n.stalled = !n.stalled,
        ),
    ];
    let mut card = page_card("ui.global.notifications");
    for (id, label, help, on, flip) in switches {
        let mut switch = toggle(SharedString::from(format!("notify-{id}")), on, !busy);
        if !busy {
            switch = switch.on_click(cx.listener(move |shell, _, window, cx| {
                save(shell, window, cx, |s| flip(&mut s.notifications));
            }));
        }
        card = card.child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(div().font_weight(FontWeight::MEDIUM).child(tr(label)))
                        .child(muted(tr(help))),
                )
                .child(switch),
        );
    }
    card
}
