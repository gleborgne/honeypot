//! Human review (Relecture.dc.html): the agents' summary above the diff, the reviewer's verdict
//! and criteria, then approve, request changes, or reject and roll back.
//!
//! Nothing is invented: without a verdict from a reviewer agent the screen says so instead of
//! showing counters.
//!
//! The comments on the changes and the message are kept until they are sent, also when the human
//! goes to another screen and comes back.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ExecutionId, StepId, TaskId};

use crate::app::{CloseDialog, Route, Shell};
use crate::dictation;
use crate::screens::agent_review;
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layout;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::hand_edits::LastLook;
use honeypot_view::previous_comments::{PreviousComment, previous_comments};
use honeypot_view::review_comments::ReviewComments;
use honeypot_view::review_places::Changes;
use honeypot_view::viewmodel;

mod action_bar;
mod answers;
mod comments;
mod diff_view;
mod file_bar;
mod guided;
pub(super) mod hand_edits;
mod previous;
mod remark_place;
mod selection;
mod verdict_and_files;
mod worktrees;

use action_bar::action_bar;
use answers::{ApproveReview, RequestChanges};
pub use answers::{ask_changes, back_to_work, open_in};
use answers::{on_key, pending_request};
use comments::{CommentState, comment_list};
use diff_view::DiffView;
use guided::GuidedState;
pub use guided::{choose, follow as follow_guided, open_line};
use previous::previous_list;
use remark_place::RemarkPlace;
pub use remark_place::open_remark;
pub use selection::selected_place;
use verdict_and_files::verdict_banner;

/// The keys of the review, and those of its changes.
pub fn key_bindings() -> Vec<KeyBinding> {
    let mut keys = answers::key_bindings();
    keys.extend(selection::key_bindings());
    keys.extend(guided::key_bindings());
    keys.extend(file_bar::key_bindings());
    keys
}

/// The step that asks for the review. Its next review starts without the comments of this one.
type Round = (ExecutionId, StepId);

/// What the human wrote on a review and did not send yet.
#[derive(Default)]
struct Draft {
    round: Option<Round>,
    comments: ReviewComments,
    message: String,
}

pub struct ReviewState {
    /// The task of the review on screen, known before the review itself.
    task: Option<TaskId>,
    round: Option<Round>,
    /// The screen the human came from: "Go back" returns to it.
    pub from: Option<Route>,
    /// The other reviews left with something written.
    drafts: HashMap<TaskId, Draft>,
    comments: CommentState,
    review: Option<Rc<ReviewView>>,
    changes: DiffView,
    /// What the human said last time, and what became of it.
    previous: Vec<PreviousComment>,
    /// The code the human saw: it goes with the answer.
    look: LastLook,
    /// The answer held back until the human saw what changed since.
    fresh: Option<Answer>,
    /// The files changed by hand are listed above the answers.
    edits_shown: bool,
    comment: Entity<TextareaState>,
    /// The review one request at a time.
    guided: GuidedState,
    /// The place of a remark of the reviewer, to show.
    remark: RemarkPlace,
    /// "Reject and roll back" waits for a second click.
    pub confirm_rollback: bool,
    /// The A key met a blocker: the action bar explains it and waits for "Approve anyway".
    pub confirm_override: bool,
    /// Why "Request changes" did not go through.
    pub(in crate::screens) message_error: Option<String>,
    /// "Ask for changes" opened the message field in the action bar.
    pub asking_changes: bool,
    /// Keyboard focus of the screen (A / R answer the review).
    pub focus: FocusHandle,
}

impl ReviewState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            task: None,
            round: None,
            from: None,
            drafts: HashMap::new(),
            comments: CommentState::new(window, cx),
            review: None,
            changes: DiffView::new(cx),
            previous: vec![],
            look: LastLook::default(),
            fresh: None,
            edits_shown: true,
            comment: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(tr("ui.review.comment_placeholder"))
            }),
            guided: GuidedState::new(window, cx),
            remark: RemarkPlace::default(),
            confirm_rollback: false,
            confirm_override: false,
            message_error: None,
            asking_changes: false,
            focus: cx.focus_handle(),
        }
    }

    pub fn load(
        &mut self,
        task: &TaskId,
        store: &mut Store,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.confirm_rollback = false;
        self.confirm_override = false;
        self.message_error = None;
        self.asking_changes = false;
        self.look = LastLook::default();
        self.fresh = None;
        self.remark = RemarkPlace::default();
        self.put_away(cx);
        let draft = self.drafts.remove(task).unwrap_or_default();
        self.task = Some(task.clone());
        self.round.clone_from(&draft.round);
        self.comments.list = draft.comments;
        self.reload(task, store, cx);
        self.changes.show(false);
        self.place_notes();
        // A message written for an earlier review says nothing about this one.
        let message = if draft.round == self.round {
            draft.message
        } else {
            String::new()
        };
        self.comment
            .update(cx, |input, cx| input.set_value(message, window, cx));
        self.restore_guided(task, window, cx);
    }

    /// Sets aside what is written on the review on screen.
    fn put_away(&mut self, cx: &App) {
        self.keep_comment(cx);
        let guided = self.is_guided();
        self.leave_guided(cx);
        let Some(task) = self.task.take() else {
            return;
        };
        if guided {
            // Kept with the rest of that review.
            self.comments.clear();
            self.round = None;
            return;
        }
        let draft = Draft {
            round: self.round.take(),
            comments: std::mem::take(&mut self.comments.list),
            message: self.comment.read(cx).value().to_string(),
        };
        if !draft.comments.is_empty() || !draft.message.trim().is_empty() {
            self.drafts.insert(task, draft);
        }
    }

    /// What goes with an answer to the review of `task`, beside the answer.
    pub(super) fn words(&self, task: &TaskId, cx: &App) -> ReviewWords {
        let none = Draft::default();
        let here = self.task.as_ref() == Some(task);
        let (comments, message) = if let Some((list, message)) = self.guided_words(task, cx) {
            (list, message)
        } else if here {
            let message = self.comment.read(cx).value().to_string();
            (&self.comments.list, message)
        } else {
            let draft = self.drafts.get(task).unwrap_or(&none);
            (&draft.comments, draft.message.clone())
        };
        let message = message.trim().to_owned();
        ReviewWords {
            seen: self.look.revision().filter(|_| here),
            message: (!message.is_empty()).then_some(message),
            comments: comments.notes(),
        }
    }

    pub(super) fn forget(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
        self.drafts.remove(task);
        self.forget_guided(task, window, cx);
        if self.task.as_ref() == Some(task) {
            self.comments.clear();
            self.place_notes();
            self.comment
                .update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// The same state for another language: the fields are new, what is written stays.
    pub fn rebuilt(&mut self, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        self.put_away(cx);
        Self {
            drafts: std::mem::take(&mut self.drafts),
            from: self.from.take(),
            guided: self.guided.rebuilt(window, cx),
            ..Self::new(window, cx)
        }
    }

    /// The review on screen is the one of this task.
    pub fn is_of(&self, task: &TaskId) -> bool {
        self.task.as_ref() == Some(task)
    }

    /// Reads the review again (service events); the comment being typed stays.
    pub fn reload(&mut self, task: &TaskId, store: &mut Store, cx: &App) {
        let result = store.at(task).client.review(task);
        let review = store.keep(result);
        self.show(review, cx);
    }

    /// Puts a review that was just read on the screen.
    fn show(&mut self, review: Option<ReviewView>, cx: &App) {
        if self.review.as_deref() == review.as_ref() {
            return;
        }
        if let Some(review) = &review {
            let round = Some((review.execution.clone(), review.step.clone()));
            if self.round.is_some() && self.round != round {
                self.comments.clear();
                self.look = LastLook::default();
            }
            self.round = round;
            self.look.keep(&review.code);
            // The code is back to what the human saw.
            if !self.look.is_old(&review.code) {
                self.fresh = None;
            }
        }
        if self.guided.shows_run() {
            self.changes.set(review.as_ref());
        } else {
            self.guided.code_moved();
        }
        self.previous = review.as_ref().map(|r| self.follow(r)).unwrap_or_default();
        self.review = review.map(Rc::new);
        self.keep_lost_comment(cx);
        self.place_notes();
    }

    /// What became of the comments of the last review.
    fn follow(&self, review: &ReviewView) -> Vec<PreviousComment> {
        let Some(last) = &review.code.last_review else {
            return Vec::new();
        };
        let since = Changes::since(last.diff.clone(), &last.repos);
        let all = Changes::all(review.diff.clone());
        let mut previous = previous_comments(last, &all, &since);
        if !last.repos.iter().any(|r| r.base == ReviewBase::LastReview) {
            // These changes are not offered: no comment is shown in them.
            previous.iter_mut().for_each(|c| c.in_since = None);
        }
        previous
    }

    /// The keyboard focus of the changes.
    pub fn changes_focus(&self) -> &FocusHandle {
        &self.changes.focus
    }

    /// The human sees the code as it is now.
    fn look_again(&mut self) {
        if let Some(review) = &self.review {
            self.look.take(&review.code);
        }
        self.fresh = None;
    }
}

/// Returns to the screen the human came from, the task when there is none. What is written stays.
fn go_back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    match (shell.review.from.take(), shell.review.task.clone()) {
        (Some(route), _) => shell.go(route, window, cx),
        (None, Some(task)) => shell.open_task(&task, window, cx),
        (None, None) => shell.go(Route::Board, window, cx),
    }
}

fn heading(text: impl Into<SharedString>) -> Div {
    div()
        .font_family(theme::display())
        .text_size(theme::text_title())
        .font_weight(FontWeight::SEMIBOLD)
        .child(text.into())
}

fn review_head(
    shell: &Shell,
    title: &str,
    subtitle: impl Into<SharedString>,
    cx: &mut Context<Shell>,
) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_3()
        .px_5()
        .py_3()
        .bg(c(theme::HONEY))
        .text_color(c(theme::ON_ACCENT))
        .child(card_square(back_button(shell, cx, SquareKind::Head)))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(with_tooltip(
                    heading(title.to_owned())
                        .text_size(theme::text_headline())
                        .line_height(relative(1.3))
                        .id("review-title")
                        .line_clamp(2),
                    title.to_owned().into(),
                ))
                .child(
                    div()
                        .text_size(theme::text_secondary())
                        .text_color(c(theme::ON_ACCENT_MUTED))
                        .child(subtitle.into()),
                ),
        )
}

fn back_button(shell: &Shell, cx: &mut Context<Shell>, kind: SquareKind) -> Stateful<Div> {
    let label = match shell.review.from {
        Some(Route::Decisions) => "ui.queue.back",
        _ => "ui.review.back",
    };
    square_button("review-back", AppIcon::Back, vec![tr(label)], kind)
        .on_click(cx.listener(|this, _, window, cx| go_back(this, window, cx)))
}

/// The widths of what is at the left, and of the code.
fn columns(window: &Window) -> (f32, f32) {
    let all = layout::viewport_width(window);
    let left = layout::clamp_width(all, 380., 34., 560.);
    (left, all - left)
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    crate::focus::claim_focus(shell, &shell.review.focus, window, cx);
    let (left, room) = columns(window);
    shell.review.changes.set_room(room);
    remark_place::follow(shell, window, cx);
    let Some(review) = shell.review.review.clone() else {
        return div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .p_5()
                    .child(back_button(shell, cx, SquareKind::Outline)),
            )
            .child(empty_state_icon(AppIcon::Diff, tr("ui.review.none")))
            .into_any_element();
    };
    if shell.review.is_guided()
        && let Some(guided) = guided::render(shell, window, cx)
    {
        return root(shell, cx).child(guided).into_any_element();
    }
    if shell.review.guided.is_waiting(&review.task) {
        let waiting = guided::waiting(shell, &review.title, cx);
        return root(shell, cx).child(waiting).into_any_element();
    }
    let can_answer = pending_request(shell, &review.task).is_some();
    let split = shell.review.changes.is_split();

    let summary = markdown("review-summary", review.summary_md.clone()).selectable(true);

    let mut criteria = div().flex().flex_col().gap_2();
    for (n, item) in (1..).zip(&review.criteria) {
        let mut text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(theme::text_secondary())
                    .child(item.text.clone()),
            )
            .child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(viewmodel::proof_text(&item.proof)),
            );
        if let Some(comment) = item.comment.as_ref().filter(|s| !s.is_empty()) {
            text = text.child(
                div()
                    .text_size(theme::text_meta())
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(comment.clone()),
            );
        }
        let not_met = matches!(item.proof, Proof::NotMet(_));
        let (mark, color) = if item.checked {
            (AppIcon::CircleCheck, theme::SUCCESS)
        } else if not_met {
            (AppIcon::CircleX, theme::DANGER)
        } else {
            (AppIcon::CircleTodo, theme::TEXT_SUBTLE)
        };
        criteria = criteria.child(
            remark_place::marked(shell, n, div(), cx)
                .flex()
                .gap_2()
                .child(div().pt(px(2.)).child(icon_colored(mark, ICON, color)))
                .child(text),
        );
    }

    let mut content = div()
        .id("review-left")
        .flex()
        .flex_col()
        .gap_4()
        .flex_1()
        .min_h_0()
        .p_5()
        .overflow_y_scroll()
        .track_scroll(&shell.review.guided.scroll)
        .child(reviewer(shell, &review, cx))
        .child(heading(tr("ui.review.summary_by")))
        .child(card().p_4().child(summary));
    if !review.criteria.is_empty() {
        content = content
            .child(heading(tr("ui.review.criteria")))
            .child(criteria);
    }
    if !review.worktrees.is_empty() {
        content = content
            .child(heading(tr("ui.review.worktree")))
            .child(worktrees::cards(shell, &review, cx));
    }
    if let Some(t) = shell.store.board_task(&review.task) {
        content = content.children(crate::screens::points::entry(t, cx));
    }
    content = content.children(comment_list(&shell.review, can_answer, split, cx));
    content = content.children(previous_list(&shell.review, split, cx));
    // While asking for changes the message field sits in the action bar instead.
    if can_answer && !shell.review.asking_changes {
        content = content
            .child(heading(tr("ui.review.message")))
            .child(dictation::beside(
                &shell.review.comment,
                Textarea::new(&shell.review.comment),
                cx,
            ));
    }
    let left = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(left))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(review_head(
            shell,
            &review.title,
            trf(
                "ui.review.step",
                &[
                    ("project", review.project.to_string()),
                    ("n", (review.step_index + 1).to_string()),
                    ("total", review.steps_total.to_string()),
                ],
            ),
            cx,
        ))
        .child(content)
        .child(action_bar(shell, &review, can_answer, window, cx));

    let right = diff_view::pane(shell, &review, room, cx);
    root(shell, cx).child(left).child(right).into_any_element()
}

/// What the agent that reviewed says: its remarks when the review was asked for on the task, else
/// the verdict of the step of the recipe.
fn reviewer(shell: &Shell, review: &ReviewView, cx: &mut Context<Shell>) -> Div {
    match agent_review::review_card(shell, &review.task, cx) {
        Some(said) => said,
        None => verdict_banner(review.verdict.as_ref()),
    }
}

/// The screen, with its keys.
fn root(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let root = div()
        .id("review")
        .size_full()
        .flex()
        .key_context("Review")
        .track_focus(&shell.review.focus)
        .on_action(cx.listener(|this, _: &CloseDialog, window, cx| {
            // A menu over the review closes first; the guided review is left when nothing is open.
            let closed = this.open_menu.is_none()
                && (comments::cancel(this, window, cx) || guided::close(this, window, cx));
            if closed {
                return;
            }
            if !this.review.is_guided() {
                cx.propagate();
            } else if this.close_top_dialog(cx) {
                cx.notify();
            } else {
                go_back(this, window, cx);
            }
        }))
        .on_action(cx.listener(|this, _: &selection::ToChanges, window, cx| {
            selection::to_changes(this, window, cx)
        }))
        .on_action(cx.listener(|this, _: &ApproveReview, window, cx| {
            on_key(this, Answer::Approve, window, cx)
        }))
        .on_action(cx.listener(|this, _: &RequestChanges, window, cx| {
            on_key(this, Answer::RequestChanges, window, cx)
        }));
    file_bar::on_keys(guided::on_keys(root, cx), cx)
}
