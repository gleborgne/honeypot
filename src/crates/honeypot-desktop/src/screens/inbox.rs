//! "Your turn" (Decisions.dc.html): everything that waits for the human, blocking agents first.

use std::collections::HashMap;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use honeypot_core::RequestId;

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::theme::{self, c};
use crate::viewmodel::{self, DecisionKind};

#[derive(Default)]
pub struct InboxState {
    /// One reply box per question, created when first shown.
    replies: HashMap<String, Entity<InputState>>,
}

impl InboxState {
    fn reply_input(
        &mut self,
        id: &RequestId,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Entity<InputState> {
        self.replies
            .entry(id.to_string())
            .or_insert_with(|| {
                cx.new(|cx| {
                    InputState::new(window, cx).placeholder(tr("ui.inbox.reply.placeholder"))
                })
            })
            .clone()
    }
}

/// Sends an answer off the UI thread; the decision leaves the inbox when the service confirms.
pub fn answer(
    shell: &mut Shell,
    id: &RequestId,
    answer: Answer,
    comment: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let id = id.clone();
    shell.call(
        window,
        cx,
        move |client| client.answer(&id, AnswerRequest { answer, comment }),
        |_, _, _, _| {},
    );
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let inbox: Vec<Decision> = shell
        .store
        .inbox_of(shell.project.as_ref())
        .cloned()
        .collect();
    let groups = viewmodel::group_decisions(&inbox);
    let mut column = div()
        .flex()
        .flex_col()
        .gap_3()
        .w_full()
        .max_w(px(860.))
        .p_6();
    column = column.child(
        div()
            .flex()
            .items_baseline()
            .gap_3()
            .child(page_title(tr("ui.inbox.title")))
            .child(muted(trn("ui.inbox.count", inbox.len()))),
    );
    if inbox.is_empty() {
        column = column.child(empty_state(tr("ui.inbox.empty")));
    }
    for (group, decisions) in groups {
        column = column.child(div().mt_2().child(section_label(format!(
            "{} · {}",
            tr(group.title_key()),
            decisions.len()
        ))));
        for decision in decisions {
            column = column.child(decision_card(shell, &decision, window, cx));
        }
    }
    div()
        .id("inbox")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .child(column.flex_none())
        .into_any_element()
}

fn kind_colors(kind: DecisionKind) -> (u32, u32) {
    match kind {
        DecisionKind::Permission => (theme::ACCENT, theme::TEXT),
        DecisionKind::Question => (theme::KIND_QUESTION_BG, theme::RUNNING_TEXT),
        DecisionKind::Plan | DecisionKind::Diff => (theme::KIND_REVIEW_BG, theme::LINK),
        DecisionKind::Failure => (theme::DANGER_BG, theme::DANGER),
    }
}

fn decision_card(
    shell: &mut Shell,
    decision: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let kind = viewmodel::decision_kind(decision);
    let (bg, fg) = kind_colors(kind);
    let key = decision.id.to_string();
    let head = div()
        .flex()
        .items_center()
        .gap_3()
        .child(letter_icon(kind.letter(), bg, fg))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                    "{} · {}",
                    tr(kind.label_key()),
                    decision.task_title
                )))
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(format!("{} · {}", decision.project, decision.step)),
                ),
        )
        .child(muted(viewmodel::format_age(decision.minutes_ago)));

    let id = decision.id.clone();
    let actions = |cx: &mut Context<Shell>,
                   buttons: Vec<(String, SharedString, BtnKind, Answer)>| {
        let mut row = div().flex().flex_wrap().gap_2();
        for (btn_id, label, style, ans) in buttons {
            let id = id.clone();
            row = row.child(button(btn_id, label, style).on_click(cx.listener(
                move |this, _, window, cx| answer(this, &id, ans.clone(), None, window, cx),
            )));
        }
        row
    };

    let body = match &decision.body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
        } => div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().text_size(px(theme::TEXT_SECONDARY)).child(trf(
                "ui.inbox.permission.wants",
                &[("agent", agent.clone())],
            )))
            .child(mono_block(command.clone()))
            .child(muted(reason.clone()))
            .child(actions(
                cx,
                vec![
                    (
                        format!("allow-once-{key}"),
                        tr("ui.inbox.permission.once"),
                        BtnKind::Primary,
                        Answer::Allow(PermissionScope::Once),
                    ),
                    (
                        format!("allow-project-{key}"),
                        tr("ui.inbox.permission.project"),
                        BtnKind::Secondary,
                        Answer::Allow(PermissionScope::Project),
                    ),
                    (
                        format!("allow-agent-{key}"),
                        tr("ui.inbox.permission.agent"),
                        BtnKind::Secondary,
                        Answer::Allow(PermissionScope::Agent),
                    ),
                    (
                        format!("deny-{key}"),
                        tr("ui.inbox.permission.no"),
                        BtnKind::Danger,
                        Answer::Deny,
                    ),
                ],
            )),
        DecisionBody::Question { text, options } => {
            let input = shell.inbox.reply_input(&decision.id, window, cx);
            let reply_id = decision.id.clone();
            let reply_input = input.clone();
            let mut options_row = div().flex().flex_wrap().gap_2();
            for (ix, option) in options.iter().enumerate() {
                let id = decision.id.clone();
                let option = option.clone();
                options_row = options_row.child(
                    choice(format!("option-{key}-{ix}"), option.clone(), false).on_click(
                        cx.listener(move |this, _, window, cx| {
                            answer(this, &id, Answer::Reply(option.clone()), None, window, cx)
                        }),
                    ),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().child(text.clone()))
                .child(options_row)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&input)))
                        .child(
                            button(
                                format!("reply-{key}"),
                                tr("ui.inbox.reply.send"),
                                BtnKind::Primary,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let text = reply_input.read(cx).value().trim().to_string();
                                    if text.is_empty() {
                                        return;
                                    }
                                    reply_input
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                    answer(this, &reply_id, Answer::Reply(text), None, window, cx);
                                },
                            )),
                        ),
                )
                .child(actions(
                    cx,
                    vec![(
                        format!("pause-{key}"),
                        tr("ui.inbox.reply.pause"),
                        BtnKind::Ghost,
                        Answer::PauseTask,
                    )],
                ))
        }
        DecisionBody::PlanReview {
            plan_file,
            author,
            title,
            steps,
            criteria,
        } => {
            let mut list = div().flex().flex_col().gap_1();
            for (ix, step) in steps.iter().enumerate() {
                list = list.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(
                            div()
                                .w(px(18.))
                                .text_color(c(theme::TEXT_SUBTLE))
                                .child(format!("{}.", ix + 1)),
                        )
                        .child(step.clone()),
                );
            }
            let mut crit = div().flex().flex_col().gap_1();
            for item in criteria {
                crit = crit.child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().text_color(c(theme::SUCCESS)).child("✓"))
                        .child(item.clone()),
                );
            }
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(muted(trf(
                    "ui.inbox.plan.by",
                    &[("file", plan_file.clone()), ("author", author.clone())],
                )))
                .child(div().font_weight(FontWeight::MEDIUM).child(title.clone()))
                .child(list)
                .child(section_label(tr("ui.inbox.plan.criteria")))
                .child(crit)
                .child(actions(
                    cx,
                    vec![
                        (
                            format!("approve-{key}"),
                            tr("ui.inbox.plan.approve"),
                            BtnKind::Primary,
                            Answer::Approve,
                        ),
                        (
                            format!("changes-{key}"),
                            tr("ui.inbox.plan.changes"),
                            BtnKind::Secondary,
                            Answer::RequestChanges,
                        ),
                    ],
                ))
        }
        DecisionBody::DiffReview { summary, files } => {
            let task = decision.task.clone();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().child(summary.clone()))
                .child(muted(trn("ui.inbox.diff.files", files)))
                .child(
                    div().flex().child(
                        button(
                            format!("open-review-{key}"),
                            tr("ui.inbox.diff.open"),
                            BtnKind::Primary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                this.go(Route::Review(task.clone()), window, cx)
                            },
                        )),
                    ),
                )
        }
        DecisionBody::StepFailure { agent, error } => {
            let who = agent
                .clone()
                .map(|a| trf("ui.inbox.failure.agent", &[("agent", a)]).to_string())
                .unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(muted(who))
                .child(mono_block(error.clone()))
                .child(actions(
                    cx,
                    vec![
                        (
                            format!("retry-{key}"),
                            tr("ui.inbox.failure.retry"),
                            BtnKind::Primary,
                            Answer::Retry,
                        ),
                        (
                            format!("skip-{key}"),
                            tr("ui.inbox.failure.skip"),
                            BtnKind::Secondary,
                            Answer::Skip,
                        ),
                        (
                            format!("abort-{key}"),
                            tr("ui.inbox.failure.abort"),
                            BtnKind::Danger,
                            Answer::Abort,
                        ),
                    ],
                ))
        }
    };
    card().gap_3().p_4().child(head).child(body)
}
