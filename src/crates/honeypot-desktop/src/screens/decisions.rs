//! What waits for the human, as a card: the board, the thread and the technical page share it.
//!
//! A card says what is asked, by which agent, on which task and project, since when, what
//! happens if the human says yes, and gives the context needed to decide (the exact command,
//! the question and its options, the plan).

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::*;
use honeypot_core::RequestId;

use crate::app::{Route, Shell};
use crate::dictation;
use crate::screens::board::proposal_view;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf, trn};
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review;
use honeypot_view::team::versions_asked;
use honeypot_view::viewmodel::{self, Always, Choice, DecisionKind};

mod hiding;
mod permission;
mod reply;
pub mod sending;
mod stuck;
mod versions;

pub use hiding::{hide_alert, show_again};
pub use reply::{send_reply, toggle_reply};
pub use stuck::alerts_card;

#[derive(Default)]
pub struct DecisionsState {
    /// One reply box per question, created when first shown.
    replies: HashMap<String, Entity<InputState>>,
    /// The permission cards that show their command whole.
    unfolded: HashSet<String>,
    /// The folder picked for "Always", by request. None: only the file asked.
    folders: HashMap<String, String>,
    /// The questions whose field for another answer is open.
    replying: HashMap<String, Subscription>,
    hiding: hiding::Hiding,
    /// The answers given and what became of them, by request (or by task, for a stopped run).
    sent: HashMap<String, sending::Sent>,
}

impl DecisionsState {
    /// Another language: the replies keep their words and take its hint. The empty ones are made
    /// again when they show, each with its own.
    pub fn say_hints(&mut self, window: &mut Window, cx: &mut App) {
        (self.replies).retain(|_, field| !field.read(cx).value().is_empty());
        self.replying.retain(|id, _| self.replies.contains_key(id));
        for field in self.replies.values() {
            let hint = tr("ui.inbox.reply.placeholder");
            field.update(cx, |field, cx| field.set_placeholder(hint, window, cx));
        }
    }

    pub fn forget_sent(&mut self, id: &str) {
        self.sent.remove(id);
    }

    /// Is the keyboard in the reply of a request?
    pub fn is_typing(&self, window: &Window, cx: &App) -> bool {
        let mut replies = self.replies.values();
        replies.any(|input| input.focus_handle(cx).is_focused(window))
    }

    /// The words typed for this request, when there are some.
    pub fn draft(&self, id: &str, cx: &App) -> Option<Entity<InputState>> {
        let input = self.replies.get(id)?;
        (!input.read(cx).value().trim().is_empty()).then(|| input.clone())
    }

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

    /// The optional message of "Have the agents fix it", one per failed step.
    fn fix_input(
        &mut self,
        id: &RequestId,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Entity<InputState> {
        self.replies
            .entry(id.to_string())
            .or_insert_with(|| {
                cx.new(|cx| {
                    InputState::new(window, cx)
                        .placeholder(tr("ui.inbox.failure.message_placeholder"))
                })
            })
            .clone()
    }
}

/// Sends an answer given outside the card of its request. Never twice: see [`sending`].
pub fn answer(
    shell: &mut Shell,
    id: &RequestId,
    answer: Answer,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let words = match &answer {
        Answer::Reply(text) => text.clone().into(),
        Answer::Allow(_) => tr("ui.inbox.permission.once"),
        Answer::Deny => tr("ui.inbox.permission.no"),
        _ => SharedString::default(),
    };
    sending::send(shell, id, answer, words, window, cx);
}

/// "Always", for the folder picked on the card when there is one.
fn allow_always(shell: &Shell, id: &RequestId, scope: PermissionScope) -> Answer {
    match shell.decisions.folders.get(&id.to_string()) {
        Some(folder) => Answer::AllowFolder(scope, folder.clone()),
        None => Answer::Allow(scope),
    }
}

/// Gives one answer to a decision: a click on its button.
pub fn run_choice(
    shell: &mut Shell,
    decision: &Decision,
    choice: Choice,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let id = &decision.id;
    let opens = matches!(choice, Choice::OpenReview);
    if !opens && shell.store.last_known().is_some() && shell.store.asker(id).is_none() {
        // Nobody would take the answer, and none is kept for later.
        shell.store.error = Some(super::cut_notice::refused().to_string().into());
        cx.notify();
        return;
    }
    let reply = match choice {
        Choice::AllowOnce => Answer::Allow(PermissionScope::Once),
        Choice::AllowProject => allow_always(shell, id, PermissionScope::Project),
        Choice::AllowAgent => allow_always(shell, id, PermissionScope::Agent),
        Choice::Deny => Answer::Deny,
        Choice::Option(ix) => match &decision.body {
            DecisionBody::Question { options, .. } => match options.get(ix) {
                Some(option) => Answer::Reply(option.clone()),
                None => return,
            },
            _ => return,
        },
        Choice::PauseTask => Answer::PauseTask,
        Choice::ApprovePlan => Answer::Approve,
        Choice::PlanChanges => Answer::RequestChanges,
        Choice::OpenReview => {
            shell.go(Route::Review(decision.task.clone()), window, cx);
            return;
        }
        // A blocker: the review comes first, whatever asked for the approval.
        Choice::ApproveReview if !viewmodel::decision_choices(&decision.body).contains(&choice) => {
            shell.go(Route::Review(decision.task.clone()), window, cx);
            return;
        }
        Choice::ApproveReview if ends_run(decision) => {
            super::close_task::ask_approved(shell, decision, window, cx);
            cx.notify();
            return;
        }
        Choice::ApproveReview => Answer::Approve,
        Choice::FixIt => {
            // The message is optional: the failure itself goes back to the agents.
            let text = match shell.decisions.replies.get(&id.to_string()) {
                // It stays in its field until the service takes it.
                Some(input) => input.read(cx).value().trim().to_string(),
                None => String::new(),
            };
            Answer::Reply(text)
        }
        Choice::Retry => Answer::Retry,
        Choice::Skip => Answer::Skip,
        Choice::Abort => Answer::Abort,
        Choice::DismissProposal => Answer::DismissProposal,
        Choice::DismissAlert => {
            let alert = id.clone();
            shell.call_to(
                shell.machine_asking(&alert),
                window,
                cx,
                move |client| client.dismiss_alert(&alert),
                |_, _, _, _| {},
            );
            return;
        }
    };
    let words = match &reply {
        Answer::Reply(text) if !text.is_empty() => text.clone().into(),
        _ => choice_label(decision, choice),
    };
    sending::send(shell, id, reply, words, window, cx);
}

pub(crate) fn kind_icon(kind: DecisionKind) -> AppIcon {
    match kind {
        DecisionKind::Permission => AppIcon::Permission,
        DecisionKind::Question => AppIcon::Question,
        DecisionKind::Plan => AppIcon::Plan,
        DecisionKind::Diff => AppIcon::Diff,
        DecisionKind::Failure => AppIcon::Failure,
        DecisionKind::Proposal => AppIcon::Proposal,
        DecisionKind::Stuck => AppIcon::Stuck,
    }
}

/// The title a decision shows: its task's.
fn task_title(decision: &Decision) -> Option<String> {
    Some(decision.task_title.clone()).filter(|t| !t.is_empty())
}

pub(crate) fn kind_colors(kind: DecisionKind) -> (theme::Color, theme::Color) {
    match kind {
        DecisionKind::Permission => (theme::ACCENT, theme::ON_ACCENT),
        DecisionKind::Question => (theme::KIND_QUESTION_BG, theme::RUNNING_TEXT),
        DecisionKind::Plan | DecisionKind::Diff => (theme::KIND_REVIEW_BG, theme::LINK),
        DecisionKind::Failure => (theme::DANGER_BG, theme::DANGER),
        DecisionKind::Proposal => (theme::SUCCESS_BG, theme::SUCCESS_TEXT),
        DecisionKind::Stuck => (theme::DANGER_BG, theme::DANGER),
    }
}

/// The agent behind a decision, when the service says which one.
pub fn agent_of(decision: &Decision) -> Option<String> {
    match &decision.body {
        DecisionBody::Permission { agent, .. } => Some(agent.clone()),
        DecisionBody::StepFailure { agent, .. } => agent.clone(),
        DecisionBody::TaskProposal { proposed_by, .. } => Some(proposed_by.clone()),
        DecisionBody::StuckAlert { agent, .. } => agent.clone(),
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

/// The card of one decision, with its answer buttons. Every button gives its answer through
/// [`run_choice`].
pub fn decision_card(
    shell: &mut Shell,
    decision: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    if matches!(decision.body, DecisionBody::TaskProposal { .. }) {
        return card().child(proposal_view(shell, decision, cx));
    }
    let kind = viewmodel::decision_kind(decision);
    // Who, where, when: the agent, the project by name and the step, then the age.
    let mut meta = Vec::new();
    if let Some(agent) = agent_of(decision) {
        meta.push(trf("ui.inbox.by", &[("agent", agent)]).to_string());
    }
    meta.push(project_label(decision));
    meta.push(decision.step.to_string());
    let meta: Vec<String> = meta.into_iter().filter(|m| !m.trim().is_empty()).collect();
    let title = match task_title(decision) {
        Some(task) => format!("{} · {}", tr(kind.label_key()), task),
        None => tr(kind.label_key()).to_string(),
    };
    let head = head(kind, title, meta.join(" · "))
        .children(decision.overdue.then(|| overdue_marker(decision)))
        .child(div().flex_none().child(muted(trf(
            // A failed step did not ask anything: it failed. An alert is raised, not asked.
            match decision.body {
                DecisionBody::StepFailure { .. } => "ui.inbox.failed_ago",
                DecisionBody::StuckAlert { .. } => "ui.stall.since",
                _ => "ui.inbox.since",
            },
            &[("age", viewmodel::format_age(decision.minutes_ago))],
        ))));
    let body = decision_body(shell, decision, window, cx);
    card().gap_3().p_4().child(head).child(body)
}

/// What is asked and its answers, without the title of the card.
pub fn decision_body(
    shell: &mut Shell,
    decision: &Decision,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    if let Some(asked) = versions_asked(decision) {
        return versions::body(shell, decision, asked, cx);
    }
    match &decision.body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => {
            let workdir = workdir_of(shell, decision);
            let facts = viewmodel::permission_facts(tool, input, workdir.as_deref());
            permission::body(shell, decision, &facts, [agent, tool, command, reason], cx)
        }
        DecisionBody::Question { text, .. } => {
            let input = shell.decisions.reply_input(&decision.id, window, cx);
            let reply_id = decision.id.clone();
            let reply_input = input.clone();
            let key = decision.id.to_string();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(selectable(format!("question-{key}"), text.clone()))
                .child(choice_row(shell, decision, None, cx))
                // One answer at a time: the field comes back, with its words, if it is refused.
                .children((!sending::is_busy(shell, &key)).then(|| {
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(dictation::beside(
                            &input,
                            Input::new(&input),
                            cx,
                        )))
                        .child(
                            with_tooltip(
                                button_with_icon(
                                    format!("reply-{key}"),
                                    AppIcon::Send,
                                    tr("ui.inbox.reply.send"),
                                    BtnKind::Secondary,
                                ),
                                tr("ui.inbox.tip.reply"),
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    let text = reply_input.read(cx).value().trim().to_string();
                                    if text.is_empty() {
                                        return;
                                    }
                                    answer(this, &reply_id, Answer::Reply(text), window, cx);
                                },
                            )),
                        )
                }))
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
                        .child(
                            selectable(format!("plan-step-{ix}-{}", decision.id), step.clone())
                                .flex_1(),
                        ),
                );
            }
            let mut crit = div().flex().flex_col().gap_1();
            for (ix, item) in criteria.iter().enumerate() {
                crit = crit.child(
                    div()
                        .flex()
                        .gap_2()
                        .items_center()
                        .child(icon_colored(AppIcon::Check, ICON_SMALL, theme::SUCCESS))
                        .child(
                            selectable(
                                format!("plan-criterion-{ix}-{}", decision.id),
                                item.clone(),
                            )
                            .flex_1(),
                        ),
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
                .child(
                    selectable(format!("plan-title-{}", decision.id), title.clone())
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(list)
                .child(section_label(tr("ui.inbox.plan.criteria")))
                .child(crit)
                .child(choice_row(shell, decision, None, cx))
        }
        DecisionBody::DiffReview { summary, files, .. } => div()
            .flex()
            .flex_col()
            .gap_2()
            .children(review_notice(shell, decision))
            .child(selectable(
                format!("diff-summary-{}", decision.id),
                summary.clone(),
            ))
            // The service does not count them for a decision: 0 is "not known".
            .children((*files > 0).then(|| muted(trn("ui.inbox.diff.files", *files))))
            .child(choice_row(shell, decision, None, cx)),
        DecisionBody::StepFailure { agent, error } => {
            // No empty line above the error when the agent is unknown.
            let who = agent
                .clone()
                .filter(|a| !a.is_empty())
                .map(|a| muted(trf("ui.inbox.failure.agent", &[("agent", a)])));
            let input = shell.decisions.fix_input(&decision.id, window, cx);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(who)
                .child(mono_block(selectable(
                    format!("failure-{}", decision.id),
                    error.clone(),
                )))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(section_label(tr("ui.inbox.failure.message")))
                        .child(dictation::beside(&input, Input::new(&input), cx)),
                )
                .child(choice_row(shell, decision, None, cx))
        }
        // Shown above, in its own form.
        DecisionBody::TaskProposal { .. } => div(),
        DecisionBody::StuckAlert {
            rule,
            agent,
            details,
        } => stuck::body(decision, *rule, agent.as_deref(), details, cx),
    }
}

/// The first line of a card: what it is, then where in small.
fn head(kind: DecisionKind, title: String, meta: String) -> Div {
    let (bg, fg) = kind_colors(kind);
    div()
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
                        .text_size(theme::text_meta())
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(meta),
                ),
        )
}

/// "overdue": the decision waits longer than the delay of the stall settings.
fn overdue_marker(decision: &Decision) -> Stateful<Div> {
    alert_pill(
        format!("overdue-{}", decision.id),
        AppIcon::Overdue,
        tr("ui.inbox.overdue"),
        tr("ui.inbox.overdue_tip"),
    )
}

/// The folder the agent of a decision works in: the first working folder of its run, when the
/// client cache has it.
fn workdir_of(shell: &mut Shell, decision: &Decision) -> Option<String> {
    if decision.task.as_str().is_empty() {
        return None;
    }
    let result = shell
        .store
        .at(&decision.task)
        .client
        .execution(&decision.task);
    shell
        .store
        .keep(result)
        .flatten()
        .filter(|exec| exec.id == decision.execution)
        .and_then(|exec| exec.workdirs.first().cloned())
}

/// Is it a review after which nothing is left to run?
fn ends_run(decision: &Decision) -> bool {
    matches!(
        decision.body,
        DecisionBody::DiffReview {
            last_step: true,
            ..
        }
    )
}

/// What the reviewer agent found, or that no agent reviewed; nothing after an approval.
pub fn review_notice(shell: &Shell, decision: &Decision) -> Option<Div> {
    let rule = viewmodel::quick_review_of(&decision.body)?;
    let notice = agent_review::notice(shell.store.board_task(&decision.task), decision)?;
    Some(if rule.is_blocked() {
        div()
            .flex()
            .w_full()
            .gap_1p5()
            .text_color(c(theme::DANGER))
            .child(div().pt(px(2.)).flex_none().child(icon_colored(
                AppIcon::Failure,
                ICON_SMALL,
                theme::DANGER,
            )))
            .child(div().flex_1().min_w_0().child(notice))
    } else {
        muted(notice)
    })
}

/// The label of a button of a review outside the Review screen.
pub fn review_label(decision: &Decision, choice: Choice) -> SharedString {
    match viewmodel::quick_review_of(&decision.body) {
        Some(rule) if choice == Choice::OpenReview => rule.open_label().into(),
        _ => approve_label(decision),
    }
}

/// What that button does, for its tooltip.
pub fn review_tip(decision: &Decision, choice: Choice) -> SharedString {
    match viewmodel::quick_review_of(&decision.body) {
        Some(rule) if choice == Choice::OpenReview && rule.is_blocked() => {
            tr("ui.review.quick.see_blocker_tip")
        }
        Some(_) if choice == Choice::OpenReview => tr("ui.inbox.tip.review"),
        _ => approve_tip(decision),
    }
}

/// The button that approves a review without opening it.
fn approve_label(decision: &Decision) -> SharedString {
    if ends_run(decision) {
        tr("ui.review.quick.approve_close")
    } else {
        tr("ui.review.quick.approve")
    }
}

/// What that button does, for its tooltip.
fn approve_tip(decision: &Decision) -> SharedString {
    if ends_run(decision) {
        tr("ui.review.quick.approve_close_tip")
    } else {
        tr("ui.review.quick.approve_tip")
    }
}

/// The label of an answer button.
pub fn choice_label(decision: &Decision, choice: Choice) -> SharedString {
    let agent = agent_of(decision).unwrap_or_default();
    match choice {
        Choice::AllowOnce => tr("ui.inbox.permission.once"),
        Choice::AllowProject => tr("ui.inbox.permission.always_project"),
        Choice::AllowAgent => trf("ui.inbox.permission.always_agent", &[("agent", agent)]),
        Choice::Deny => tr("ui.inbox.permission.no"),
        Choice::Option(ix) => match &decision.body {
            DecisionBody::Question { options, .. } => {
                options.get(ix).cloned().unwrap_or_default().into()
            }
            _ => SharedString::default(),
        },
        Choice::PauseTask => tr("ui.inbox.reply.pause"),
        Choice::ApprovePlan => tr("ui.inbox.plan.approve"),
        Choice::PlanChanges => tr("ui.inbox.plan.changes"),
        Choice::OpenReview | Choice::ApproveReview => review_label(decision, choice),
        Choice::FixIt => tr("ui.inbox.failure.fix"),
        Choice::Retry => tr("ui.inbox.failure.retry"),
        Choice::Skip => tr("ui.inbox.failure.skip"),
        Choice::Abort => tr("ui.inbox.failure.abort"),
        Choice::DismissProposal => tr("ui.inbox.proposal.dismiss"),
        Choice::DismissAlert => tr("ui.stall.dismiss"),
    }
}

/// What an answer does, for its tooltip.
fn choice_tips(decision: &Decision, choice: Choice, always: Option<&Always>) -> Vec<SharedString> {
    let agent = agent_of(decision).unwrap_or_default();
    match choice {
        Choice::AllowOnce => vec![tr("ui.inbox.tip.allow")],
        Choice::AllowProject => vec![trf(
            "ui.inbox.permission.always_project_note",
            &[("project", project_label(decision))],
        )]
        .into_iter()
        .chain(always.map(permission::always_tip))
        .collect(),
        Choice::AllowAgent => vec![trf(
            "ui.inbox.permission.always_agent_note",
            &[("agent", agent)],
        )]
        .into_iter()
        .chain(always.map(permission::always_tip))
        .collect(),
        Choice::Deny => vec![tr("ui.inbox.tip.deny")],
        Choice::ApprovePlan => vec![tr("ui.inbox.tip.plan_approve")],
        Choice::PlanChanges => vec![tr("ui.inbox.tip.plan_changes")],
        Choice::OpenReview | Choice::ApproveReview => vec![review_tip(decision, choice)],
        Choice::FixIt => vec![tr("ui.inbox.tip.fix")],
        Choice::Retry => vec![tr("ui.inbox.tip.retry")],
        Choice::Skip => vec![tr("ui.inbox.tip.skip")],
        Choice::Abort => vec![tr("ui.inbox.tip.abort")],
        Choice::DismissProposal => vec![tr("ui.inbox.tip.dismiss")],
        Choice::DismissAlert => vec![tr("ui.stall.dismiss_tip")],
        Choice::Option(_) | Choice::PauseTask => vec![],
    }
}

/// The answer buttons of a decision, in the order of [`viewmodel::decision_choices`].
fn choice_row(
    shell: &Shell,
    decision: &Decision,
    always: Option<&Always>,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
    if let Some(line) = sending::busy_line(shell, &key) {
        return line;
    }
    if shell.store.silent_place(&decision.task).is_some() {
        return muted(tr("ui.machines.thread.answer_later"));
    }
    let mut row = div().flex().flex_wrap().gap_2();
    for (ix, choice) in viewmodel::decision_choices(&decision.body)
        .into_iter()
        .enumerate()
    {
        let btn = button(
            format!("choice-{key}-{ix}"),
            choice_label(decision, choice),
            viewmodel::choice_style(choice),
        );
        let tips = choice_tips(decision, choice, always);
        let btn = if tips.is_empty() {
            btn
        } else {
            with_tooltip_lines(btn, tips)
        };
        let target = decision.clone();
        row =
            row.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                run_choice(this, &target, choice, window, cx)
            })));
    }
    match sending::failed_line(shell, &key) {
        Some(line) => div().flex().flex_col().gap_2().child(line).child(row),
        None => row,
    }
}

#[cfg(test)]
mod tests {
    // Explicit imports: the glob of gpui_kit would shadow the std test attribute.
    use super::{agent_of, project_label};
    use honeypot_client::{Decision, DecisionBody};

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
            asked_at: None,
            body,
            overdue: false,
            concierge_until: None,
            agent_at_work: false,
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
            tool: "Bash".into(),
            input: serde_json::json!({"command": "ls"}),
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
