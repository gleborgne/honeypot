//! What a stall alert shows: why the task looks stuck, and what to do about it.

use gpui_kit::*;
use honeypot_core::AgentRef;

use super::{agent_of, choice_tips, head, project_label, run_choice, task_title};
use crate::app::Shell;
use crate::screens::cockpit::Tab;
use crate::screens::thread;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::tabs;
use honeypot_view::viewmodel::{self, Choice, DecisionKind};

/// The alerts of one task in one card: each cause keeps its agent, its age and its own actions,
/// and leaves the card when it is solved or dismissed.
pub fn alerts_card(alerts: &[Decision], cx: &mut Context<Shell>) -> Div {
    let kind = DecisionKind::Stuck;
    let Some(first) = alerts.first() else {
        return div();
    };
    let title = match task_title(first) {
        Some(task) => format!("{} · {task}", tr(kind.label_key())),
        None => tr(kind.label_key()).to_string(),
    };
    let count = trn("ui.stall.count", alerts.len());
    let meta = format!("{} · {count}", project_label(first));
    let (causes, actions) = alert_lines(alerts, false, cx);
    div()
        .flex()
        .flex_col()
        .rounded(theme::radius_section())
        .border_1()
        .bg(c(theme::YOUR_TURN_BG))
        .border_color(c(theme::HONEY))
        .gap_3()
        .p_4()
        .child(head(kind, title, meta))
        .children(causes)
        .children(actions)
}

/// A stuck task: why in one sentence, then compact actions. Opening the execution and messaging
/// the agent are the same destinations as elsewhere in the app; nothing here cancels the run.
pub(super) fn body(
    decision: &Decision,
    rule: StallRule,
    agent: Option<&str>,
    details: &StallDetails,
    cx: &mut Context<Shell>,
) -> Div {
    let mut body = div().flex().flex_col().gap_2().child(
        div()
            .font_weight(FontWeight::MEDIUM)
            .child(viewmodel::stall_sentence(rule, details)),
    );
    body = body.children(error_block(decision, rule, details));
    body.child(actions(decision, agent, false, cx))
}

fn error_block(decision: &Decision, rule: StallRule, details: &StallDetails) -> Option<Div> {
    let key = decision.id.to_string();
    // The excerpt in the sentence is cut: the whole error is one click away, in full.
    if let Some(error) = details
        .error
        .as_ref()
        .filter(|e| rule == StallRule::RepeatedError && e.trim().lines().count() > 1)
    {
        return Some(mono_block(selectable(
            format!("stuck-error-{key}"),
            error.clone(),
        )));
    }
    None
}

/// A single alert can put its actions beside the request's. Several keep them by each cause.
pub fn alert_lines(
    alerts: &[Decision],
    review: bool,
    cx: &mut Context<Shell>,
) -> (Option<Div>, Option<Div>) {
    if alerts.is_empty() {
        return (None, None);
    }
    let mut lines = div().flex().flex_col().gap_2();
    let mut beside = None;
    for alert in alerts {
        let DecisionBody::StuckAlert {
            rule,
            agent,
            details,
        } = &alert.body
        else {
            continue;
        };
        let sentence = match (review, rule, details.iteration, details.max_iterations) {
            (true, StallRule::LoopNearMax, Some(n), Some(max)) => trf(
                "ui.stall.review_loop",
                &[("iteration", n.to_string()), ("max", max.to_string())],
            )
            .to_string(),
            _ => viewmodel::stall_sentence(*rule, details),
        };
        let age = trf(
            "ui.stall.reported",
            &[("age", viewmodel::format_age(alert.minutes_ago))],
        );
        let mut words = vec![if sentence.ends_with('.') {
            format!("{sentence} {age}")
        } else {
            format!("{sentence} · {age}")
        }];
        words.extend(agent_of(alert));
        if !alert.step.as_str().is_empty() {
            words.push(alert.step.to_string());
        }
        lines = lines
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_size(theme::text_secondary())
                    .text_color(c(theme::TEXT_STRONG_MUTED))
                    .child(icon(AppIcon::InCircles, ICON_SMALL))
                    .child(div().min_w_0().child(words.join(" · "))),
            )
            .children(error_block(alert, *rule, details));
        let buttons = actions(alert, agent.as_deref(), true, cx);
        if alerts.len() == 1 {
            beside = Some(buttons);
        } else {
            lines = lines.child(buttons);
        }
    }
    (Some(lines), beside)
}

fn actions(decision: &Decision, agent: Option<&str>, link: bool, cx: &mut Context<Shell>) -> Div {
    let key = decision.id.to_string();
    let task = decision.task.clone();
    let open = icon_button(
        format!("stuck-open-{key}"),
        AppIcon::OpenTask,
        tr("ui.stall.open"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_details(&task, Tab::Activity, window, cx);
    }));
    let mut actions = div().flex().items_center().gap_0p5().child(open);
    if let Some(agent) = agent.filter(|a| !a.is_empty()) {
        let task = decision.task.clone();
        let name = agent.to_owned();
        let agent = AgentRef {
            execution: decision.execution.clone(),
            agent: agent.to_owned(),
        };
        actions = actions.child(
            icon_button(
                format!("stuck-chat-{key}"),
                AppIcon::Chat,
                trf("ui.stall.message", &[("agent", name)]),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&task, window, cx);
                thread::open_tab(this, tabs::Tab::Agent(agent.clone()), cx);
            })),
        );
    }
    let label = tr(if link {
        "ui.stall.hide"
    } else {
        "ui.stall.dismiss"
    });
    let mut lines = vec![label.clone()];
    lines.extend(choice_tips(decision, Choice::DismissAlert, None));
    let target = decision.clone();
    let id = SharedString::from(format!("stuck-dismiss-{key}"));
    let dismiss = if link {
        with_tooltip_lines(
            focusable(
                div()
                    .id(id)
                    .role(Role::Link)
                    .aria_label(label.clone())
                    .cursor_pointer()
                    .px_2()
                    .py_1()
                    .text_size(theme::text_secondary())
                    .underline()
                    .child(label),
            ),
            lines,
        )
    } else {
        icon_button_lines(id, AppIcon::DismissAlert, lines, IconBtnKind::Ghost)
    };
    actions = actions.child(dismiss.on_click(cx.listener(move |this, _, window, cx| {
        run_choice(this, &target, Choice::DismissAlert, window, cx)
    })));
    actions
}
