//! The settings page of the concierge: schedule, state, layout.

use gpui_kit::component::input::Input;
use gpui_kit::*;
use jiff::Timestamp;

use super::ConciergeState;
use super::agent_card::{agent_card, create_card, error_card};
use super::requests::{load, save_settings};
use crate::app::Shell;
use crate::screens::global_settings::{page_card, stepper, stepper_row, switch_row, toggle};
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
    let mut enabled = toggle("concierge-enabled", settings.enabled, !busy);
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
    let time_help = if st.time_error {
        div()
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(tr("ui.concierge.settings.digest_time_invalid"))
    } else {
        muted(tr("ui.concierge.settings.digest_time_help"))
    };

    let wakeups = settings.max_wakeups_per_day;
    let minutes = settings.max_wake_minutes;
    let task_wakeups = settings.max_task_wakeups_per_day;
    page_card("ui.concierge.settings.schedule")
        .child(switch_row(
            "ui.concierge.settings.switch",
            "ui.concierge.settings.switch_help",
            enabled,
        ))
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::MEDIUM)
                                .child(tr("ui.concierge.settings.digest_time")),
                        )
                        .child(time_row),
                )
                .child(time_help),
        )
        .child(stepper_row(
            "ui.concierge.settings.max_wakeups",
            "ui.concierge.settings.max_wakeups_help",
            stepper(
                "concierge-wakeups",
                trn("ui.concierge.settings.max_wakeups_value", wakeups),
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wakeups_per_day = wakeups.saturating_sub(1).max(1)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wakeups_per_day = (wakeups + 1).min(MAX_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.concierge.settings.max_task_wakeups",
            "ui.concierge.settings.max_task_wakeups_help",
            stepper(
                "concierge-task-wakeups",
                if task_wakeups == 0 {
                    tr("ui.concierge.settings.max_task_wakeups_none")
                } else {
                    trn("ui.concierge.settings.max_wakeups_value", task_wakeups)
                },
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_task_wakeups_per_day = task_wakeups.saturating_sub(TASK_WAKEUPS_STEP)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_task_wakeups_per_day =
                            (task_wakeups + TASK_WAKEUPS_STEP).min(MAX_TASK_WAKEUPS_PER_DAY)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.concierge.settings.max_minutes",
            "ui.concierge.settings.max_minutes_help",
            stepper(
                "concierge-minutes",
                trn("ui.concierge.settings.max_minutes_value", minutes),
                live,
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wake_minutes = minutes.saturating_sub(1).max(1)
                    })
                },
                move |shell, window, cx| {
                    save_settings(shell, window, cx, move |s| {
                        s.max_wake_minutes = (minutes + 1).min(MAX_WAKE_MINUTES)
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
            Some(Ok(())) => Some(
                div()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::SUCCESS_TEXT))
                    .child(tr("ui.concierge.settings.saved")),
            ),
            Some(Err(e)) => Some(
                div()
                    .min_w_0()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::DANGER))
                    .child(e.clone()),
            ),
            None => None,
        }
    };
    let mut title = div()
        .flex()
        .items_baseline()
        .gap_3()
        .child(page_title(tr("ui.concierge.settings.title")));
    if let Some(status) = status {
        title = title.child(status);
    }
    let mut page = div()
        .flex()
        .flex_col()
        .gap_4()
        .w_full()
        .max_w(px(crate::screens::settings::PAGE_WIDTH))
        .p_6()
        .child(title)
        .child(muted(tr("ui.concierge.settings.subtitle")));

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
    div()
        .id("concierge-settings")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(page.flex_none())
        .into_any_element()
}
