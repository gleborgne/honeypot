//! "Your turn" (Decisions.dc.html): everything that waits for the human, blocking agents first.
//!
//! Each card says what is asked, by which agent, on which task and project, since when, what
//! happens if the human says yes, and gives the context needed to decide (the exact command,
//! the question and its options, the plan, the proposed task).

use std::collections::HashMap;

use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::RequestId;

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
use crate::screens::cockpit::Tab;
use crate::theme::{self, c};
use crate::viewmodel::{self, DecisionKind};

#[derive(Default)]
pub struct InboxState {
    /// One reply box per question, created when first shown.
    replies: HashMap<String, Entity<InputState>>,
    /// Proposals being edited before they are accepted, by proposal id.
    editors: HashMap<String, ProposalEditor>,
}

/// The form of a proposal opened with "Edit, then accept".
struct ProposalEditor {
    title: Entity<InputState>,
    description: Entity<TextareaState>,
    criteria: Entity<TextareaState>,
    /// Why the form cannot be sent yet.
    error: Option<String>,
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

    fn open_editor(
        &mut self,
        id: &RequestId,
        edits: &ProposalEdits,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let title = cx.new(|cx| InputState::new(window, cx));
        title.update(cx, |i, cx| i.set_value(edits.title.clone(), window, cx));
        let description = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 8));
        description.update(cx, |i, cx| {
            i.set_value(edits.description.clone(), window, cx)
        });
        let criteria = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 8));
        criteria.update(cx, |i, cx| {
            i.set_value(edits.criteria.join("\n"), window, cx)
        });
        self.editors.insert(
            id.to_string(),
            ProposalEditor {
                title,
                description,
                criteria,
                error: None,
            },
        );
    }
}

/// One criterion per non-empty line.
pub fn parse_criteria(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_owned)
        .collect()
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
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .items_baseline()
                    .gap_3()
                    .child(page_title(tr("ui.inbox.title")))
                    .child(muted(trn("ui.inbox.count", inbox.len()))),
            )
            .child(muted(tr("ui.inbox.hint"))),
    );
    if inbox.is_empty() {
        column = column.child(nothing_waits(cx));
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

/// The empty inbox: says that nothing waits, what will appear here, and offers the next step.
fn nothing_waits(cx: &mut Context<Shell>) -> Div {
    card()
        .items_center()
        .gap_3()
        .p_8()
        .child(icon_colored(
            AppIcon::Inbox,
            ICON_EMPTY,
            theme::BORDER_STRONG,
        ))
        .child(
            div()
                .text_size(px(theme::TEXT_BODY + 2.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(tr("ui.inbox.nothing.title")),
        )
        .child(
            div()
                .max_w(px(520.))
                .text_center()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(tr("ui.inbox.nothing.body")),
        )
        .child(
            button_with_icon(
                "inbox-new-task",
                AppIcon::Plus,
                tr("ui.inbox.nothing.action"),
                BtnKind::Secondary,
            )
            .on_click(cx.listener(|this, _, window, cx| this.go(Route::NewTask, window, cx))),
        )
}

fn kind_icon(kind: DecisionKind) -> AppIcon {
    match kind {
        DecisionKind::Permission => AppIcon::Permission,
        DecisionKind::Question => AppIcon::Question,
        DecisionKind::Plan => AppIcon::Plan,
        DecisionKind::Diff => AppIcon::Diff,
        DecisionKind::Failure => AppIcon::Failure,
        DecisionKind::Proposal => AppIcon::Proposal,
    }
}

fn kind_colors(kind: DecisionKind) -> (u32, u32) {
    match kind {
        DecisionKind::Permission => (theme::ACCENT, theme::TEXT),
        DecisionKind::Question => (theme::KIND_QUESTION_BG, theme::RUNNING_TEXT),
        DecisionKind::Plan | DecisionKind::Diff => (theme::KIND_REVIEW_BG, theme::LINK),
        DecisionKind::Failure => (theme::DANGER_BG, theme::DANGER),
        DecisionKind::Proposal => (theme::SUCCESS_BG, theme::SUCCESS_TEXT),
    }
}

/// The agent behind a decision, when the service says which one.
pub fn agent_of(decision: &Decision) -> Option<String> {
    match &decision.body {
        DecisionBody::Permission { agent, .. } => Some(agent.clone()),
        DecisionBody::StepFailure { agent, .. } => agent.clone(),
        DecisionBody::TaskProposal { proposed_by, .. } => Some(proposed_by.clone()),
        _ => None,
    }
    .filter(|a| !a.is_empty())
}

/// Name of the project, falling back to its id.
pub fn project_label(decision: &Decision) -> String {
    if decision.project_name.is_empty() {
        decision.project.to_string()
    } else {
        decision.project_name.clone()
    }
}

/// What happens if the human says yes (and no), in a sentence.
fn effect_text(decision: &Decision) -> String {
    let key = match &decision.body {
        DecisionBody::Permission { .. } => "ui.inbox.effect.permission",
        DecisionBody::Question { .. } => "ui.inbox.effect.question",
        DecisionBody::PlanReview { .. } => "ui.inbox.effect.plan",
        DecisionBody::DiffReview { .. } => "ui.inbox.effect.diff",
        DecisionBody::StepFailure { .. } => "ui.inbox.effect.failure",
        DecisionBody::TaskProposal { .. } => {
            return trf(
                "ui.inbox.effect.proposal",
                &[("project", project_label(decision))],
            )
            .to_string();
        }
    };
    tr(key).to_string()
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

    // Who, where, when: the agent, the project by name and the step, then the age.
    let mut meta = Vec::new();
    if let Some(agent) = agent_of(decision) {
        meta.push(trf("ui.inbox.by", &[("agent", agent)]).to_string());
    }
    meta.push(project_label(decision));
    meta.push(decision.step.to_string());
    let title = if decision.task_title.is_empty() {
        tr(kind.label_key()).to_string()
    } else {
        format!("{} · {}", tr(kind.label_key()), decision.task_title)
    };
    let head = div()
        .flex()
        .items_center()
        .gap_3()
        .child(icon_badge(kind_icon(kind), bg, fg))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                .child(
                    div()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(meta.join(" · ")),
                ),
        )
        .child(
            div().flex_none().child(muted(
                trf(
                    "ui.inbox.since",
                    &[("age", viewmodel::format_age(decision.minutes_ago))],
                )
                .to_string(),
            )),
        );
    let head = if decision.task.as_str().is_empty() {
        head
    } else {
        head.child(links(decision, cx))
    };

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
    let effect = || {
        div()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_SUBTLE))
            .child(effect_text(decision))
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
            .child(muted(if reason.is_empty() {
                tr("ui.inbox.permission.no_reason").to_string()
            } else {
                trf("ui.inbox.permission.why", &[("reason", reason.clone())]).to_string()
            }))
            .child(effect())
            .child(actions(
                cx,
                vec![
                    (
                        format!("allow-once-{key}"),
                        tr("ui.inbox.permission.once"),
                        BtnKind::Primary,
                        Answer::Allow(PermissionScope::Once),
                    ),
                    // "Always" is remembered: in `projet.yaml` for every agent of the project,
                    // or in the agent's file for that agent everywhere (spec §5). Both can be
                    // revoked from the project page.
                    (
                        format!("allow-always-project-{key}"),
                        tr("ui.inbox.permission.always_project"),
                        BtnKind::Secondary,
                        Answer::Allow(PermissionScope::Project),
                    ),
                    (
                        format!("allow-always-agent-{key}"),
                        trf(
                            "ui.inbox.permission.always_agent",
                            &[("agent", agent.clone())],
                        ),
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
            ))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(trf(
                        "ui.inbox.permission.always_project_note",
                        &[("project", decision.project_name.clone())],
                    ))
                    .child(trf(
                        "ui.inbox.permission.always_agent_note",
                        &[("agent", agent.clone())],
                    )),
            ),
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
                            button_with_icon(
                                format!("reply-{key}"),
                                AppIcon::Send,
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
                .child(effect())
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
                        .items_center()
                        .child(icon_colored(AppIcon::Check, ICON_SMALL, theme::SUCCESS))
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
                .child(effect())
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
                .child(effect())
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
                .child(effect())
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
        DecisionBody::TaskProposal {
            title,
            description,
            criteria,
            proposed_by,
        } => proposal_body(
            shell,
            decision,
            ProposalView {
                title,
                description,
                criteria,
                proposed_by,
            },
            effect_text(decision),
            window,
            cx,
        ),
    };

    card().gap_3().p_4().child(head).child(body)
}

/// "Open the task" and "See the execution": where the decision comes from, as icon buttons.
fn links(decision: &Decision, cx: &mut Context<Shell>) -> Div {
    let key = decision.id.to_string();
    let task = decision.task.clone();
    let execution_task = decision.task.clone();
    div()
        .flex()
        .flex_none()
        .gap_0p5()
        .child(
            icon_button(
                format!("open-task-{key}"),
                AppIcon::OpenTask,
                tr("ui.inbox.link.task"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&task, window, cx);
            })),
        )
        .child(
            icon_button(
                format!("open-execution-{key}"),
                AppIcon::Log,
                tr("ui.inbox.link.execution"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&execution_task, window, cx);
                this.cockpit.tab = Tab::Log;
            })),
        )
}

struct ProposalView<'a> {
    title: &'a str,
    description: &'a str,
    criteria: &'a [String],
    proposed_by: &'a str,
}

/// A task proposed by an agent: what it says, where it comes from, accept (maybe after an
/// edit) or dismiss.
fn proposal_body(
    shell: &mut Shell,
    decision: &Decision,
    view: ProposalView<'_>,
    effect: String,
    _window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
    let id = decision.id.clone();
    let edits = ProposalEdits {
        title: view.title.to_owned(),
        description: view.description.to_owned(),
        criteria: view.criteria.to_vec(),
    };
    let origin = if decision.task_title.is_empty() {
        trf(
            "ui.inbox.proposal.by_unknown_task",
            &[("agent", view.proposed_by.to_owned())],
        )
    } else {
        trf(
            "ui.inbox.proposal.by",
            &[
                ("agent", view.proposed_by.to_owned()),
                ("task", decision.task_title.clone()),
            ],
        )
    };
    let effect_line = div()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(effect);

    if let Some(editor) = shell.inbox.editors.get(&key) {
        let field = |label: SharedString, input: AnyElement| {
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(section_label(label))
                .child(input)
        };
        let mut form = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(muted(origin))
            .child(field(
                tr("ui.inbox.proposal.title_label"),
                Input::new(&editor.title).into_any_element(),
            ))
            .child(field(
                tr("ui.inbox.proposal.description_label"),
                Textarea::new(&editor.description).into_any_element(),
            ))
            .child(field(
                tr("ui.inbox.proposal.criteria_label"),
                Textarea::new(&editor.criteria).into_any_element(),
            ));
        if let Some(error) = &editor.error {
            form = form.child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .text_color(c(theme::DANGER))
                    .child(error.clone()),
            );
        }
        let (title, description, criteria) = (
            editor.title.clone(),
            editor.description.clone(),
            editor.criteria.clone(),
        );
        let submit_key = key.clone();
        let cancel_key = key.clone();
        return form.child(effect_line).child(
            div()
                .flex()
                .gap_2()
                .child(
                    button(
                        format!("proposal-create-{key}"),
                        tr("ui.inbox.proposal.create"),
                        BtnKind::Primary,
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let title_text = title.read(cx).value().trim().to_string();
                        if title_text.is_empty() {
                            if let Some(editor) = this.inbox.editors.get_mut(&submit_key) {
                                editor.error =
                                    Some(tr("ui.inbox.proposal.title_required").to_string());
                            }
                            cx.notify();
                            return;
                        }
                        let edits = ProposalEdits {
                            title: title_text,
                            description: description.read(cx).value().trim().to_string(),
                            criteria: parse_criteria(&criteria.read(cx).value()),
                        };
                        this.inbox.editors.remove(&submit_key);
                        let id = RequestId::from(submit_key.as_str());
                        answer(this, &id, Answer::AcceptProposal(edits), None, window, cx);
                    })),
                )
                .child(
                    button(
                        format!("proposal-cancel-{key}"),
                        tr("ui.inbox.proposal.cancel"),
                        BtnKind::Ghost,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.inbox.editors.remove(&cancel_key);
                        cx.notify();
                    })),
                ),
        );
    }

    let mut body = div().flex().flex_col().gap_2().child(muted(origin)).child(
        div()
            .font_weight(FontWeight::MEDIUM)
            .child(view.title.to_owned()),
    );
    body = body.child(if view.description.is_empty() {
        muted(tr("ui.inbox.proposal.no_description"))
    } else {
        div().child(view.description.to_owned())
    });
    if !view.criteria.is_empty() {
        let mut list = div().flex().flex_col().gap_1();
        for item in view.criteria {
            list = list.child(
                div()
                    .flex()
                    .gap_2()
                    .items_center()
                    .child(icon_colored(AppIcon::Check, ICON_SMALL, theme::SUCCESS))
                    .child(item.clone()),
            );
        }
        body = body
            .child(section_label(tr("ui.inbox.proposal.criteria")))
            .child(list);
    }
    let (accept_id, edit_id, dismiss_id) = (id.clone(), id.clone(), id);
    let accept_edits = edits.clone();
    body.child(effect_line).child(
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .child(
                button(
                    format!("proposal-accept-{key}"),
                    tr("ui.inbox.proposal.accept"),
                    BtnKind::Primary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    answer(
                        this,
                        &accept_id,
                        Answer::AcceptProposal(accept_edits.clone()),
                        None,
                        window,
                        cx,
                    )
                })),
            )
            .child(
                button(
                    format!("proposal-edit-{key}"),
                    tr("ui.inbox.proposal.edit"),
                    BtnKind::Secondary,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.inbox.open_editor(&edit_id, &edits, window, cx);
                    cx.notify();
                })),
            )
            .child(
                button(
                    format!("proposal-dismiss-{key}"),
                    tr("ui.inbox.proposal.dismiss"),
                    BtnKind::Ghost,
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    answer(this, &dismiss_id, Answer::DismissProposal, None, window, cx)
                })),
            ),
    )
}

#[cfg(test)]
mod tests {
    // Explicit imports: the glob of gpui_kit would shadow the std test attribute.
    use super::{agent_of, parse_criteria, project_label};
    use crate::client::{Decision, DecisionBody};

    #[test]
    fn criteria_are_one_per_non_empty_line() {
        assert_eq!(
            parse_criteria("  one \n\n two\r\n   \nthree"),
            vec!["one", "two", "three"]
        );
        assert!(parse_criteria("").is_empty());
    }

    fn decision(body: DecisionBody) -> Decision {
        Decision {
            id: "r1".into(),
            execution: "e1".into(),
            task: "t1".into(),
            task_title: "Add login".into(),
            project: "demo".into(),
            project_name: String::new(),
            step: "s1".into(),
            minutes_ago: 3,
            body,
        }
    }

    #[test]
    fn the_project_is_shown_by_name_when_known() {
        let mut d = decision(DecisionBody::Question {
            text: "?".into(),
            options: vec![],
        });
        assert_eq!(project_label(&d), "demo");
        d.project_name = "Demo app".into();
        assert_eq!(project_label(&d), "Demo app");
    }

    #[test]
    fn the_agent_comes_from_the_permission_failure_or_proposal() {
        let permission = decision(DecisionBody::Permission {
            agent: "dev-2".into(),
            command: "Bash: ls".into(),
            reason: String::new(),
        });
        assert_eq!(agent_of(&permission).as_deref(), Some("dev-2"));
        let proposal = decision(DecisionBody::TaskProposal {
            title: "t".into(),
            description: String::new(),
            criteria: vec![],
            proposed_by: "reviewer".into(),
        });
        assert_eq!(agent_of(&proposal).as_deref(), Some("reviewer"));
        let question = decision(DecisionBody::Question {
            text: "?".into(),
            options: vec![],
        });
        assert_eq!(agent_of(&question), None);
    }
}
