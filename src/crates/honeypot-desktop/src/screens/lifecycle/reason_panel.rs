//! The "why" panel: failure, interruption or paused quota.

use gpui_kit::*;
use honeypot_core::ExecutionStatus;

use super::action_bar::action_button;
use super::{run, show_error};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::accounts::quota_name;
use honeypot_view::viewmodel::{self};

// ---------------------------------------------------------------- why panel

/// Why the execution failed, stopped or waits, and what to do about it.
pub fn reason_panel(shell: &Shell, exec: &ExecutionView, cx: &mut Context<Shell>) -> Option<Div> {
    let (title, help) = viewmodel::reason_keys(exec.status)?;
    let danger = matches!(exec.status, ExecutionStatus::Failed);
    let (bg, border, fg) = if danger {
        (
            c(theme::DANGER_BG),
            c(theme::DANGER_BORDER),
            c(theme::DANGER),
        )
    } else {
        (
            theme::accent_soft(),
            c(theme::ACCENT),
            c(theme::ACCENT_TEXT_ON_SOFT),
        )
    };
    // The one of an interruption is for developers, in English: the title says it.
    let reason = (exec.status != ExecutionStatus::Interrupted).then(|| {
        let reason = exec.reason.clone();
        reason.unwrap_or_else(|| tr("ui.lifecycle.reason.none").to_string())
    });
    let mut panel = div()
        .flex()
        .flex_col()
        .gap_1()
        .mx_5()
        .mt_3()
        .p_3()
        .rounded(theme::radius())
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(
            div()
                .text_size(theme::text_meta())
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(fg)
                .child(tr(title)),
        )
        .children(reason.map(|reason| {
            div()
                .text_size(theme::text_secondary())
                .font_family(theme::mono())
                .child(reason)
        }));
    if let Some(help) = help {
        panel = panel.child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(help)),
        );
    }
    if exec.status == ExecutionStatus::PausedQuota {
        for quota in shell.cockpit.life.quotas.iter().filter(|q| q.paused) {
            let name = quota.quota.clone();
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .mt_1()
                    .child(
                        div()
                            .flex_1()
                            .text_size(theme::text_secondary())
                            .font_weight(FontWeight::MEDIUM)
                            .child(trf(
                                "ui.lifecycle.quota.paused",
                                &[(
                                    "quota",
                                    quota_name(&shell.open_side().accounts, &quota.quota),
                                )],
                            )),
                    )
                    .child(
                        action_button(
                            shell,
                            "retry-quota",
                            AppIcon::Refresh,
                            tr("ui.lifecycle.action.retry_now"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                let name = name.clone();
                                run(
                                    this,
                                    "retry-quota",
                                    window,
                                    cx,
                                    move |client| client.retry_quota(&name),
                                    show_error,
                                );
                            },
                        )),
                    ),
            );
        }
    }
    Some(panel)
}
