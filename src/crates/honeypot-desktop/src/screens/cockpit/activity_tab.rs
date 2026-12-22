//! The activity tab: a few facts per step and its past conversations.

use gpui_kit::*;

use crate::app::Shell;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::viewmodel::{self};

/// The activity summary: a few facts per step, newest step first, and the step's past
/// conversations.
pub(super) fn activity_tab(
    shell: &mut Shell,
    exec: &ExecutionView,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let summary = viewmodel::activity_summary(&shell.cockpit.entries, &exec.steps);
    let mut column = div().flex().flex_col().gap_4().px_5().py_4();
    if summary.is_empty() {
        return column.child(muted(tr("ui.calm.activity.empty")));
    }
    for (group_ix, group) in summary.iter().enumerate() {
        let state = exec
            .steps
            .iter()
            .find(|s| s.id.as_str() == group.step)
            .map(viewmodel::step_meta);
        let mut block = div().flex().flex_col().gap_1().child(
            div()
                .flex()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .text_size(px(theme::TEXT_BODY))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(c(theme::TEXT))
                        .child(group.step.clone()),
                )
                .children(state.map(|s| {
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(s)
                })),
        );
        for fact in &group.facts {
            let color = if fact.is_problem() {
                theme::DANGER
            } else {
                theme::TEXT_SUBTLE
            };
            block = block.child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(if fact.is_problem() {
                        theme::DANGER
                    } else {
                        theme::TEXT
                    }))
                    .child(icon_colored(fact.icon(), ICON_SMALL, color))
                    .child(fact.text()),
            );
        }
        // The conversations of this step, finished ones included.
        let sessions: Vec<AgentSession> = shell
            .cockpit
            .sessions
            .iter()
            .filter(|s| s.step == group.step)
            .cloned()
            .collect();
        if !sessions.is_empty() {
            let mut links = div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_1()
                .pt_1()
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(tr("ui.calm.activity.conversations")),
                );
            for (ix, session) in sessions.into_iter().enumerate() {
                let agent = session.agent.clone();
                links = links.child(
                    button_with_icon(
                        SharedString::from(format!("activity-chat-{group_ix}-{ix}")),
                        AppIcon::Chat,
                        session.agent.clone(),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.cockpit.open_chat(&agent, &mut this.store);
                        cx.notify();
                    })),
                );
            }
            block = block.child(links);
        }
        column = column.child(block);
    }
    column
}
