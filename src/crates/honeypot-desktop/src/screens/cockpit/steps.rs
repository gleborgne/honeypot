//! The step timeline: rows, markers, badges and the compact strip.

use std::time::Duration;

use gpui_kit::*;
use honeypot_core::StepState;
use honeypot_core::accounts::AccountsView;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

/// The agents of a step (harness, model, who it may call) and why it waits for a slot.
fn step_extra(exec: &ExecutionView, step: &StepView, accounts: &AccountsView) -> Vec<Div> {
    let line = |text: String, color: theme::Color| {
        div()
            .text_size(theme::text_meta())
            .text_color(c(color))
            .child(text)
    };
    let mut lines = Vec::new();
    if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
        let (main, calls) = viewmodel::step_agents_text(agents);
        lines.extend(main.map(|t| line(t, theme::TEXT_STRONG_MUTED)));
        lines.extend(calls.map(|t| line(t, theme::TEXT_SUBTLE)));
    }
    for queued in exec
        .queue
        .iter()
        .filter(|q| q.step.as_ref() == Some(&step.id))
    {
        lines.push(line(viewmodel::queue_text(queued, accounts), theme::LINK));
    }
    lines
}

/// How a step of the timeline looks: its marker, its band, how loud its text is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum StepLook {
    Done,
    Failed,
    /// The step that runs now: blue band and a live dot.
    Live,
    /// A human gate waiting for the user: accent band.
    Yours,
    /// Not reached yet: muted.
    Upcoming,
}

fn step_look(step: &StepView) -> StepLook {
    match viewmodel::step_visual(step) {
        viewmodel::StepVisual::Done => StepLook::Done,
        viewmodel::StepVisual::Failed => StepLook::Failed,
        viewmodel::StepVisual::Running => StepLook::Live,
        viewmodel::StepVisual::Human if step.state == StepState::WaitingHuman => StepLook::Yours,
        viewmodel::StepVisual::Human | viewmodel::StepVisual::Todo => StepLook::Upcoming,
    }
}

/// The 22px round marker of a step: a check when done, a cross when failed, a hand for a
/// human gate, else its number.
fn step_marker(look: StepLook, step: &StepView, number: usize) -> Div {
    let base = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(22.))
        .rounded_full()
        .text_size(theme::text_meta())
        .font_weight(FontWeight::SEMIBOLD);
    let human = step.kind == StepKind::HumanGate;
    match look {
        StepLook::Done => base.bg(c(theme::SUCCESS_BG)).child(icon_colored(
            AppIcon::Check,
            ICON_SMALL,
            theme::SUCCESS,
        )),
        StepLook::Failed => base.bg(c(theme::DANGER_BG)).child(icon_colored(
            AppIcon::Close,
            ICON_SMALL,
            theme::DANGER,
        )),
        StepLook::Live => base
            .bg(c(theme::RUNNING))
            .text_color(c(theme::SURFACE))
            .child(number.to_string()),
        StepLook::Yours => base.bg(c(theme::ACCENT)).child(icon_colored(
            AppIcon::HumanGate,
            ICON_SMALL,
            theme::ON_ACCENT,
        )),
        StepLook::Upcoming if human => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .child(icon_colored(AppIcon::HumanGate, 12., theme::TEXT_SUBTLE)),
        StepLook::Upcoming => base
            .border_1()
            .border_color(c(theme::BORDER_STRONG))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(number.to_string()),
    }
}

/// "Running" with a pulsing dot, or "Your turn": the badge of the current step.
fn step_badge(look: StepLook, ix: usize) -> Option<AnyElement> {
    let pill = |bg: theme::Color, fg: theme::Color| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px_1p5()
            .py(px(1.))
            .rounded_full()
            .bg(c(bg))
            .text_size(theme::text_tiny())
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(c(fg))
    };
    match look {
        StepLook::Live => Some(
            pill(theme::SURFACE, theme::RUNNING_TEXT)
                .child(
                    div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(c(theme::RUNNING))
                        .with_animation(
                            ("step-live", ix),
                            Animation::new(Duration::from_millis(1400))
                                .repeat()
                                .with_max_fps(24.)
                                .with_easing(pulsating_between(0.25, 1.0)),
                            |dot, delta| dot.opacity(delta),
                        ),
                )
                .child(tr("ui.icons.step_live"))
                .into_any_element(),
        ),
        StepLook::Yours => Some(
            pill(theme::SURFACE, theme::ACCENT_TEXT_ON_SOFT)
                .child(tr("ui.icons.step_yours"))
                .into_any_element(),
        ),
        _ => None,
    }
}

/// A step of the timeline, on one line. The current step sits in a colored band with its
/// detail (kind, agents, queue) so it is seen at once; the others keep their detail in a
/// tooltip, so the rail stays short.
pub(super) fn step_row(
    exec: &ExecutionView,
    ix: usize,
    step: &StepView,
    accounts: &AccountsView,
    now: jiff::Timestamp,
) -> Stateful<Div> {
    let look = step_look(step);
    // How long an ended step ran, muted at the end of its line.
    let took = viewmodel::step_duration(step);
    let (name_color, weight) = match look {
        StepLook::Live | StepLook::Yours => (theme::TEXT, FontWeight::SEMIBOLD),
        StepLook::Failed => (theme::DANGER, FontWeight::MEDIUM),
        StepLook::Done => (theme::TEXT_STRONG_MUTED, FontWeight::NORMAL),
        StepLook::Upcoming => (theme::TEXT_SUBTLE, FontWeight::NORMAL),
    };
    let detailed = matches!(look, StepLook::Live | StepLook::Yours | StepLook::Failed);
    let mut body = div().flex().flex_col().flex_1().min_w_0().child(
        div()
            .flex()
            .items_center()
            .gap_2()
            .min_h(px(22.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::text_secondary())
                    .font_weight(weight)
                    .text_color(c(name_color))
                    .child(step.id.to_string()),
            )
            .children(took.clone().map(|took| {
                div()
                    .flex_none()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(took)
            }))
            .children(step_badge(look, ix)),
    );
    if detailed {
        // The step on now says since when: "started 5 min ago".
        let meta = viewmodel::join_meta([
            viewmodel::step_meta(step),
            viewmodel::step_started_text(step, now).unwrap_or_default(),
        ]);
        body = body
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(meta),
            )
            .children(step_extra(exec, step, accounts));
    }
    let row = div()
        .id(("step", ix))
        .flex()
        .flex_none()
        .items_start()
        .gap_2()
        .px_2()
        .py(px(3.))
        .rounded(theme::radius_small())
        .border_1()
        .child(step_marker(look, step, ix + 1))
        .child(body);
    let row = match look {
        StepLook::Live => row.bg(c(theme::RUNNING_BG)).border_color(c(theme::RUNNING)),
        StepLook::Yours => row.bg(theme::accent_soft()).border_color(c(theme::ACCENT)),
        _ => row.border_color(gpui_kit::transparent_black()),
    };
    if detailed {
        return row;
    }
    let mut tip = vec![viewmodel::step_meta(step)];
    if let Some(took) = took {
        tip.push(trf("ui.cockpit.step_took", &[("duration", took)]).to_string());
    }
    if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
        let (main, calls) = viewmodel::step_agents_text(agents);
        tip.extend(main);
        tip.extend(calls);
    }
    with_tooltip(row, tip.join("\n").into())
}

/// The steps of a compact window: one horizontal strip, so the work area keeps its height.
pub(super) fn steps_strip(shell: &mut Shell, exec: &ExecutionView) -> Stateful<Div> {
    let mut strip = div()
        .id("steps-strip")
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px_5()
        .py_2()
        .overflow_x_scroll()
        .track_scroll(&shell.cockpit.steps_scroll)
        .border_b_1()
        .border_color(c(theme::BORDER));
    for (ix, step) in exec.steps.iter().enumerate() {
        let look = step_look(step);
        let current = matches!(look, StepLook::Live | StepLook::Yours | StepLook::Failed);
        let (color, weight) = match look {
            StepLook::Live | StepLook::Yours => (theme::TEXT, FontWeight::SEMIBOLD),
            StepLook::Failed => (theme::DANGER, FontWeight::MEDIUM),
            StepLook::Done => (theme::TEXT_STRONG_MUTED, FontWeight::NORMAL),
            StepLook::Upcoming => (theme::TEXT_SUBTLE, FontWeight::NORMAL),
        };
        if ix > 0 {
            strip = strip.child(
                div()
                    .flex_none()
                    .w(px(12.))
                    .h(px(1.))
                    .bg(c(theme::BORDER_STRONG)),
            );
        }
        let mut item = div()
            .id(("strip-step", ix))
            .flex()
            .flex_none()
            .items_center()
            .gap_1p5()
            .px_1p5()
            .py(px(3.))
            .rounded(theme::radius_small())
            .border_1()
            .border_color(gpui_kit::transparent_black())
            .child(step_marker(look, step, ix + 1))
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .font_weight(weight)
                    .text_color(c(color))
                    .child(step.id.to_string()),
            );
        item = match look {
            StepLook::Live => item
                .bg(c(theme::RUNNING_BG))
                .border_color(c(theme::RUNNING)),
            StepLook::Yours => item.bg(theme::accent_soft()).border_color(c(theme::ACCENT)),
            _ => item,
        };
        let mut tip = vec![viewmodel::step_meta(step)];
        if current {
            tip.extend(viewmodel::step_started_text(step, jiff::Timestamp::now()));
        }
        if let Some(agents) = exec.step_agents.get(step.id.as_str()) {
            let (main, calls) = viewmodel::step_agents_text(agents);
            tip.extend(main);
            tip.extend(calls);
        }
        strip = strip.child(with_tooltip(item, tip.join("\n").into()));
    }
    if std::mem::take(&mut shell.cockpit.reveal_step) && !exec.steps.is_empty() {
        // Children alternate step / connector.
        let current = exec.current_step.min(exec.steps.len() - 1);
        shell.cockpit.steps_scroll.scroll_to_item(current * 2);
    }
    strip
}
