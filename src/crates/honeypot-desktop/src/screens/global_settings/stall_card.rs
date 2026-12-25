//! The card of the thresholds that tell an agent is stuck.

use gpui_kit::*;

use super::controls::{page_card, stepper, stepper_row, switch_row, toggle};
use super::requests::save;
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::i18n::trn;

/// Bounds and step of the stall thresholds (the service validates them again).
const NO_PROGRESS_STEP: u32 = 5;

const NO_PROGRESS_RANGE: (u32, u32) = (NO_PROGRESS_STEP, honeypot_store::MAX_NO_PROGRESS_MINUTES);

const REPEATED_ERROR_RANGE: (u32, u32) = (2, honeypot_store::MAX_REPEATED_ERROR_COUNT);

const HUMAN_WAIT_RANGE: (u32, u32) = (1, honeypot_store::MAX_HUMAN_WAIT_HOURS);

/// `value` moved one `step` up or down, kept inside `range`.
fn nudge(value: u32, up: bool, step: u32, range: (u32, u32)) -> u32 {
    let moved = if up {
        value.saturating_add(step)
    } else {
        value.saturating_sub(step)
    };
    moved.clamp(range.0, range.1)
}

/// The stall rules (spec §17): on or off, and the four thresholds. Saved at once like the
/// rest of the page; a value the service refuses shows next to the title.
pub(super) fn stall_card(view: &GlobalSettings, busy: bool, cx: &mut Context<Shell>) -> Div {
    let s = view.settings.stall_alerts;
    let mut enabled = toggle("stall-enabled", s.enabled, !busy);
    let mut loop_near = toggle("stall-loop-near-max", s.loop_near_max, !busy && s.enabled);
    let mut circles = toggle(
        "stall-goes-in-circles",
        s.goes_in_circles,
        !busy && s.enabled,
    );
    if !busy {
        enabled = enabled.on_click(cx.listener(|shell, _, window, cx| {
            save(shell, window, cx, |s| {
                s.stall_alerts.enabled = !s.stall_alerts.enabled
            });
        }));
        if s.enabled {
            loop_near = loop_near.on_click(cx.listener(|shell, _, window, cx| {
                save(shell, window, cx, |s| {
                    s.stall_alerts.loop_near_max = !s.stall_alerts.loop_near_max
                });
            }));
            circles = circles.on_click(cx.listener(|shell, _, window, cx| {
                save(shell, window, cx, |s| {
                    s.stall_alerts.goes_in_circles = !s.stall_alerts.goes_in_circles
                });
            }));
        }
    }
    let live = !busy && s.enabled;
    let minutes = s.no_progress_minutes;
    let count = s.repeated_error_count;
    let hours = s.human_wait_hours;
    page_card("ui.global.stall")
        .child(switch_row(
            "ui.global.stall.enabled",
            "ui.global.stall.enabled_help",
            enabled,
        ))
        .child(stepper_row(
            "ui.global.stall.no_progress",
            "ui.global.stall.no_progress_help",
            stepper(
                "stall-no-progress",
                trn("ui.global.stall.no_progress_value", minutes),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.no_progress_minutes =
                            nudge(minutes, false, NO_PROGRESS_STEP, NO_PROGRESS_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.no_progress_minutes =
                            nudge(minutes, true, NO_PROGRESS_STEP, NO_PROGRESS_RANGE)
                    })
                },
                cx,
            ),
        ))
        .child(stepper_row(
            "ui.global.stall.repeated_error",
            "ui.global.stall.repeated_error_help",
            stepper(
                "stall-repeated-error",
                trn("ui.global.stall.repeated_error_value", count),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.repeated_error_count =
                            nudge(count, false, 1, REPEATED_ERROR_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.repeated_error_count =
                            nudge(count, true, 1, REPEATED_ERROR_RANGE)
                    })
                },
                cx,
            ),
        ))
        .child(switch_row(
            "ui.global.stall.goes_in_circles",
            "ui.global.stall.goes_in_circles_help",
            circles,
        ))
        .child(switch_row(
            "ui.global.stall.loop_near_max",
            "ui.global.stall.loop_near_max_help",
            loop_near,
        ))
        .child(stepper_row(
            "ui.global.stall.human_wait",
            "ui.global.stall.human_wait_help",
            stepper(
                "stall-human-wait",
                trn("ui.global.stall.human_wait_value", hours),
                live,
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.human_wait_hours = nudge(hours, false, 1, HUMAN_WAIT_RANGE)
                    })
                },
                move |shell, window, cx| {
                    save(shell, window, cx, move |s| {
                        s.stall_alerts.human_wait_hours = nudge(hours, true, 1, HUMAN_WAIT_RANGE)
                    })
                },
                cx,
            ),
        ))
}
