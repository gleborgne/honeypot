//! Human review (Relecture.dc.html): the agents' summary above the diff, the reviewer's verdict
//! and criteria, then approve, request changes, or reject and roll back.
//!
//! Nothing is invented: without a verdict from a reviewer agent the screen says so instead of
//! showing counters.
//!
//! The comments on the changes and the message are kept until they are sent, also when the human
//! goes to another screen and comes back.

use std::collections::HashMap;

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{ExecutionId, StepId, TaskId};

use crate::app::{CloseDialog, Route, Shell};
use crate::code_colors::CodeColors;
use crate::prefs;
use crate::screens::diff_split::{self, SplitRow};
use crate::screens::side_edge;
use crate::store::Store;
use honeypot_client::*;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_ui::layout;
use honeypot_ui::markdown::markdown;
use honeypot_ui::theme::{self, c};
use honeypot_view::review_comments::ReviewComments;
use honeypot_view::thread::{Side, fit_files};
use honeypot_view::viewmodel;

mod action_bar;
mod answers;
mod comments;
mod verdict_and_files;

use action_bar::action_bar;
use answers::{ApproveReview, RequestChanges};
pub use answers::{ask_changes, key_bindings, open_in};
use answers::{on_key, pending_request};
use comments::{CommentState, comment_list, diff_row};
use verdict_and_files::{file_list, layout_toggle, verdict_banner};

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
    review: Option<ReviewView>,
    diff_lines: Vec<DiffLine>,
    /// The colours of `diff_lines`, also for the side by side view.
    diff_colors: CodeColors,
    diff_scroll: ListState,
    /// The same diff, side by side (wide windows).
    split_rows: Vec<SplitRow>,
    split_scroll: ListState,
    /// First line of each file in `diff_lines`, then in `split_rows` (file list jumps).
    unified_starts: Vec<usize>,
    split_starts: Vec<usize>,
    /// The user chose the unified view on a wide window (side by side is the default there).
    /// Kept while the app runs, not across restarts.
    pub prefer_unified: bool,
    comment: Entity<TextareaState>,
    /// "Reject and roll back" waits for a second click.
    pub confirm_rollback: bool,
    /// The A key met a blocker: the action bar explains it and waits for "Approve anyway".
    pub confirm_override: bool,
    /// Why "Request changes" did not go through.
    message_error: Option<String>,
    /// "Ask for changes" opened the message field in the action bar.
    pub asking_changes: bool,
    /// Keyboard focus of the screen (A / R answer the review).
    pub focus: FocusHandle,
}

impl ReviewState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        // Rows with a comment are taller than the others.
        let rows = || ListState::new(0, ListAlignment::Top, px(200.));
        Self {
            task: None,
            round: None,
            from: None,
            drafts: HashMap::new(),
            comments: CommentState::new(window, cx),
            review: None,
            diff_lines: vec![],
            diff_colors: CodeColors::default(),
            diff_scroll: rows(),
            split_rows: vec![],
            split_scroll: rows(),
            unified_starts: vec![],
            split_starts: vec![],
            prefer_unified: false,
            comment: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(tr("ui.review.comment_placeholder"))
            }),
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
        self.put_away(cx);
        let draft = self.drafts.remove(task).unwrap_or_default();
        self.task = Some(task.clone());
        self.round.clone_from(&draft.round);
        self.comments.list = draft.comments;
        self.reload(task, store);
        self.measure_again();
        // A message written for an earlier review says nothing about this one.
        let message = if draft.round == self.round {
            draft.message
        } else {
            String::new()
        };
        self.comment
            .update(cx, |input, cx| input.set_value(message, window, cx));
    }

    /// Sets aside what is written on the review on screen.
    fn put_away(&mut self, cx: &App) {
        self.keep_comment(cx);
        let Some(task) = self.task.take() else {
            return;
        };
        let draft = Draft {
            round: self.round.take(),
            comments: std::mem::take(&mut self.comments.list),
            message: self.comment.read(cx).value().to_string(),
        };
        if !draft.comments.is_empty() || !draft.message.trim().is_empty() {
            self.drafts.insert(task, draft);
        }
    }

    /// Message and line comments included in a batch preview.
    pub(super) fn feedback(&mut self, task: &TaskId, cx: &App) -> String {
        if self.task.as_ref() == Some(task) {
            self.keep_comment(cx);
            self.comments.list.message(&self.comment.read(cx).value())
        } else {
            self.drafts
                .get(task)
                .map(|d| d.comments.message(&d.message))
                .unwrap_or_default()
        }
    }

    pub(super) fn forget(&mut self, task: &TaskId, window: &mut Window, cx: &mut Context<Shell>) {
        self.drafts.remove(task);
        if self.task.as_ref() == Some(task) {
            self.comments.clear();
            self.measure_again();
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
            ..Self::new(window, cx)
        }
    }

    /// Scrolls the changes to a row of the view on screen.
    fn show_row(&self, row: usize, split: bool) {
        let rows = if split {
            &self.split_scroll
        } else {
            &self.diff_scroll
        };
        rows.scroll_to(ListOffset {
            item_ix: row,
            offset_in_item: px(0.),
        });
    }

    /// Reads the review again (service events); the comment being typed stays.
    pub fn reload(&mut self, task: &TaskId, store: &mut Store) {
        let result = store.client.review(task);
        let review = store.keep(result);
        if let Some(review) = &review {
            let round = Some((review.execution.clone(), review.step.clone()));
            if self.round.is_some() && self.round != round {
                self.comments.clear();
            }
            self.round = round;
        }
        let diff = review.as_ref().map(|r| &r.diff);
        if diff != self.review.as_ref().map(|r| &r.diff) {
            self.diff_lines = diff.map(viewmodel::flatten_diff).unwrap_or_default();
            self.diff_colors = diff.map(CodeColors::of_diff).unwrap_or_default();
            self.unified_starts = diff.map(diff_split::unified_starts).unwrap_or_default();
            (self.split_rows, self.split_starts) =
                diff.map(diff_split::split_rows).unwrap_or_default();
            let row = px(theme::ROW_HEIGHT);
            self.diff_scroll
                .reset_with_uniform_height(self.diff_lines.len(), row);
            self.split_scroll
                .reset_with_uniform_height(self.split_rows.len(), row);
        }
        self.review = review;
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

fn back_button(shell: &Shell, cx: &mut Context<Shell>) -> Stateful<Div> {
    let label = match shell.review.from {
        Some(Route::Decisions) => "ui.queue.back",
        _ => "ui.review.back",
    };
    square_button(
        "review-back",
        AppIcon::Back,
        vec![tr(label)],
        SquareKind::Outline,
    )
    .on_click(cx.listener(|this, _, window, cx| go_back(this, window, cx)))
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    crate::focus::claim_focus(shell, &shell.review.focus, window, cx);
    let Some(review) = shell.review.review.clone() else {
        return div()
            .size_full()
            .flex()
            .flex_col()
            .child(div().flex().p_5().child(back_button(shell, cx)))
            .child(empty_state_icon(AppIcon::Diff, tr("ui.review.none")))
            .into_any_element();
    };
    let can_answer = pending_request(shell, &review.task).is_some();
    // Side by side only where both halves keep a readable width.
    let wide = layout::Breakpoint::of(window) == layout::Breakpoint::Wide;
    let split = wide && !shell.review.prefer_unified;

    let summary = markdown("review-summary", review.summary_md.clone()).selectable(true);

    let mut criteria = div().flex().flex_col().gap_2();
    for item in &review.criteria {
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
            div()
                .flex()
                .gap_2()
                .child(div().pt(px(2.)).child(icon_colored(mark, ICON, color)))
                .child(text),
        );
    }

    // Where the agents worked: open it in the IDE or a terminal.
    let mut worktrees = div().flex().flex_col().gap_2();
    for (ix, tree) in review.worktrees.iter().enumerate() {
        let (ide_path, term_path) = (tree.path.clone(), tree.path.clone());
        let name = match &tree.branch {
            Some(branch) => format!("{} · {}", tree.repo, branch),
            None => tree.repo.clone(),
        };
        // Name and path on the left, "open in the IDE" and "open a terminal" on the right.
        worktrees = worktrees.child(
            card().p_3().child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(icon_colored(AppIcon::Worktree, ICON, theme::TEXT_SUBTLE))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(div().font_weight(FontWeight::MEDIUM).child(name))
                            .child(with_tooltip(
                                div()
                                    .id(("review-worktree-path", ix))
                                    .text_size(theme::text_meta())
                                    .text_color(c(theme::TEXT_SUBTLE))
                                    .font_family(theme::mono())
                                    .truncate()
                                    .child(tree.path.clone()),
                                tree.path.clone().into(),
                            )),
                    )
                    .child(
                        icon_button(
                            format!("review-ide-{ix}"),
                            AppIcon::Ide,
                            tr("ui.review.open_ide"),
                            IconBtnKind::Ghost,
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| open_in(this, &ide_path, false, cx)),
                        ),
                    )
                    .child(
                        icon_button(
                            format!("review-terminal-{ix}"),
                            AppIcon::Terminal,
                            tr("ui.review.open_terminal"),
                            IconBtnKind::Ghost,
                        )
                        .on_click(
                            cx.listener(move |this, _, _, cx| open_in(this, &term_path, true, cx)),
                        ),
                    ),
            ),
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
        .child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(back_button(shell, cx))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap_1()
                        .child(page_title(review.title.clone()))
                        .child(muted(trf(
                            "ui.review.step",
                            &[
                                ("project", review.project.to_string()),
                                ("n", (review.step_index + 1).to_string()),
                                ("total", review.steps_total.to_string()),
                            ],
                        ))),
                ),
        )
        .child(verdict_banner(review.verdict.as_ref()))
        .child(section_label(tr("ui.review.summary_by")))
        .child(card().p_4().child(summary));
    if !review.criteria.is_empty() {
        content = content
            .child(section_label(tr("ui.review.criteria")))
            .child(criteria);
    }
    if !review.worktrees.is_empty() {
        content = content
            .child(section_label(tr("ui.review.worktree")))
            .child(worktrees);
    }
    if let Some(t) = shell.store.board_task(&review.task) {
        content = content.children(crate::screens::points::entry(t, cx));
    }
    content = content.children(comment_list(&shell.review, can_answer, split, cx));
    // While asking for changes the message field sits in the action bar instead.
    if can_answer && !shell.review.asking_changes {
        content = content
            .child(section_label(tr("ui.review.message")))
            .child(Textarea::new(&shell.review.comment));
    }
    let window_width = layout::viewport_width(window);
    let width = layout::clamp_width(window_width, 380., 30., 520.);
    let left = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(px(width))
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(content)
        .child(action_bar(shell, &review, can_answer, cx));

    shell.review.diff_colors.start(cx);
    let view = cx.entity();
    let rows = if split {
        &shell.review.split_scroll
    } else {
        &shell.review.diff_scroll
    };
    let diff = list(rows.clone(), move |ix, _, cx| {
        diff_row(&view, ix, split, cx)
    })
    .flex_1()
    .min_w_0()
    .h_full()
    .font_family(theme::mono())
    .text_size(theme::text_log());
    let totals = viewmodel::diff_totals(&review.diff);
    let toggle = wide.then(|| layout_toggle(split, cx));
    let starts = if split {
        shell.review.split_starts.clone()
    } else {
        shell.review.unified_starts.clone()
    };
    let files = (review.diff.files.len() > 1).then(|| {
        let files_width = fit_files(window_width - width, prefs::side_width(Side::ReviewFiles));
        let files = file_list(shell, &review, &starts, split, cx).w(px(files_width));
        let column = div().h_full().child(files);
        side_edge::with_edge(Side::ReviewFiles, files_width, column, cx)
    });
    let right = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .px_4()
                .py_2()
                .min_h(px(44.))
                .border_b_1()
                .border_color(c(theme::BORDER))
                .child(div().flex_1().min_w_0().child(muted(trf(
                    "ui.diff.stats",
                    &[
                        ("files", totals.files.to_string()),
                        ("added", totals.added.to_string()),
                        ("removed", totals.removed.to_string()),
                    ],
                ))))
                .children(toggle),
        )
        .child(div().flex_1().min_h_0().flex().children(files).child(diff));

    div()
        .id("review")
        .size_full()
        .flex()
        .key_context("Review")
        .track_focus(&shell.review.focus)
        .on_action(cx.listener(|this, _: &CloseDialog, window, cx| {
            if !comments::cancel(this, window, cx) {
                cx.propagate();
            }
        }))
        .on_action(cx.listener(|this, _: &ApproveReview, window, cx| {
            on_key(this, Answer::Approve, window, cx)
        }))
        .on_action(cx.listener(|this, _: &RequestChanges, window, cx| {
            on_key(this, Answer::RequestChanges, window, cx)
        }))
        .child(left)
        .child(right)
        .into_any_element()
}
