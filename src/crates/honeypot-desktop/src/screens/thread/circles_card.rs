//! The card of an agent that works and gets nowhere: what shows it, its tries, and what the human
//! can do: look, write to it, or hide the alert.

use gpui_kit::*;
use honeypot_core::AgentRef;

use super::open_tab;
use crate::app::Shell;
use crate::screens::decisions;
use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::agent_label;
use honeypot_view::tabs::Tab;
use honeypot_view::viewmodel::{self, Attempt};

/// The hours of the tries, one under the other.
const TIME: f32 = 52.;

pub(super) fn circles_card(
    shell: &Shell,
    task: &BoardTask,
    alert: &Decision,
    cx: &mut Context<Shell>,
) -> Option<Div> {
    let DecisionBody::StuckAlert { agent, details, .. } = &alert.body else {
        return None;
    };
    let box_ = div()
        .flex()
        .flex_col()
        .w_full()
        .min_w_0()
        .gap_2()
        .px_4()
        .rounded(theme::radius_section())
        .border_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE));
    if shell.decisions.is_hidden(&alert.id) {
        return shell
            .decisions
            .can_show_again(&alert.id)
            .then(|| box_.py(px(9.)).child(hidden(alert, cx)));
    }
    let agent = agent.as_ref().filter(|agent| !agent.is_empty());
    let who = agent.map_or_else(
        || tr("ui.stall.circles.someone").to_string(),
        |agent| agent_label(task, agent),
    );
    let mut tools = div().flex().flex_none().items_center().gap_0p5();
    if let Some(agent) = agent {
        let agent = AgentRef {
            execution: alert.execution.clone(),
            agent: agent.clone(),
        };
        let to = agent.clone();
        tools = tools
            .child(
                icon_button(
                    format!("circles-open-{}", alert.id),
                    AppIcon::OpenTask,
                    tr("ui.stall.circles.open"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    open_tab(this, Tab::Agent(agent.clone()), cx);
                })),
            )
            .child(
                icon_button(
                    format!("circles-write-{}", alert.id),
                    AppIcon::NavThread,
                    tr("ui.stall.circles.write"),
                    IconBtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    super::write_to(this, &to, window, cx);
                })),
            );
    }
    let target = alert.clone();
    tools = tools.child(
        icon_button(
            format!("circles-hide-{}", alert.id),
            AppIcon::DismissAlert,
            tr("ui.stall.circles.hide"),
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            decisions::hide_alert(this, &target, window, cx);
        })),
    );
    let title = div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon_colored(AppIcon::InCircles, ICON, theme::DANGER))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(theme::DANGER))
                .child(tr("ui.stall.circles.title")),
        )
        .child(tools);
    let tries = viewmodel::attempts(details);
    Some(
        box_.pt(px(9.))
            .pb(px(14.))
            .child(title)
            .child(selectable(
                format!("circles-{}", alert.id),
                viewmodel::circles_sentence(&who, details),
            ))
            .children((!tries.is_empty()).then(|| {
                div()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .text_size(theme::text_secondary())
                    .children(tries.into_iter().map(one_try))
            })),
    )
}

fn one_try(attempt: Attempt) -> Div {
    div()
        .flex()
        .items_start()
        .gap_2()
        .child(
            div()
                .flex_none()
                .w(px(TIME))
                .text_size(theme::text_meta())
                .text_color(c(theme::TEXT_SUBTLE))
                .child(attempt.time),
        )
        .child(div().flex_none().mt(px(2.)).child(icon_colored(
            AppIcon::CircleX,
            ICON,
            theme::DANGER,
        )))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(3.))
                .child(attempt.what)
                .children(
                    attempt
                        .changed
                        .map(|text| div().text_color(c(theme::TEXT_SUBTLE)).child(text)),
                ),
        )
}

/// "Alert hidden.", for the few seconds it can come back.
fn hidden(alert: &Decision, cx: &mut Context<Shell>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .child(icon_colored(
            AppIcon::DismissAlert,
            ICON,
            theme::TEXT_SUBTLE,
        ))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(tr("ui.stall.circles.hidden")),
        )
        .child(
            low(button(
                SharedString::from(format!("circles-undo-{}", alert.id)),
                tr("ui.stall.circles.undo"),
                BtnKind::Secondary,
            ))
            .on_click(cx.listener(|this, _, _, cx| {
                decisions::show_again(this, cx);
            })),
        )
}
