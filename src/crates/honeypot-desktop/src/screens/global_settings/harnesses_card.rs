//! The card of the harnesses: their health and their limits.

use gpui_kit::*;

use super::cards::LONG_WAIT_STEP;
use super::controls::{harness_label, less, limit_text, mono, more, row, stepper};
use super::requests::{check_harnesses, save};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};

fn health_row(h: &HarnessHealth) -> Div {
    let (color, state): (theme::Color, SharedString) = match (h.installed, h.logged_in) {
        (false, _) => (
            theme::DANGER,
            trf(
                "ui.global.health.missing",
                &[("program", h.program.clone())],
            ),
        ),
        (true, Some(false)) => (theme::ACCENT, tr("ui.global.health.logged_out")),
        (true, None) => (theme::SUCCESS, tr("ui.global.health.unknown_login")),
        (true, Some(true)) => (theme::SUCCESS, tr("ui.global.health.ready")),
    };
    let mut info = div().flex().flex_col().flex_1().min_w_0().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .child(
                div()
                    .font_weight(FontWeight::MEDIUM)
                    .child(harness_label(&h.harness)),
            )
            .child(muted(state)),
    );
    let detail = match (&h.version, &h.path) {
        (Some(v), Some(p)) => Some(format!("{v} · {}", p.display())),
        (None, Some(p)) => Some(p.display().to_string()),
        (Some(v), None) => Some(v.clone()),
        (None, None) => None,
    };
    if let Some(detail) = detail {
        info = info.child(mono(detail));
    }
    div()
        .flex()
        .items_center()
        .gap_3()
        .child(status_dot(Some(color)))
        .child(info)
}

pub(super) fn harnesses_card(
    shell: &Shell,
    view: &GlobalSettings,
    busy: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let checking = shell.global.checking;
    let mut check = button(
        "global-check",
        if checking {
            tr("ui.global.health.checking")
        } else {
            tr("ui.global.health.check")
        },
        BtnKind::Ghost,
    );
    check = if checking {
        check.opacity(0.6)
    } else {
        check.on_click(cx.listener(|shell, _, window, cx| check_harnesses(shell, window, cx)))
    };
    let mut card = card().p_4().gap_3().child(
        div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .child(section_label(tr("ui.global.harnesses"))),
            )
            .child(check),
    );
    match &shell.global.health {
        None => card = card.child(muted(tr("ui.global.health.checking"))),
        Some(list) => {
            for h in list {
                let key = h.harness.clone();
                let limit = view.settings.harness_limits.per_harness.get(&key).copied();
                let (k1, k2) = (key.clone(), key.clone());
                card = card.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(health_row(h).flex_1())
                        .child(stepper(
                            &format!("limit-{key}"),
                            limit_text(limit),
                            !busy,
                            move |shell, window, cx| {
                                let k = k1.clone();
                                save(shell, window, cx, move |s| set_limit(s, &k, less(limit)))
                            },
                            move |shell, window, cx| {
                                let k = k2.clone();
                                save(shell, window, cx, move |s| set_limit(s, &k, more(limit)))
                            },
                            cx,
                        )),
                );
            }
        }
    }
    let total = view.settings.harness_limits.total;
    let wait = view.settings.long_wait_minutes;
    card.child(div().h(px(1.)).bg(c(theme::BORDER)))
        .child(
            row(tr("ui.global.limit.total"))
                .child(div().flex_1())
                .child(stepper(
                    "limit-total",
                    limit_text(total),
                    !busy,
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.harness_limits.total = less(total)
                        })
                    },
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.harness_limits.total = more(total)
                        })
                    },
                    cx,
                )),
        )
        .child(muted(tr("ui.global.limit.help")))
        .child(
            row(tr("ui.global.long_wait"))
                .child(div().flex_1())
                .child(stepper(
                    "long-wait",
                    match wait {
                        Some(m) => trn("ui.global.long_wait.minutes", m),
                        None => tr("ui.global.long_wait.off"),
                    },
                    !busy,
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.long_wait_minutes =
                                wait.and_then(|m| (m > LONG_WAIT_STEP).then(|| m - LONG_WAIT_STEP))
                        })
                    },
                    move |shell, window, cx| {
                        save(shell, window, cx, move |s| {
                            s.long_wait_minutes = Some(wait.map_or(LONG_WAIT_STEP, |m| {
                                (m + LONG_WAIT_STEP).min(honeypot_store::MAX_LONG_WAIT_MINUTES)
                            }))
                        })
                    },
                    cx,
                )),
        )
        .child(muted(tr("ui.global.long_wait.help")))
}

pub(super) fn set_limit(settings: &mut MachineSettings, harness: &str, limit: Option<u32>) {
    let per = &mut settings.harness_limits.per_harness;
    match limit {
        Some(n) => {
            per.insert(harness.to_owned(), n);
        }
        None => {
            per.remove(harness);
        }
    }
}
