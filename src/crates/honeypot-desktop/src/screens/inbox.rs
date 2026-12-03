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
use crate::layout;
use crate::screens::cockpit::Tab;
use crate::screens::inbox_context;
use crate::theme::{self, c};
use crate::viewmodel::{self, Choice, DecisionKind, TagKind};

#[derive(Default)]
pub struct InboxState {
    /// One reply box per question, created when first shown.
    replies: HashMap<String, Entity<InputState>>,
    /// Proposals being edited before they are accepted, by proposal id.
    editors: HashMap<String, ProposalEditor>,
    /// Keyboard focus of the screen (J / K / A / R), created at the first render.
    pub focus: Option<FocusHandle>,
    /// The decision J / K moved to (and the one the wide split view shows).
    selected: Option<RequestId>,
    scroll: ScrollHandle,
    /// Scroll the selected decision into view at the next render.
    reveal: bool,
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

    /// The optional reason of "Refuse" on a launch request.
    fn launch_reason_input(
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
                        .placeholder(tr("ui.inbox.launch.reason_placeholder"))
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
/// The inbox selection moves on to the next decision at once.
pub fn answer(
    shell: &mut Shell,
    id: &RequestId,
    answer: Answer,
    comment: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    advance_past(shell, id);
    let id = id.clone();
    shell.call(
        window,
        cx,
        move |client| client.answer(&id, AnswerRequest { answer, comment }),
        |_, _, _, _| {},
    );
}

/// Chooses the decision the inbox shows (demos, links from other screens).
pub fn select(shell: &mut Shell, id: RequestId) {
    shell.inbox.selected = Some(id);
    shell.inbox.reveal = true;
}

/// After an answer: the selection goes to the decision after `answered` (or before it, when it
/// was the last), so the next one is ready for the keys.
fn advance_past(shell: &mut Shell, answered: &RequestId) {
    let selected = shell.inbox.selected.as_ref();
    if selected.is_some_and(|s| s != answered) {
        return;
    }
    let ids: Vec<RequestId> = ordered(shell).into_iter().map(|d| d.id).collect();
    if let Some(next) = viewmodel::next_selection(&ids, answered) {
        shell.inbox.selected = Some(next);
        shell.inbox.reveal = true;
    }
}

/// The decisions of the inbox, in display order (blocking agents first).
pub(crate) fn ordered(shell: &Shell) -> Vec<Decision> {
    let inbox: Vec<Decision> = shell
        .store
        .inbox_of(shell.project.as_ref())
        .cloned()
        .collect();
    viewmodel::group_decisions(&inbox)
        .into_iter()
        .flat_map(|(_, decisions)| decisions)
        .collect()
}

actions!(
    inbox,
    [
        NextDecision,
        PreviousDecision,
        ApproveDecision,
        RejectDecision,
        Choose1,
        Choose2,
        Choose3,
        Choose4,
        Choose5,
        Choose6,
        Choose7,
        Choose8,
        Choose9
    ]
);

/// J / K move the selection; A / R answer the selected permission or plan; 1 … 9 pick the
/// answers of the selected decision in display order. Not while typing.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("Inbox && !Input");
    vec![
        KeyBinding::new("j", NextDecision, ctx),
        KeyBinding::new("k", PreviousDecision, ctx),
        KeyBinding::new("a", ApproveDecision, ctx),
        KeyBinding::new("r", RejectDecision, ctx),
        KeyBinding::new("1", Choose1, ctx),
        KeyBinding::new("2", Choose2, ctx),
        KeyBinding::new("3", Choose3, ctx),
        KeyBinding::new("4", Choose4, ctx),
        KeyBinding::new("5", Choose5, ctx),
        KeyBinding::new("6", Choose6, ctx),
        KeyBinding::new("7", Choose7, ctx),
        KeyBinding::new("8", Choose8, ctx),
        KeyBinding::new("9", Choose9, ctx),
    ]
}

/// A shortcut of the inbox: `j`, `k`, `a`, `r`, or a digit.
fn on_key(shell: &mut Shell, key: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let decisions = ordered(shell);
    if decisions.is_empty() {
        return;
    }
    let current = shell
        .inbox
        .selected
        .as_ref()
        .and_then(|s| decisions.iter().position(|d| &d.id == s));
    let step = match key {
        "j" => 1,
        "k" => -1,
        "a" | "r" => {
            let Some(decision) = current.map(|ix| &decisions[ix]) else {
                return;
            };
            let approve = key == "a";
            let choice = match decision.body {
                DecisionBody::Permission { .. } if approve => Choice::AllowOnce,
                DecisionBody::Permission { .. } => Choice::Deny,
                DecisionBody::PlanReview { .. } if approve => Choice::ApprovePlan,
                DecisionBody::PlanReview { .. } => Choice::PlanChanges,
                _ => return,
            };
            let decision = decision.clone();
            run_choice(shell, &decision, choice, window, cx);
            return;
        }
        digit => {
            let Some(decision) = current.map(|ix| &decisions[ix]) else {
                return;
            };
            let Some(choice) = digit
                .parse::<usize>()
                .ok()
                .and_then(|n| viewmodel::choice_for_digit(&decision.body, n))
            else {
                return;
            };
            let decision = decision.clone();
            run_choice(shell, &decision, choice, window, cx);
            return;
        }
    };
    let next = match current {
        Some(ix) => (ix as isize + step).clamp(0, decisions.len() as isize - 1) as usize,
        None => 0,
    };
    shell.inbox.selected = Some(decisions[next].id.clone());
    shell.inbox.reveal = true;
    cx.notify();
}

/// Gives one answer to a decision: a click on its button or its digit key.
pub fn run_choice(
    shell: &mut Shell,
    decision: &Decision,
    choice: Choice,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let id = &decision.id;
    let reply = match choice {
        Choice::AllowOnce => Answer::Allow(PermissionScope::Once),
        Choice::AllowProject => Answer::Allow(PermissionScope::Project),
        Choice::AllowAgent => Answer::Allow(PermissionScope::Agent),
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
        Choice::FixIt => {
            // The message is optional: the failure itself goes back to the agents.
            let text = match shell.inbox.replies.get(&id.to_string()) {
                Some(input) => {
                    let text = input.read(cx).value().trim().to_string();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    text
                }
                None => String::new(),
            };
            Answer::Reply(text)
        }
        Choice::Retry => Answer::Retry,
        Choice::Skip => Answer::Skip,
        Choice::Abort => Answer::Abort,
        Choice::AcceptProposal => match &decision.body {
            DecisionBody::TaskProposal {
                title,
                description,
                criteria,
                ..
            } => Answer::AcceptProposal(ProposalEdits {
                title: title.clone(),
                description: description.clone(),
                criteria: criteria.clone(),
            }),
            _ => return,
        },
        Choice::EditProposal => {
            if let DecisionBody::TaskProposal {
                title,
                description,
                criteria,
                ..
            } = &decision.body
            {
                let edits = ProposalEdits {
                    title: title.clone(),
                    description: description.clone(),
                    criteria: criteria.clone(),
                };
                shell.inbox.selected = Some(id.clone());
                shell.inbox.open_editor(id, &edits, window, cx);
                cx.notify();
            }
            return;
        }
        Choice::DismissProposal => Answer::DismissProposal,
        Choice::DismissAlert => {
            advance_past(shell, id);
            let alert = id.clone();
            shell.call(
                window,
                cx,
                move |client| client.dismiss_alert(&alert),
                |_, _, _, _| {},
            );
            return;
        }
        Choice::Launch => {
            // The launch dialog, prefilled from the request; its button approves.
            shell.launch = Some(crate::screens::launch::LaunchDialog::for_approval(
                decision,
                &shell.store,
            ));
            cx.notify();
            return;
        }
        Choice::RefuseLaunch => {
            let reason = shell
                .inbox
                .replies
                .get(&id.to_string())
                .map(|input| {
                    let text = input.read(cx).value().trim().to_string();
                    input.update(cx, |input, cx| input.set_value("", window, cx));
                    text
                })
                .filter(|text| !text.is_empty());
            advance_past(shell, id);
            let project = decision.project.clone();
            let task = decision.task.clone();
            shell.call(
                window,
                cx,
                move |client| client.refuse_launch(&project, &task, reason),
                |_, _, _, _| {},
            );
            return;
        }
    };
    answer(shell, id, reply, None, window, cx);
}
/// Title, count and how the page works.
fn title_block(count: Div) -> Div {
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
                .child(count),
        )
        .child(muted(tr("ui.inbox.hint")))
}

/// From this width the evidence sits beside the decision; below, under it.
const EVIDENCE_BESIDE: f32 = 1600.;

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let focus = shell
        .inbox
        .focus
        .get_or_insert_with(|| cx.focus_handle())
        .clone();
    layout::claim_focus(shell, &focus, window, cx);

    let decisions = ordered(shell);
    let count = muted(trn("ui.inbox.count", decisions.len()));
    // The selection survives only while its decision waits.
    if let Some(selected) = &shell.inbox.selected
        && !decisions.iter().any(|d| &d.id == selected)
    {
        shell.inbox.selected = None;
    }
    let body = if decisions.is_empty() {
        empty_view(count, cx)
    } else {
        split_view(shell, &decisions, count, window, cx)
    };
    let mut root = div()
        .id("inbox")
        .size_full()
        .flex()
        .key_context("Inbox")
        .track_focus(&focus)
        .on_action(cx.listener(|this, _: &NextDecision, window, cx| on_key(this, "j", window, cx)))
        .on_action(
            cx.listener(|this, _: &PreviousDecision, window, cx| on_key(this, "k", window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &ApproveDecision, window, cx| on_key(this, "a", window, cx)),
        )
        .on_action(
            cx.listener(|this, _: &RejectDecision, window, cx| on_key(this, "r", window, cx)),
        );
    root = root
        .on_action(cx.listener(|this, _: &Choose1, window, cx| on_key(this, "1", window, cx)))
        .on_action(cx.listener(|this, _: &Choose2, window, cx| on_key(this, "2", window, cx)))
        .on_action(cx.listener(|this, _: &Choose3, window, cx| on_key(this, "3", window, cx)))
        .on_action(cx.listener(|this, _: &Choose4, window, cx| on_key(this, "4", window, cx)))
        .on_action(cx.listener(|this, _: &Choose5, window, cx| on_key(this, "5", window, cx)))
        .on_action(cx.listener(|this, _: &Choose6, window, cx| on_key(this, "6", window, cx)))
        .on_action(cx.listener(|this, _: &Choose7, window, cx| on_key(this, "7", window, cx)))
        .on_action(cx.listener(|this, _: &Choose8, window, cx| on_key(this, "8", window, cx)))
        .on_action(cx.listener(|this, _: &Choose9, window, cx| on_key(this, "9", window, cx)));
    root.child(body).into_any_element()
}

/// Nothing waits: one centered column with the empty state.
fn empty_view(count: Div, cx: &mut Context<Shell>) -> AnyElement {
    let width = |d: Div| d.w_full().max_w(px(960.)).flex_none();
    div()
        .id("inbox-list")
        .size_full()
        .overflow_y_scroll()
        .flex()
        .flex_col()
        .items_center()
        .gap_3()
        .p_6()
        .child(width(title_block(count)))
        .child(width(nothing_waits(cx)))
        .into_any_element()
}

/// At every width: the list on the left, the selected decision on the right, and its evidence
/// beside it (from 1600 px) or under it.
fn split_view(
    shell: &mut Shell,
    decisions: &[Decision],
    count: Div,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let selected = shell
        .inbox
        .selected
        .clone()
        .or_else(|| decisions.first().map(|d| d.id.clone()));
    // The split view always shows one decision: the keys act on it.
    shell.inbox.selected = selected.clone();
    let reveal = std::mem::take(&mut shell.inbox.reveal);
    let viewport = layout::viewport_width(window);
    let width = px(layout::clamp_width(viewport, 280., 22., 400.));
    let mut list = div()
        .id("inbox-list")
        .flex()
        .flex_col()
        .gap_1()
        .flex_none()
        .w(width)
        .h_full()
        .p_4()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll()
        .track_scroll(&shell.inbox.scroll)
        .child(div().pb_2().child(title_block(count)));
    let mut child_ix = 1;
    let mut group = None;
    for decision in decisions {
        let this_group = viewmodel::decision_group(decision);
        if group != Some(this_group) {
            group = Some(this_group);
            let size = decisions
                .iter()
                .filter(|d| viewmodel::decision_group(d) == this_group)
                .count();
            list = list.child(div().mt_2().child(section_label(format!(
                "{} · {}",
                tr(this_group.title_key()),
                size
            ))));
            child_ix += 1;
        }
        let is_selected = selected.as_ref() == Some(&decision.id);
        if is_selected && reveal {
            shell.inbox.scroll.scroll_to_item(child_ix);
        }
        list = list.child(list_row(decision, is_selected, cx));
        child_ix += 1;
    }
    let chosen = selected
        .and_then(|id| decisions.iter().find(|d| d.id == id))
        .cloned();
    let detail = chosen.as_ref().map(|d| {
        decision_card(
            shell,
            d,
            CardOptions {
                selected: false,
                links: true,
            },
            window,
            cx,
        )
    });
    let has_task = chosen.as_ref().is_some_and(|d| !d.task.as_str().is_empty());
    let beside = has_task && viewport >= EVIDENCE_BESIDE;
    let under = (has_task && !beside)
        .then(|| {
            chosen
                .as_ref()
                .map(|d| inbox_context::panel(shell, d, false, cx))
        })
        .flatten();
    let context = beside
        .then(|| {
            chosen
                .as_ref()
                .map(|d| inbox_context::panel(shell, d, true, cx))
        })
        .flatten();
    let detail_column = div()
        .id("inbox-detail")
        .min_w_0()
        .h_full()
        .overflow_y_scroll()
        .p_6()
        .flex()
        .flex_col()
        .gap_5()
        .children(detail.map(|d| d.max_w(px(960.))))
        .children(under);
    let detail_column = if beside {
        detail_column
            .flex_none()
            .w(px(layout::clamp_width(viewport, 520., 36., 880.)))
    } else {
        detail_column.flex_1()
    };
    div()
        .size_full()
        .flex()
        .child(list)
        .child(detail_column)
        .children(context)
        .into_any_element()
}
/// A decision of the split list: its kind, task, where and since when.
fn list_row(decision: &Decision, selected: bool, cx: &mut Context<Shell>) -> impl IntoElement {
    let kind = viewmodel::decision_kind(decision);
    let (bg, fg) = kind_colors(kind);
    let title = owner_title(decision).unwrap_or_else(|| tr(kind.label_key()).to_string());
    // A workstream decision sits under its parent: its origin says where it comes from.
    let meta = match viewmodel::decision_origin(decision) {
        Some(origin) => viewmodel::join_meta([tr(kind.label_key()).to_string(), origin]),
        None => viewmodel::join_meta([
            tr(kind.label_key()).to_string(),
            project_label(decision),
            decision.step.to_string(),
        ]),
    };
    let id = decision.id.clone();
    let row = div()
        .id(format!("inbox-row-{}", decision.id))
        .flex()
        .items_center()
        .gap_3()
        .px_2()
        .py_2()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .cursor_pointer()
        .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
        .on_click(cx.listener(move |this, _, _, cx| {
            this.inbox.selected = Some(id.clone());
            cx.notify();
        }))
        .child(icon_badge(kind_icon(kind), bg, fg))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .truncate()
                        .text_size(px(theme::TEXT_SECONDARY))
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                )
                .child(
                    div()
                        .truncate()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(meta),
                ),
        )
        .children(decision.overdue.then(|| {
            with_tooltip(
                div()
                    .id(format!("inbox-overdue-{}", decision.id))
                    .flex_none()
                    .text_color(c(theme::DANGER))
                    .child(icon(AppIcon::Overdue, ICON_SMALL)),
                tr("ui.inbox.overdue_tip"),
            )
        }))
        .child(
            div()
                .flex_none()
                .text_size(px(theme::TEXT_META))
                .text_color(c(theme::TEXT_SUBTLE))
                .child(viewmodel::format_age(decision.minutes_ago)),
        );
    if selected {
        row.bg(c(theme::SURFACE)).border_color(c(theme::BORDER))
    } else {
        row
    }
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
        DecisionKind::Launch => AppIcon::AddWorkstream,
        DecisionKind::Stuck => AppIcon::Stuck,
    }
}

/// The title a decision shows: its parent's on a workstream decision, else its task's.
fn owner_title(decision: &Decision) -> Option<String> {
    match decision.link.as_ref().filter(|l| l.parent.found) {
        Some(link) => Some(link.parent.label()),
        None => Some(decision.task_title.clone()).filter(|t| !t.is_empty()),
    }
}

fn kind_colors(kind: DecisionKind) -> (u32, u32) {
    match kind {
        DecisionKind::Permission => (theme::ACCENT, theme::TEXT),
        DecisionKind::Question => (theme::KIND_QUESTION_BG, theme::RUNNING_TEXT),
        DecisionKind::Plan | DecisionKind::Diff => (theme::KIND_REVIEW_BG, theme::LINK),
        DecisionKind::Failure => (theme::DANGER_BG, theme::DANGER),
        DecisionKind::Proposal => (theme::SUCCESS_BG, theme::SUCCESS_TEXT),
        DecisionKind::Launch => (theme::KIND_REVIEW_BG, theme::LINK),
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

/// How a decision card is shown.
#[derive(Debug, Clone, Copy)]
pub struct CardOptions {
    /// Outlined as the chosen one of a list.
    pub selected: bool,
    /// "Open the task" and "See the run" links in the head (not on the task screen itself).
    pub links: bool,
}

/// The card of one decision, with its answer buttons: the inbox detail and the task screen
/// share it. Every button gives its answer through [`run_choice`].
pub fn decision_card(
    shell: &mut Shell,
    decision: &Decision,
    options: CardOptions,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> Div {
    let kind = viewmodel::decision_kind(decision);
    let (bg, fg) = kind_colors(kind);
    // Digit keys work in the inbox only: elsewhere the buttons show no key.
    let numbered = shell.route == Route::Inbox;

    // Who, where, when: the agent, the project by name and the step, then the age. A
    // workstream decision says its origin ("Site web · agent dev") under its parent's title.
    let mut meta = Vec::new();
    if let Some(origin) = viewmodel::decision_origin(decision) {
        meta.push(origin);
        if !decision.task_title.is_empty() {
            meta.push(decision.task_title.clone());
        }
    } else {
        if let Some(agent) = agent_of(decision) {
            meta.push(trf("ui.inbox.by", &[("agent", agent)]).to_string());
        }
        meta.push(project_label(decision));
    }
    meta.push(decision.step.to_string());
    let meta: Vec<String> = meta.into_iter().filter(|m| !m.trim().is_empty()).collect();
    let title = match owner_title(decision) {
        Some(owner) => format!("{} · {}", tr(kind.label_key()), owner),
        None => tr(kind.label_key()).to_string(),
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
    // A stuck-task card has its own icon buttons (open, message the agent, dismiss).
    let stuck = matches!(decision.body, DecisionBody::StuckAlert { .. });
    let head = if options.links && !stuck && !decision.task.as_str().is_empty() {
        head.child(links(decision, cx))
    } else {
        head
    };
    // Why an `ask_parent` question reached the human (escalated, timeout, no supervisor).
    let escalation = viewmodel::escalation_text(decision).map(|why| {
        div()
            .flex()
            .items_start()
            .gap_1p5()
            .text_size(px(theme::TEXT_META))
            .text_color(c(theme::TEXT_STRONG_MUTED))
            .child(icon_colored(AppIcon::Info, ICON_SMALL, theme::TEXT_SUBTLE))
            .child(div().flex_1().min_w_0().child(why))
    });

    let body = match &decision.body {
        DecisionBody::Permission {
            agent,
            command,
            reason,
            tool,
            input,
        } => {
            let workdir = workdir_of(shell, decision);
            let facts = viewmodel::permission_facts(tool, input, workdir.as_deref());
            let mut tags = div().flex().flex_wrap().items_center().gap_1p5();
            for category in &facts.categories {
                tags = tags.child(tag(tr(category.label_key()), TagKind::Info));
            }
            if facts.outside {
                tags = tags.child(tag(tr("ui.permission.outside"), TagKind::Bad));
            }
            if facts.irreversible {
                tags = tags.child(tag(tr("ui.permission.irreversible"), TagKind::Bad));
            }
            let target = facts.target.clone().unwrap_or_else(|| command.clone());
            let mut body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_size(px(theme::TEXT_SECONDARY)).child(trf(
                    "ui.inbox.permission.wants",
                    &[("agent", agent.clone())],
                )))
                .child(mono_block(target))
                .child(tags);
            if let Some(dir) = &facts.workdir {
                body = body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .text_size(px(theme::TEXT_META))
                        .text_color(c(theme::TEXT_SUBTLE))
                        .child(icon_colored(
                            AppIcon::Worktree,
                            ICON_SMALL,
                            theme::TEXT_SUBTLE,
                        ))
                        .child(tr("ui.permission.workdir"))
                        .child(div().min_w_0().truncate().font_family(theme::MONO).child(
                            viewmodel::display_path(dir, viewmodel::user_home().as_deref()),
                        )),
                );
            }
            body.child(muted(if reason.is_empty() {
                tr("ui.inbox.permission.no_reason").to_string()
            } else {
                trf("ui.inbox.permission.why", &[("reason", reason.clone())]).to_string()
            }))
            .child(choice_row(decision, &facts.rules, numbered, cx))
            .child(rule_line(&facts.rules))
        }
        DecisionBody::Question { text, .. } => {
            let input = shell.inbox.reply_input(&decision.id, window, cx);
            let reply_id = decision.id.clone();
            let reply_input = input.clone();
            let key = decision.id.to_string();
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(escalation)
                .child(div().child(text.clone()))
                .child(choice_row(decision, &[], numbered, cx))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&input)))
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
                                    reply_input
                                        .update(cx, |input, cx| input.set_value("", window, cx));
                                    answer(this, &reply_id, Answer::Reply(text), None, window, cx);
                                },
                            )),
                        ),
                )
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
                .child(choice_row(decision, &[], numbered, cx))
        }
        DecisionBody::DiffReview { summary, files } => div()
            .flex()
            .flex_col()
            .gap_2()
            .child(div().child(summary.clone()))
            .child(muted(trn("ui.inbox.diff.files", files)))
            .child(choice_row(decision, &[], numbered, cx)),
        DecisionBody::StepFailure { agent, error } => {
            // No empty line above the error when the agent is unknown.
            let who = agent
                .clone()
                .filter(|a| !a.is_empty())
                .map(|a| muted(trf("ui.inbox.failure.agent", &[("agent", a)])));
            let input = shell.inbox.fix_input(&decision.id, window, cx);
            div()
                .flex()
                .flex_col()
                .gap_2()
                .children(who)
                .child(mono_block(error.clone()))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(section_label(tr("ui.inbox.failure.message")))
                        .child(Input::new(&input)),
                )
                .child(choice_row(decision, &[], numbered, cx))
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
            numbered,
            cx,
        ),
        DecisionBody::LaunchApproval {
            title,
            orchestration,
            feedback,
        } => {
            let input = shell.inbox.launch_reason_input(&decision.id, window, cx);
            let mut body = div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().font_weight(FontWeight::MEDIUM).child(title.clone()));
            if let Some(orch) = orchestration.as_ref().filter(|o| !o.is_empty()) {
                body = body.child(muted(trf(
                    "ui.inbox.launch.orchestration",
                    &[("orchestration", orch.clone())],
                )));
            }
            if let Some(note) = feedback.as_ref().filter(|f| !f.trim().is_empty()) {
                body = body
                    .child(section_label(tr("ui.inbox.launch.feedback")))
                    .child(div().child(note.clone()));
            }
            body.child(choice_row(decision, &[], numbered, cx))
                .child(div().flex().flex_col().gap_1().child(Input::new(&input)))
        }
        DecisionBody::StuckAlert {
            rule,
            agent,
            details,
        } => stuck_body(decision, *rule, agent.as_deref(), details, numbered, cx),
    };

    let card = card().gap_3().p_4().child(head).child(body);
    if options.selected {
        card.border_color(c(theme::TEXT_SUBTLE))
    } else {
        card
    }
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

/// A stuck task: why in one sentence, then compact actions. Opening the execution and messaging
/// the agent are the same destinations as elsewhere in the app; nothing here cancels the run.
fn stuck_body(
    decision: &Decision,
    rule: StallRule,
    agent: Option<&str>,
    details: &StallDetails,
    numbered: bool,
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
        body = body.child(mono_block(error.clone()));
    }
    let task = decision.task.clone();
    let open = icon_button(
        format!("stuck-open-{key}"),
        AppIcon::OpenTask,
        tr("ui.stall.open"),
        IconBtnKind::Ghost,
    )
    .on_click(cx.listener(move |this, _, window, cx| {
        this.open_task(&task, window, cx);
        this.cockpit.tab = Tab::Activity;
    }));
    let mut actions = div().flex().items_center().gap_0p5().child(open);
    if let Some(agent) = agent.filter(|a| !a.is_empty()) {
        let (task, agent_name) = (decision.task.clone(), agent.to_owned());
        actions = actions.child(
            icon_button(
                format!("stuck-chat-{key}"),
                AppIcon::Chat,
                trf("ui.stall.message", &[("agent", agent.to_owned())]),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&task, window, cx);
                this.cockpit.open_chat(&agent_name, &mut this.store);
            })),
        );
    }
    let digit = viewmodel::choice_digit(0).filter(|_| numbered);
    let mut lines = vec![tr("ui.stall.dismiss")];
    lines.extend(choice_tips(decision, Choice::DismissAlert, &[], digit));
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

/// The folder the agent of a decision works in: the first working folder of its run, when the
/// client cache has it.
fn workdir_of(shell: &mut Shell, decision: &Decision) -> Option<String> {
    if decision.task.as_str().is_empty() {
        return None;
    }
    let result = shell.store.client.execution(&decision.task);
    shell
        .store
        .keep(result)
        .flatten()
        .filter(|exec| exec.id == decision.execution)
        .and_then(|exec| exec.workdirs.first().cloned())
}

/// "“Always” saves: run_commands: ["npm test"]": the exact rule the two "Always" buttons write.
fn rule_line(rules: &[String]) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_1p5()
        .text_size(px(theme::TEXT_META))
        .text_color(c(theme::TEXT_SUBTLE))
        .child(tr("ui.permission.always_saves"))
        .child(
            div()
                .font_family(theme::MONO)
                .text_color(c(theme::TEXT_STRONG_MUTED))
                .child(rules.join(", ")),
        )
}

/// The label of an answer button.
fn choice_label(decision: &Decision, choice: Choice) -> SharedString {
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
        Choice::OpenReview => tr("ui.inbox.diff.open"),
        Choice::FixIt => tr("ui.inbox.failure.fix"),
        Choice::Retry => tr("ui.inbox.failure.retry"),
        Choice::Skip => tr("ui.inbox.failure.skip"),
        Choice::Abort => tr("ui.inbox.failure.abort"),
        Choice::AcceptProposal => tr("ui.inbox.proposal.accept"),
        Choice::EditProposal => tr("ui.inbox.proposal.edit"),
        Choice::DismissProposal => tr("ui.inbox.proposal.dismiss"),
        Choice::Launch => tr("ui.inbox.launch.go"),
        Choice::RefuseLaunch => tr("ui.inbox.launch.refuse"),
        Choice::DismissAlert => tr("ui.stall.dismiss"),
    }
}

/// What an answer does, then its keys, for its tooltip.
fn choice_tips(
    decision: &Decision,
    choice: Choice,
    rules: &[String],
    digit: Option<usize>,
) -> Vec<SharedString> {
    let agent = agent_of(decision).unwrap_or_default();
    let rule = || {
        trf(
            "ui.permission.always_saves_tip",
            &[("rule", rules.join(", "))],
        )
    };
    let (mut tips, letter) = match choice {
        Choice::AllowOnce => (vec![tr("ui.inbox.tip.allow")], Some("A")),
        Choice::AllowProject => (
            vec![
                trf(
                    "ui.inbox.permission.always_project_note",
                    &[("project", project_label(decision))],
                ),
                rule(),
            ],
            None,
        ),
        Choice::AllowAgent => (
            vec![
                trf("ui.inbox.permission.always_agent_note", &[("agent", agent)]),
                rule(),
            ],
            None,
        ),
        Choice::Deny => (vec![tr("ui.inbox.tip.deny")], Some("R")),
        Choice::ApprovePlan => (vec![tr("ui.inbox.tip.plan_approve")], Some("A")),
        Choice::PlanChanges => (vec![tr("ui.inbox.tip.plan_changes")], Some("R")),
        Choice::OpenReview => (vec![tr("ui.inbox.tip.review")], None),
        Choice::FixIt => (vec![tr("ui.inbox.tip.fix")], None),
        Choice::Retry => (vec![tr("ui.inbox.tip.retry")], None),
        Choice::Skip => (vec![tr("ui.inbox.tip.skip")], None),
        Choice::Abort => (vec![tr("ui.inbox.tip.abort")], None),
        Choice::AcceptProposal => (
            vec![trf(
                "ui.inbox.tip.accept",
                &[("project", project_label(decision))],
            )],
            None,
        ),
        Choice::DismissProposal => (vec![tr("ui.inbox.tip.dismiss")], None),
        Choice::Launch => (vec![tr("ui.inbox.tip.launch")], None),
        Choice::RefuseLaunch => (vec![tr("ui.inbox.tip.refuse_launch")], None),
        Choice::DismissAlert => (vec![tr("ui.stall.dismiss_tip")], None),
        Choice::Option(_) | Choice::PauseTask | Choice::EditProposal => (vec![], None),
    };
    let keys: Vec<String> = digit
        .map(|d| d.to_string())
        .into_iter()
        .chain(letter.map(str::to_owned))
        .collect();
    if !keys.is_empty() {
        tips.push(shortcut_tip(&keys.join(" / ")));
    }
    tips
}

/// The answer buttons of a decision, in the order of [`viewmodel::decision_choices`], each with
/// its digit key in the inbox.
fn choice_row(
    decision: &Decision,
    rules: &[String],
    numbered: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
    let mut row = div().flex().flex_wrap().gap_2();
    for (ix, choice) in viewmodel::decision_choices(&decision.body)
        .into_iter()
        .enumerate()
    {
        let digit = viewmodel::choice_digit(ix).filter(|_| numbered);
        let btn = button_with_key(
            format!("choice-{key}-{ix}"),
            choice_label(decision, choice),
            viewmodel::choice_style(choice),
            digit.map(|d| d.to_string()),
        );
        let tips = choice_tips(decision, choice, rules, digit);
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
    row
}

/// "Key A": the keyboard shortcut of a button, in its tooltip.
fn shortcut_tip(key: &str) -> SharedString {
    trf("ui.inbox.shortcut", &[("key", key.to_owned())])
}
/// "Open the task" and "See the execution": where the decision comes from, as icon buttons.
fn links(decision: &Decision, cx: &mut Context<Shell>) -> Div {
    let key = decision.id.to_string();
    let task = decision.task.clone();
    let execution_task = decision.task.clone();
    let row = div().flex().flex_none().gap_0p5();
    // A launch waiting for approval has no run yet: only its task.
    if decision.execution.as_str().is_empty() {
        return row.child(
            icon_button(
                format!("open-task-{key}"),
                AppIcon::OpenTask,
                tr("ui.inbox.link.task"),
                IconBtnKind::Ghost,
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                this.open_task(&task, window, cx);
            })),
        );
    }
    row.child(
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
    numbered: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let key = decision.id.to_string();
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
    // What accepting does, in the tooltip of "Accept" and "Create the task".
    let accept_tip = trf(
        "ui.inbox.tip.accept",
        &[("project", project_label(decision))],
    );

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
        return form.child(
            div()
                .flex()
                .gap_2()
                .child(
                    with_tooltip(
                        button(
                            format!("proposal-create-{key}"),
                            tr("ui.inbox.proposal.create"),
                            BtnKind::Primary,
                        ),
                        accept_tip,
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
    body.child(choice_row(decision, &[], numbered, cx))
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
            link: None,
            overdue: false,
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
