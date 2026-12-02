//! Human review (Relecture.dc.html): the agents' summary above the diff, the reviewer's verdict
//! and criteria, then approve, request changes, or reject and roll back.
//!
//! Nothing is invented: without a verdict from a reviewer agent the screen says so instead of
//! showing counters.

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::editor;
use crate::i18n::{tr, trf};
use crate::layout;
use crate::screens::cockpit::diff_row_element;
use crate::screens::diff_split::{self, SplitRow, split_row_element};
use crate::screens::inbox;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel;

pub struct ReviewState {
    review: Option<ReviewView>,
    diff_lines: Vec<DiffLine>,
    diff_scroll: UniformListScrollHandle,
    /// The same diff, side by side (wide windows).
    split_rows: Vec<SplitRow>,
    split_scroll: UniformListScrollHandle,
    /// First line of each file in `diff_lines`, then in `split_rows` (file list jumps).
    unified_starts: Vec<usize>,
    split_starts: Vec<usize>,
    /// The user chose the unified view on a wide window (side by side is the default there).
    /// Kept while the app runs, not across restarts.
    pub prefer_unified: bool,
    comment: Entity<TextareaState>,
    /// "Reject and roll back" waits for a second click.
    pub confirm_rollback: bool,
    /// Why "Request changes" did not go through.
    message_error: Option<String>,
    /// "Ask for changes" opened the message field in the action bar.
    pub asking_changes: bool,
    /// Keyboard focus of the screen (A / R answer the review).
    pub focus: FocusHandle,
}

impl ReviewState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            review: None,
            diff_lines: vec![],
            diff_scroll: UniformListScrollHandle::new(),
            split_rows: vec![],
            split_scroll: UniformListScrollHandle::new(),
            unified_starts: vec![],
            split_starts: vec![],
            prefer_unified: false,
            comment: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(tr("ui.review.comment_placeholder"))
            }),
            confirm_rollback: false,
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
        self.message_error = None;
        self.asking_changes = false;
        self.reload(task, store);
        self.comment
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Reads the review again (service events); the comment being typed stays.
    pub fn reload(&mut self, task: &TaskId, store: &mut Store) {
        let result = store.client.review(task);
        let review = store.keep(result);
        if review != self.review {
            let diff = review.as_ref().map(|r| &r.diff);
            self.diff_lines = diff.map(viewmodel::flatten_diff).unwrap_or_default();
            self.unified_starts = diff.map(diff_split::unified_starts).unwrap_or_default();
            (self.split_rows, self.split_starts) =
                diff.map(diff_split::split_rows).unwrap_or_default();
            self.review = review;
        }
    }
}

/// The pending diff-review decision of a task, which the buttons answer.
fn pending_request(shell: &Shell, task: &TaskId) -> Option<RequestId> {
    shell
        .store
        .inbox
        .iter()
        .find(|d| &d.task == task && matches!(d.body, DecisionBody::DiffReview { .. }))
        .map(|d| d.id.clone())
}

fn decide(shell: &mut Shell, answer: Answer, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.review.review.as_ref().map(|r| r.task.clone()) else {
        return;
    };
    let Some(request) = pending_request(shell, &task) else {
        return;
    };
    let comment = shell.review.comment.read(cx).value().trim().to_string();
    if matches!(answer, Answer::RequestChanges) && comment.is_empty() {
        shell.review.message_error = Some(tr("ui.review.changes_need_message").to_string());
        cx.notify();
        return;
    }
    inbox::answer(
        shell,
        &request,
        answer,
        (!comment.is_empty()).then_some(comment),
        window,
        cx,
    );
    shell.go(Route::Inbox, window, cx);
}

/// "Ask for changes": the first press opens the message field right in the action bar, filled
/// with the blocking points of the agent reviewer; the next one sends it.
pub fn ask_changes(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if shell.review.asking_changes {
        decide(shell, Answer::RequestChanges, window, cx);
        return;
    }
    shell.review.asking_changes = true;
    shell.review.message_error = None;
    let points = shell
        .review
        .review
        .as_ref()
        .and_then(|r| r.verdict.as_ref())
        .filter(|v| v.kind == VerdictKind::ChangesRequested)
        .map(|v| viewmodel::changes_message(&v.points))
        .unwrap_or_default();
    let comment = shell.review.comment.clone();
    comment.update(cx, |input, cx| {
        if input.value().trim().is_empty() && !points.is_empty() {
            input.set_value(points, window, cx);
        }
        input.focus(window, cx);
    });
    cx.notify();
}

/// Goes back to the latest save, then returns to the inbox.
fn roll_back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some((execution, save)) = shell.review.review.as_ref().and_then(|r| {
        r.rollback
            .as_ref()
            .map(|s| (r.execution.clone(), s.id.clone()))
    }) else {
        return;
    };
    shell.review.confirm_rollback = false;
    shell.call(
        window,
        cx,
        move |client| client.rewind(&execution, &save, false),
        |this, _, window, cx| this.go(Route::Inbox, window, cx),
    );
}

/// Opens `path` in the file explorer or a terminal; a failure goes to the error banner.
pub fn open_in(shell: &mut Shell, path: &str, terminal: bool, cx: &mut Context<Shell>) {
    let result = if terminal {
        editor::open_terminal(path)
    } else {
        editor::open_folder(path)
    };
    if let Err(reason) = result {
        shell.store.error = Some(
            trf(
                "ui.review.open_failed",
                &[("path", path.to_owned()), ("reason", reason)],
            )
            .to_string(),
        );
        cx.notify();
    }
}

fn verdict_banner(verdict: Option<&VerdictView>) -> Div {
    let Some(verdict) = verdict else {
        return card().p_4().child(muted(tr("ui.review.verdict.none")));
    };
    let (key, fg, mark) = match verdict.kind {
        VerdictKind::Approved => (
            "ui.review.verdict.approved",
            theme::SUCCESS,
            AppIcon::CircleCheck,
        ),
        VerdictKind::ChangesRequested => (
            "ui.review.verdict.changes_requested",
            theme::DANGER,
            AppIcon::CircleAlert,
        ),
    };
    let mut points = div().flex().flex_col().gap_1();
    if verdict.points.is_empty() {
        points = points.child(muted(tr("ui.review.verdict.no_points")));
    } else {
        for point in &verdict.points {
            points = points.child(
                div()
                    .flex()
                    .gap_2()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(bullet())
                    .child(div().flex_1().min_w_0().child(point.clone())),
            );
        }
    }
    card()
        .p_4()
        .gap_2()
        .child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(c(fg))
                .child(icon(mark, ICON))
                .child(trf(key, &[("agent", verdict.agent.clone())])),
        )
        .child(section_label(tr("ui.review.verdict.points")))
        .child(points)
}

actions!(review, [ApproveReview, RequestChanges]);

/// A: approve. R: request changes. Not while typing in the message.
pub fn key_bindings() -> Vec<KeyBinding> {
    let ctx = Some("Review && !Input");
    vec![
        KeyBinding::new("a", ApproveReview, ctx),
        KeyBinding::new("r", RequestChanges, ctx),
    ]
}

/// Answers the review from the keyboard. Request changes asks for the message first when it is
/// empty.
fn on_key(shell: &mut Shell, answer: Answer, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.review.review.as_ref().map(|r| r.task.clone()) else {
        return;
    };
    if pending_request(shell, &task).is_none() {
        return;
    }
    if matches!(answer, Answer::RequestChanges) {
        ask_changes(shell, window, cx);
        return;
    }
    decide(shell, answer, window, cx);
}

/// The tooltip of a decision button: what it does, then its key.
fn button_tip(hint: &str, key: &str) -> Vec<SharedString> {
    vec![
        SharedString::from(hint.to_owned()),
        trf("ui.shortcut.key", &[("key", key.to_owned())]),
    ]
}

/// The decisions, pinned under the left column so they never scroll away.
fn action_bar(
    shell: &Shell,
    review: &ReviewView,
    can_answer: bool,
    cx: &mut Context<Shell>,
) -> Div {
    let mut bar = div()
        .flex()
        .flex_col()
        .flex_none()
        .gap_2()
        .px_5()
        .py_3()
        .border_t_1()
        .border_color(c(theme::BORDER))
        .bg(c(theme::SURFACE));
    if let Some(error) = &shell.review.message_error {
        bar = bar.child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .child(error.clone()),
        );
    }
    if !can_answer {
        return bar.child(muted(tr("ui.review.already_answered")));
    }
    // Rolling back asks for a second click and says what is lost.
    if let (Some(save), true) = (&review.rollback, shell.review.confirm_rollback) {
        return bar
            .child(
                div()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(tr("ui.review.rollback_title")),
            )
            .child(muted(trf(
                "ui.review.rollback_body",
                &[
                    ("label", viewmodel::checkpoint_label(&save.label)),
                    ("age", viewmodel::format_age(save.minutes_ago)),
                ],
            )))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        button(
                            "review-rollback-confirm",
                            tr("ui.review.rollback_confirm"),
                            BtnKind::Danger,
                        )
                        .on_click(cx.listener(|this, _, window, cx| roll_back(this, window, cx))),
                    )
                    .child(
                        button(
                            "review-rollback-keep",
                            tr("ui.review.rollback_keep"),
                            BtnKind::Ghost,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.review.confirm_rollback = false;
                            cx.notify();
                        })),
                    ),
            );
    }
    if shell.review.asking_changes {
        return bar
            .child(section_label(tr("ui.review.message")))
            .child(Textarea::new(&shell.review.comment))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .child(
                        with_tooltip(
                            button_with_icon(
                                "review-send-changes",
                                AppIcon::Send,
                                tr("ui.review.send_changes"),
                                BtnKind::Primary,
                            ),
                            tr("ui.review.request_hint"),
                        )
                        .on_click(cx.listener(|this, _, window, cx| {
                            decide(this, Answer::RequestChanges, window, cx)
                        })),
                    )
                    .child(
                        button(
                            "review-changes-cancel",
                            tr("ui.review.cancel_changes"),
                            BtnKind::Ghost,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.review.asking_changes = false;
                            this.review.message_error = None;
                            cx.notify();
                        })),
                    ),
            );
    }
    // The main answer follows the agent reviewer: when it asks for changes, "Ask for changes"
    // leads and approving is still possible, as "Approve anyway".
    let changes_requested = review
        .verdict
        .as_ref()
        .is_some_and(|v| v.kind == VerdictKind::ChangesRequested);
    let mut row = div().flex().flex_wrap().gap_2();
    for (which, kind) in viewmodel::review_buttons(changes_requested) {
        row =
            row.child(match which {
                viewmodel::ReviewButton::Approve | viewmodel::ReviewButton::ApproveAnyway => {
                    let label = if which == viewmodel::ReviewButton::Approve {
                        tr("ui.review.approve")
                    } else {
                        tr("ui.review.approve_anyway")
                    };
                    with_tooltip_lines(
                        button_with_icon("review-approve", AppIcon::Check, label, kind),
                        button_tip(&tr("ui.review.approve_hint"), "A"),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        decide(this, Answer::Approve, window, cx)
                    }))
                }
                viewmodel::ReviewButton::RequestChanges => with_tooltip_lines(
                    button("review-changes", tr("ui.review.request_changes"), kind),
                    button_tip(&tr("ui.review.request_hint"), "R"),
                )
                .on_click(cx.listener(|this, _, window, cx| ask_changes(this, window, cx))),
            });
    }
    let reject = match &review.rollback {
        Some(_) => button_with_icon(
            "review-reject",
            AppIcon::Rollback,
            tr("ui.review.rollback"),
            BtnKind::Danger,
        )
        .on_click(cx.listener(|this, _, _, cx| {
            this.review.confirm_rollback = true;
            cx.notify();
        })),
        None => with_tooltip(
            disabled(button_with_icon(
                "review-reject",
                AppIcon::Rollback,
                tr("ui.review.rollback"),
                BtnKind::Danger,
            )),
            tr("ui.review.rollback_none"),
        ),
    };
    bar.child(row.child(reject))
}
/// The changed files with their counts; a click jumps to the file in the diff.
fn file_list(
    review: &ReviewView,
    starts: &[usize],
    split: bool,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let mut list = div()
        .id("review-files")
        .flex()
        .flex_col()
        .flex_none()
        .w(px(240.))
        .h_full()
        .py_2()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .overflow_y_scroll();
    for (ix, file) in review.diff.files.iter().enumerate() {
        let line = starts.get(ix).copied().unwrap_or_default();
        let name = file
            .path
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or(&file.path)
            .to_owned();
        list = list.child(with_tooltip(
            div()
                .id(("review-file", ix))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .cursor_pointer()
                .hover(|s| s.bg(c(theme::SURFACE_MUTED)))
                .text_size(px(theme::TEXT_META))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(c(theme::TEXT))
                        .child(name),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::SUCCESS))
                        .child(format!("+{}", file.added)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(c(theme::DANGER))
                        .child(format!("−{}", file.removed)),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let scroll = if split {
                        &this.review.split_scroll
                    } else {
                        &this.review.diff_scroll
                    };
                    scroll.scroll_to_item(line, ScrollStrategy::Top);
                    cx.notify();
                })),
            file.path.clone().into(),
        ));
    }
    list
}

/// "Unified" and "Side by side": two icon buttons, the chosen one on a neutral fill.
fn layout_toggle(split: bool, cx: &mut Context<Shell>) -> Div {
    let option = |id: &'static str, name: AppIcon, label: SharedString, chosen: bool| {
        let button = icon_button(id, name, label, IconBtnKind::Ghost);
        if chosen {
            button
                .bg(c(theme::SURFACE_MUTED))
                .text_color(c(theme::TEXT))
        } else {
            button
        }
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_0p5()
        .p_0p5()
        .rounded(theme::radius_small())
        .border_1()
        .border_color(c(theme::BORDER))
        .child(
            option(
                "review-diff-unified",
                AppIcon::DiffUnified,
                tr("ui.review.diff_unified"),
                !split,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.review.prefer_unified = true;
                cx.notify();
            })),
        )
        .child(
            option(
                "review-diff-split",
                AppIcon::DiffSplit,
                tr("ui.review.diff_split"),
                split,
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.review.prefer_unified = false;
                cx.notify();
            })),
        )
}

pub fn render(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    layout::claim_focus(shell, &shell.review.focus, window, cx);
    let Some(review) = shell.review.review.clone() else {
        return div()
            .size_full()
            .flex()
            .child(empty_state_icon(AppIcon::Diff, tr("ui.review.none")))
            .into_any_element();
    };
    let can_answer = pending_request(shell, &review.task).is_some();

    let mut summary = div().flex().flex_col().gap_2();
    for line in viewmodel::markdown_lines(&review.summary_md) {
        let text = div().flex_1().min_w_0().child(line.text);
        summary = summary.child(if line.bullet {
            div().flex().gap_2().child(bullet()).child(text)
        } else {
            div().flex().child(text)
        });
    }

    let mut criteria = div().flex().flex_col().gap_2();
    for item in &review.criteria {
        let mut text = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .child(
                div()
                    .text_size(px(theme::TEXT_SECONDARY))
                    .child(item.text.clone()),
            )
            .child(
                div()
                    .text_size(px(theme::TEXT_META))
                    .text_color(c(theme::TEXT_SUBTLE))
                    .child(viewmodel::proof_text(&item.proof)),
            );
        if let Some(comment) = item.comment.as_ref().filter(|s| !s.is_empty()) {
            text = text.child(
                div()
                    .text_size(px(theme::TEXT_META))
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
                                    .text_size(px(theme::TEXT_META))
                                    .text_color(c(theme::TEXT_SUBTLE))
                                    .font_family(theme::MONO)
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
                .flex_col()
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
        )
        .child(verdict_banner(review.verdict.as_ref()))
        .child(section_label(trf(
            "ui.review.summary_by",
            &[("author", review.summary_author.clone())],
        )))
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
    // While asking for changes the message field sits in the action bar instead.
    if can_answer && !shell.review.asking_changes {
        content = content
            .child(section_label(tr("ui.review.message")))
            .child(Textarea::new(&shell.review.comment));
    }
    let width = px(layout::clamp_width(
        layout::viewport_width(window),
        380.,
        30.,
        520.,
    ));
    let left = div()
        .flex()
        .flex_col()
        .flex_none()
        .w(width)
        .h_full()
        .border_r_1()
        .border_color(c(theme::BORDER))
        .child(content)
        .child(action_bar(shell, &review, can_answer, cx));

    // Side by side only where both halves keep a readable width.
    let wide = layout::Breakpoint::of(window) == layout::Breakpoint::Wide;
    let split = wide && !shell.review.prefer_unified;
    let view = cx.entity();
    let diff = (if split {
        let count = shell.review.split_rows.len();
        uniform_list("review-diff-split", count, move |range, _, cx| {
            let rows = &view.read(cx).review.split_rows;
            range
                .filter_map(|ix| rows.get(ix).map(split_row_element))
                .collect::<Vec<_>>()
        })
        .track_scroll(&shell.review.split_scroll)
    } else {
        let count = shell.review.diff_lines.len();
        uniform_list("review-diff", count, move |range, _, cx| {
            let lines = &view.read(cx).review.diff_lines;
            range
                .filter_map(|ix| lines.get(ix).map(diff_row_element))
                .collect::<Vec<_>>()
        })
        .track_scroll(&shell.review.diff_scroll)
    })
    .flex_1()
    .min_w_0()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG));
    let totals = viewmodel::diff_totals(&review.diff);
    let toggle = wide.then(|| layout_toggle(split, cx));
    let starts = if split {
        shell.review.split_starts.clone()
    } else {
        shell.review.unified_starts.clone()
    };
    let files = (review.diff.files.len() > 1).then(|| file_list(&review, &starts, split, cx));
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
