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
use crate::screens::cockpit::diff_row_element;
use crate::screens::inbox;
use crate::store::Store;
use crate::theme::{self, c};
use crate::viewmodel;

pub struct ReviewState {
    review: Option<ReviewView>,
    diff_lines: Vec<DiffLine>,
    diff_scroll: UniformListScrollHandle,
    comment: Entity<TextareaState>,
    /// "Reject and roll back" waits for a second click.
    confirm_rollback: bool,
    /// Why "Request changes" did not go through.
    message_error: Option<String>,
}

impl ReviewState {
    pub fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        Self {
            review: None,
            diff_lines: vec![],
            diff_scroll: UniformListScrollHandle::new(),
            comment: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(2, 6)
                    .placeholder(tr("ui.review.comment_placeholder"))
            }),
            confirm_rollback: false,
            message_error: None,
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
        self.reload(task, store);
        self.comment
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    /// Reads the review again (service events); the comment being typed stays.
    pub fn reload(&mut self, task: &TaskId, store: &mut Store) {
        let result = store.client.review(task);
        let review = store.keep(result);
        if review != self.review {
            self.diff_lines = review
                .as_ref()
                .map(|r| viewmodel::flatten_diff(&r.diff))
                .unwrap_or_default();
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
        move |client| client.control(&execution, ControlAction::GoBackTo(save)),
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
                    .child(div().text_color(c(theme::DANGER)).child("•"))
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

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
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
        summary = summary.child(if line.bullet {
            div()
                .flex()
                .gap_2()
                .child(div().text_color(c(theme::TEXT_SUBTLE)).child("•"))
                .child(line.text)
        } else {
            div().child(line.text)
        });
    }

    let mut criteria = div().flex().flex_col().gap_2();
    for item in &review.criteria {
        let mut text = div()
            .flex()
            .flex_col()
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
                            .child(
                                div()
                                    .text_size(px(theme::TEXT_META))
                                    .text_color(c(theme::TEXT_SUBTLE))
                                    .font_family(theme::MONO)
                                    .truncate()
                                    .child(tree.path.clone()),
                            ),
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

    // The three decisions. Rolling back asks for a second click and says what is lost.
    let rollback_zone = match (&review.rollback, shell.review.confirm_rollback) {
        (None, _) => div().child(muted(tr("ui.review.rollback_none"))),
        (Some(save), false) => {
            let _ = save;
            div().flex().child(
                button_with_icon(
                    "review-reject",
                    AppIcon::Rollback,
                    tr("ui.review.rollback"),
                    BtnKind::Danger,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.review.confirm_rollback = true;
                    cx.notify();
                })),
            )
        }
        (Some(save), true) => card()
            .p_3()
            .gap_2()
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
            ),
    };

    let mut left = div()
        .id("review-left")
        .flex()
        .flex_col()
        .gap_4()
        .flex_none()
        .w(px(430.))
        .p_5()
        .overflow_y_scroll()
        .border_r_1()
        .border_color(c(theme::BORDER))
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
        left = left
            .child(section_label(tr("ui.review.criteria")))
            .child(criteria);
    }
    if !review.worktrees.is_empty() {
        left = left
            .child(section_label(tr("ui.review.worktree")))
            .child(worktrees);
    }
    left = left
        .child(section_label(tr("ui.review.message")))
        .child(Textarea::new(&shell.review.comment));
    if let Some(error) = &shell.review.message_error {
        left = left.child(
            div()
                .text_size(px(theme::TEXT_SECONDARY))
                .text_color(c(theme::DANGER))
                .child(error.clone()),
        );
    }
    let left = left
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div().flex().child(
                        button_with_icon(
                            "review-approve",
                            AppIcon::Check,
                            tr("ui.review.approve"),
                            BtnKind::Primary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| decide(this, Answer::Approve, window, cx),
                        )),
                    ),
                )
                .child(muted(tr("ui.review.approve_hint"))),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div().flex().child(
                        button(
                            "review-changes",
                            tr("ui.review.request_changes"),
                            BtnKind::Secondary,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                decide(this, Answer::RequestChanges, window, cx)
                            },
                        )),
                    ),
                )
                .child(muted(tr("ui.review.request_hint"))),
        )
        .child(rollback_zone)
        .child(if can_answer {
            div()
        } else {
            div().child(muted(tr("ui.review.already_answered")))
        });

    let count = shell.review.diff_lines.len();
    let view = cx.entity();
    let diff = uniform_list("review-diff", count, move |range, _, cx| {
        let lines = &view.read(cx).review.diff_lines;
        range
            .filter_map(|ix| lines.get(ix).map(diff_row_element))
            .collect::<Vec<_>>()
    })
    .track_scroll(&shell.review.diff_scroll)
    .flex_1()
    .font_family(theme::MONO)
    .text_size(px(theme::TEXT_LOG));
    let totals = viewmodel::diff_totals(&review.diff);
    let right = div()
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .bg(c(theme::SURFACE))
        .child(
            div()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(c(theme::BORDER))
                .child(muted(trf(
                    "ui.diff.stats",
                    &[
                        ("files", totals.files.to_string()),
                        ("added", totals.added.to_string()),
                        ("removed", totals.removed.to_string()),
                    ],
                ))),
        )
        .child(diff);

    div()
        .size_full()
        .flex()
        .child(left)
        .child(right)
        .into_any_element()
}
