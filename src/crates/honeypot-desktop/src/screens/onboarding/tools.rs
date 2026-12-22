//! Step 1 of the first run: the tools installed on this machine.

use std::time::Duration;

use gpui_kit::component::Icon;
use gpui_kit::*;

use super::{Step, mono_meta, page, scroll, stepper};
use crate::app::Shell;
use crate::harness_check;
use honeypot_client::HarnessHealth;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};

/// Checks the harnesses again and redraws when the answer is there.
fn check_again(window: &mut Window, cx: &mut Context<Shell>) {
    harness_check::recheck();
    cx.notify();
    cx.spawn_in(window, async move |this, cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let checking = harness_check::checking();
            if this.update(cx, |_, cx| cx.notify()).is_err() || !checking {
                break;
            }
        }
    })
    .detach();
}

// ---------------------------------------------------------------- step 1: tools

/// The command of a missing harness, with a copy button.
fn install_hint(harness: &str, cx: &mut Context<Shell>) -> Option<Div> {
    let command = harness_check::install_command(harness)?;
    let copy = icon_button(
        SharedString::from(format!("onboarding-copy-{harness}")),
        AppIcon::Copy,
        tr("ui.onboarding.tools.copy"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |_, _, _, cx| {
        cx.write_to_clipboard(ClipboardItem::new_string(command.to_owned()));
    }));
    Some(
        div()
            .flex()
            .flex_col()
            .gap_1()
            .child(muted(tr("ui.onboarding.tools.install")))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(mono_block(command).flex_1().min_w_0().py_2())
                    .child(copy),
            ),
    )
}

/// One harness: found (version, path) or not found (how to install it).
fn tool_row(h: &HarnessHealth, cx: &mut Context<Shell>) -> Div {
    let name = harness_check::label(&h.harness).to_owned();
    let (mark, status): (Icon, SharedString) = if h.installed {
        let status = match (&h.logged_in, &h.version) {
            (Some(false), _) => trf(
                "ui.onboarding.tools.logged_out",
                &[("program", h.harness.clone())],
            ),
            (_, Some(version)) => trf(
                "ui.onboarding.tools.found_version",
                &[("version", version.clone())],
            ),
            (_, None) => tr("ui.onboarding.tools.found"),
        };
        (
            icon_colored(AppIcon::CircleCheck, ICON, theme::SUCCESS),
            status,
        )
    } else {
        (
            icon_colored(AppIcon::CircleX, ICON, theme::TEXT_SUBTLE),
            tr("ui.onboarding.tools.missing"),
        )
    };
    let mut info = div().flex().flex_col().gap_1().flex_1().min_w_0().child(
        div()
            .flex()
            .flex_wrap()
            .items_baseline()
            .gap_x_2()
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .child(muted(status)),
    );
    if let Some(path) = h.path.as_ref().filter(|_| h.installed) {
        info = info.child(mono_meta(path.display().to_string()));
    }
    if !h.installed
        && let Some(hint) = install_hint(&h.harness, cx)
    {
        info = info.child(div().pt_1().child(hint));
    }
    div()
        .flex()
        .items_start()
        .gap_3()
        .py_3()
        .child(div().pt(px(2.)).child(mark))
        .child(info)
}

/// A harness while the check runs.
fn checking_row(harness: &str) -> Div {
    div()
        .flex()
        .items_center()
        .gap_3()
        .py_3()
        .child(div().px(px(3.)).child(status_dot(Some(theme::RUNNING))))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .child(harness_check::label(harness).to_owned()),
        )
        .child(muted(tr("ui.onboarding.tools.checking")))
}

pub(super) fn tools(cx: &mut Context<Shell>) -> AnyElement {
    let health = harness_check::health();
    let checking = harness_check::checking();
    let mut list = div().flex().flex_col();
    match &health {
        Some(health) if !checking => {
            for (i, h) in health.iter().enumerate() {
                let row = tool_row(h, cx);
                list = list.child(if i > 0 {
                    row.border_t_1().border_color(c(theme::BORDER))
                } else {
                    row
                });
            }
        }
        _ => {
            for (i, harness) in harness_check::KNOWN.iter().enumerate() {
                let row = checking_row(harness);
                list = list.child(if i > 0 {
                    row.border_t_1().border_color(c(theme::BORDER))
                } else {
                    row
                });
            }
        }
    }
    let found = health
        .as_deref()
        .map_or(0, |h| h.iter().filter(|h| h.installed).count());
    let missing = health
        .as_deref()
        .map_or(0, |h| h.iter().filter(|h| !h.installed).count());
    let mut panel = card()
        .w_full()
        .px_5()
        .pt_4()
        .pb_2()
        .gap_1()
        .child(
            div()
                .flex()
                .flex_wrap()
                .items_baseline()
                .justify_between()
                .gap_2()
                .child(section_label(tr("ui.onboarding.tools.heading")))
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr("ui.onboarding.tools.no_quota")),
                ),
        )
        .child(list);
    // What the result means, in one or two sentences.
    let summary = match (checking || health.is_none(), found, missing) {
        (true, _, _) => None,
        (false, 0, _) => Some(tr("ui.onboarding.tools.none")),
        (false, _, 0) => None,
        (false, _, _) => Some(tr("ui.onboarding.tools.some")),
    };
    if let Some(summary) = summary {
        panel = panel.child(
            div()
                .py_3()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(summary),
        );
    }
    let mut actions = div().flex().flex_wrap().items_center().gap_2().child(
        button_with_icon(
            "onboarding-tools-continue",
            AppIcon::ChevronRight,
            tr("ui.onboarding.tools.continue"),
            BtnKind::Primary,
        )
        .on_click(cx.listener(|shell, _, _, cx| {
            shell.startup.step = Step::Root;
            cx.notify();
        })),
    );
    if checking {
        actions = actions.child(disabled(button_with_icon(
            "onboarding-tools-recheck",
            AppIcon::Refresh,
            tr("ui.onboarding.tools.checking"),
            BtnKind::Secondary,
        )));
    } else if missing > 0 {
        actions = actions.child(
            button_with_icon(
                "onboarding-tools-recheck",
                AppIcon::Refresh,
                tr("ui.onboarding.tools.check_again"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|_, _, window, cx| check_again(window, cx))),
        );
    }
    if found == 0 && !checking && health.is_some() {
        actions = actions.child(muted(tr("ui.onboarding.tools.later")));
    }
    let page = page()
        .child(stepper(Step::Tools))
        .child(page_title(tr("ui.onboarding.title")))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.onboarding.tools.intro1"))
                .child(tr("ui.onboarding.tools.intro2")),
        )
        .child(panel)
        .child(actions);
    scroll("onboarding-tools", page)
}
