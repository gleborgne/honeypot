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
    let mut causes = div().flex().flex_col().gap_3();
    for alert in alerts {
        let DecisionBody::StuckAlert {
            rule,
            agent,
            details,
        } = &alert.body
        else {
            continue;
        };
        let since = viewmodel::format_age(alert.minutes_ago);
        let who = [
            agent_of(alert).map(|agent| trf("ui.inbox.by", &[("agent", agent)]).to_string()),
            Some(alert.step.to_string()).filter(|s| !s.is_empty()),
            Some(trf("ui.stall.since", &[("age", since)]).to_string()),
        ];
        let who: Vec<String> = who.into_iter().flatten().collect();
        causes = causes.child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .pt_3()
                .border_t_1()
                .border_color(c(theme::BORDER))
                .child(
                    div()
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(who.join(" · ")),
                )
                .child(body(alert, *rule, agent.as_deref(), details, cx)),
        );
    }
    card()
        .gap_3()
        .p_4()
        .child(head(kind, title, meta))
        .child(causes)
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
    let key = decision.id.to_string();
    let mut body = div().flex().flex_col().gap_2().child(
        div()
            .font_weight(FontWeight::MEDIUM)
            .child(viewmodel::stall_sentence(rule, details)),
    );
    // The excerpt in the sentence is cut: the whole error is one click away, in full.
    if let Some(error) = details
        .error
        .as_ref()
        .filter(|e| rule == StallRule::RepeatedError && e.trim().lines().count() > 1)
    {
        body = body.child(mono_block(selectable(
            format!("stuck-error-{key}"),
            error.clone(),
        )));
    }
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
    let mut lines = vec![tr("ui.stall.dismiss")];
    lines.extend(choice_tips(decision, Choice::DismissAlert, None));
    let target = decision.clone();
    actions = actions.child(
        icon_button_lines(
            format!("stuck-dismiss-{key}"),
            AppIcon::DismissAlert,
            lines,
            IconBtnKind::Ghost,
        )
        .on_click(cx.listener(move |this, _, window, cx| {
            run_choice(this, &target, Choice::DismissAlert, window, cx)
        })),
    );
    body.child(actions)
}
