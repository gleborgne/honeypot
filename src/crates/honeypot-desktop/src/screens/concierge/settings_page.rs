//! The settings page of the concierge: schedule, state, layout.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use jiff::Timestamp;

use super::ConciergeState;
use super::agent_card::{agent_card, create_card, error_card};
use super::requests::{load, save_settings};
use crate::app::Shell;
use crate::screens::global_settings::{can_step, page_card, setting_row, stepper, toggle};
use crate::screens::{catalog_kit::saved_note, config_page};
use honeypot_client::concierge::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel;

/// One press on the budget of the concierges of the tasks.
const TASK_WAKEUPS_STEP: u32 = 50;

fn schedule_card(
    st: &ConciergeState,
    settings: &ConciergeSettings,
    cx: &mut Context<Shell>,
) -> Div {
    let busy = st.saving;
    let live = !busy && settings.enabled;
    let mut enabled = toggle(
        "concierge-enabled",
        tr("ui.concierge.settings.switch"),
        settings.enabled,
        !busy,
    );
    if !busy {
        enabled = enabled.on_click(cx.listener(|shell, _, window, cx| {
            save_settings(shell, window, cx, |s| s.enabled = !s.enabled)
        }));
    }
    let time_row = div()
        .flex()
        .items_center()
        .gap_2()
        .child(div().w(px(120.)).child(Input::new(&st.time)))
        .child(
            icon_button(
                "concierge-time-save",
                AppIcon::Save,
                tr("ui.concierge.settings.digest_time_save"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(|shell, _, window, cx| {
                let typed = shell.concierge_page.time.read(cx).value().to_string();
                match normalize_digest_time(&typed) {
                    Some(time) => {
                        shell.concierge_page.time_error = false;
                        shell
                            .concierge_page
                            .time
                            .update(cx, |input, cx| input.set_value(time.clone(), window, cx));
                        save_settings(shell, window, cx, move |s| s.digest_time = time);
                    }
                    None => shell.concierge_page.time_error = true,
                }
                cx.notify();
            })),
        );
    let time_error = st
        .time_error
        .then(|| config_page::failed(tr("ui.concierge.settings.digest_time_invalid")));

    let wakeups = settings.max_wakeups_per_day;
    let minutes = settings.max_wake_minutes;
    let task_wakeups = settings.max_task_wakeups_per_day;
    page_card("ui.concierge.settings.schedule")
        .child(setting_row(
            "ui.concierge.settings.switch",
            "ui.concierge.settings.switch_help",
            enabled,
        ))
        .child(setting_row(
            "ui.concierge.settings.digest_time",
            "ui.concierge.settings.digest_time_help",
            time_row,
        ))
        .children(time_error)
        .child(setting_row(
            "ui.concierge.settings.max_wakeups",
            "ui.concierge.settings.max_wakeups_help",
            stepper(
                "concierge-wakeups",
                tr("ui.concierge.settings.max_wakeups"),
                trn("ui.concierge.settings.max_wakeups_value", wakeups),
                can_step(live, wakeups, (1, MAX_WAKEUPS_PER_DAY)),
                move |shell, up, window, cx| {
                    let to = if up {
                        wakeups + 1
                    } else {
                        wakeups.saturating_sub(1)
                    };
                    save_settings(shell, window, cx, move |s| {
                        s.max_wakeups_per_day = to.clamp(1, MAX_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(setting_row(
            "ui.concierge.settings.max_task_wakeups",
            "ui.concierge.settings.max_task_wakeups_help",
            stepper(
                "concierge-task-wakeups",
                tr("ui.concierge.settings.max_task_wakeups"),
                if task_wakeups == 0 {
                    tr("ui.concierge.settings.max_task_wakeups_none")
                } else {
                    trn("ui.concierge.settings.max_wakeups_value", task_wakeups)
                },
                can_step(live, task_wakeups, (0, MAX_TASK_WAKEUPS_PER_DAY)),
                move |shell, up, window, cx| {
                    let to = if up {
                        task_wakeups + TASK_WAKEUPS_STEP
                    } else {
                        task_wakeups.saturating_sub(TASK_WAKEUPS_STEP)
                    };
                    save_settings(shell, window, cx, move |s| {
                        s.max_task_wakeups_per_day = to.clamp(0, MAX_TASK_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(setting_row(
            "ui.concierge.settings.max_minutes",
            "ui.concierge.settings.max_minutes_help",
            stepper(
                "concierge-minutes",
                tr("ui.concierge.settings.max_minutes"),
                trn("ui.concierge.settings.max_minutes_value", minutes),
                can_step(live, minutes, (1, MAX_WAKE_MINUTES)),
                move |shell, up, window, cx| {
                    let to = if up {
                        minutes + 1
                    } else {
                        minutes.saturating_sub(1)
                    };
                    save_settings(shell, window, cx, move |s| {
                        s.max_wake_minutes = to.clamp(1, MAX_WAKE_MINUTES)
                    })
                },
                cx,
            ),
        ))
}

/// A `label  value` line of the state card.
fn state_line(label: &'static str, value: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_baseline()
        .gap_3()
        .min_h(px(24.))
        .child(
            div()
                .w(px(180.))
                .flex_none()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr(label)),
        )
        .child(div().flex_1().min_w_0().child(value.into()))
}

fn state_card(view: &ConciergeView) -> Div {
    let now = Timestamp::now();
    let tz = jiff::tz::TimeZone::system();
    let mut state = tr(view.status.label_key()).to_string();
    if let Some(reason) = &view.status_reason {
        state = format!("{state} · {reason}");
    }
    let next = view.next_digest_at.map_or_else(
        || tr("ui.concierge.settings.next_digest_none").to_string(),
        |at| viewmodel::relative_when(at, now, &tz),
    );
    let last = view.last_digest.as_ref().map_or_else(
        || tr("ui.concierge.settings.last_digest_none").to_string(),
        |d| viewmodel::relative_when(d.published_at, now, &tz),
    );
    page_card("ui.concierge.settings.status")
        .child(state_line("ui.concierge.settings.state", state))
        .child(state_line(
            "ui.concierge.settings.wakeups_today",
            trf(
                "ui.concierge.settings.wakeups_today_value",
                &[
                    ("used", view.wakeups_today.to_string()),
                    ("max", view.max_wakeups_per_day.to_string()),
                ],
            ),
        ))
        .child(state_line(
            "ui.concierge.settings.task_wakeups_today",
            if view.max_task_wakeups_per_day == 0 {
                tr("ui.concierge.settings.max_task_wakeups_none")
            } else {
                trf(
                    "ui.concierge.settings.wakeups_today_value",
                    &[
                        ("used", view.task_wakeups_today.to_string()),
                        ("max", view.max_task_wakeups_per_day.to_string()),
                    ],
                )
            },
        ))
        .child(state_line(
            "ui.concierge.settings.spent_digest",
            honeypot_view::concierge::spending(&view.spent_today.digest),
        ))
        .child(state_line(
            "ui.concierge.settings.spent_tasks",
            honeypot_view::concierge::spending(&view.spent_today.tasks),
        ))
        .child(state_line("ui.concierge.settings.next_digest", next))
        .child(state_line("ui.concierge.settings.last_digest", last))
}

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let st = &shell.concierge_page;
    let status: Option<Div> = if st.saving || st.creating {
        Some(muted(tr("ui.concierge.settings.saving")))
    } else {
        match &st.status {
            Some(Ok(())) => Some(saved_note()),
            Some(Err(e)) => Some(config_page::failed(e.clone())),
            None => None,
        }
    };
    let mut page = config_page::page().child(config_page::head(
        tr("ui.concierge.settings.title"),
        Some(tr("ui.concierge.settings.subtitle")),
        status,
        None,
    ));

    match shell.store.concierge.clone() {
        None if shell.concierge_page.loading => {
            page = page.child(empty_state(tr("ui.concierge.settings.loading")))
        }
        None => {
            page = page.child(
                card()
                    .p_6()
                    .gap_3()
                    .items_center()
                    .child(muted(tr("ui.concierge.settings.unavailable")))
                    .child(
                        button("concierge-reload", tr("ui.service.retry"), BtnKind::Primary)
                            .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
            )
        }
        Some(view) => {
            if let Some(error) = &view.agent_error {
                page = page.child(error_card(error, cx));
            }
            if shell.concierge_page.conflict {
                page = page.child(
                    div().flex().items_center().gap_3().child(
                        button(
                            "concierge-conflict-reload",
                            tr("ui.concierge.settings.reload"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(|shell, _, window, cx| load(shell, window, cx))),
                    ),
                );
            }
            if let Some(settings) = shell.concierge_page.settings.clone() {
                page = page.child(schedule_card(&shell.concierge_page, &settings, cx));
            }
            if !view.agent_exists {
                page = page.child(create_card(shell, view.agent.is_some(), cx));
            } else if let Some(agent) = view.agent.clone() {
                page = page.child(agent_card(shell, &view, &agent, cx));
            }
            page = page.child(state_card(&view));
        }
    }
    config_page::scroller("concierge-settings", page)
}
