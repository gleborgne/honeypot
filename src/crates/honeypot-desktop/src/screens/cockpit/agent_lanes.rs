//! The agent lanes, one line per agent, beside the steps.

use gpui_kit::*;

use super::steps::{step_row, steps_strip};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layout::Breakpoint;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

/// One agent on one line: name and harness, what it does, the file it last touched, when it
/// last did something. A click opens its conversation.
fn agent_row(
    row: &viewmodel::AgentRow,
    ix: usize,
    has_chat: bool,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let agent = row.name.clone();
    let mut line = div()
        .id(("agent-row", ix))
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_2()
        .py(px(5.))
        .rounded(theme::radius_small())
        .text_size(theme::text_meta())
        .child(
            div()
                .flex_none()
                .size(px(7.))
                .rounded_full()
                .bg(c(if row.finished {
                    theme::TEXT_SUBTLE
                } else {
                    theme::RUNNING
                })),
        )
        .child(
            div()
                .w(px(150.))
                .flex_none()
                .min_w_0()
                .flex()
                .items_baseline()
                .gap_1p5()
                .child(
                    div()
                        .truncate()
                        .text_size(theme::text_secondary())
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(c(theme::TEXT))
                        .child(row.name.clone()),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(row.harness.clone()),
                ),
        )
        .child(
            div()
                .w(px(130.))
                .flex_none()
                .truncate()
                .text_color(c(row.state.1))
                .child(row.state.0.clone()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .font_family(theme::mono())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(row.file.clone().unwrap_or_default()),
        );
    if let Some(activity) = &row.activity {
        let mut when = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .children(
                activity
                    .idle
                    .then(|| icon_colored(AppIcon::Quiet, 12., theme::TEXT)),
            )
            .child(activity.text.clone());
        when = if activity.idle {
            when.text_color(c(theme::TEXT))
                .font_weight(FontWeight::SEMIBOLD)
        } else {
            when.text_color(c(theme::TEXT_SUBTLE))
        };
        line = line.child(when);
    }
    let tip = match &row.activity {
        Some(activity) if has_chat => format!(
            "{}\n{}",
            activity.tip,
            trf("ui.icons.open_chat_with", &[("agent", row.name.clone())])
        ),
        Some(activity) => activity.tip.clone(),
        None => row.name.clone(),
    };
    if has_chat {
        line = focusable(line)
            .cursor_pointer()
            .role(Role::Button)
            .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.cockpit.open_chat(&agent, &mut this.store);
                cx.notify();
            }));
    }
    with_tooltip(line, tip.into())
}

pub(super) fn lanes_and_steps(
    shell: &mut Shell,
    exec: &ExecutionView,
    decisions: usize,
    breakpoint: Breakpoint,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let now = jiff::Timestamp::now();
    // Agents: one row each. When none works, one line says why (or nothing once it ended).
    let rows = viewmodel::agent_rows(exec, &shell.cockpit.entries, now);
    let idle = viewmodel::idle_reason(exec, decisions);
    let mut agents = div().flex().flex_col().flex_1().min_w_0().gap_0p5();
    let show_agents = !rows.is_empty() || idle.is_some();
    if show_agents {
        agents = agents.child(div().pb_1().child(section_label(tr("ui.cockpit.lanes"))));
    }
    if let Some(idle) = idle {
        agents = agents.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .text_size(theme::text_secondary())
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(icon_colored(AppIcon::Info, ICON_SMALL, theme::TEXT_SUBTLE))
                .child(idle),
        );
    }
    // Agents waiting for a slot outside a known step.
    for queued in exec.queue.iter().filter(|q| q.step.is_none()) {
        agents = agents.child(
            div()
                .text_size(theme::text_meta())
                .text_color(c(theme::LINK))
                .child(viewmodel::queue_text(queued, &shell.open_side().accounts)),
        );
    }
    for (ix, row) in rows.iter().enumerate() {
        let has_chat = shell.cockpit.sessions.iter().any(|s| s.agent == row.name);
        agents = agents.child(agent_row(row, ix, has_chat, cx));
    }

    if breakpoint == Breakpoint::Compact {
        let strip = steps_strip(shell, exec);
        let mut column = div().flex().flex_col().flex_none().child(strip);
        if show_agents {
            column = column.child(
                div()
                    .flex()
                    .flex_none()
                    .px_5()
                    .py_2()
                    .border_b_1()
                    .border_color(c(theme::BORDER))
                    .child(agents),
            );
        }
        return column.into_any_element();
    }

    let mut steps = div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .w(px(if breakpoint == Breakpoint::Wide {
            320.
        } else {
            250.
        }))
        .flex_none();
    steps = steps.child(div().pb_1().child(section_label(tr("ui.cockpit.steps"))));
    for (ix, step) in exec.steps.iter().enumerate() {
        steps = steps.child(step_row(exec, ix, step, &shell.open_side().accounts, now));
    }
    div()
        .flex()
        .flex_none()
        .gap_6()
        .px_5()
        .py_3()
        .border_b_1()
        .border_color(c(theme::BORDER))
        .child(steps)
        .children(show_agents.then_some(agents))
        .into_any_element()
}
