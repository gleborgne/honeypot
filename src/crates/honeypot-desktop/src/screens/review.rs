//! Human review (Relecture.dc.html): the agents' summary.md above the diff, criteria with their
//! proof, then approve or reject with a comment.

use gpui_kit::component::input::{Textarea, TextareaState};
use gpui_kit::*;
use honeypot_core::{RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::client::*;
use crate::components::*;
use crate::i18n::{tr, trf, trn};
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
        }
    }

    pub fn load(
        &mut self,
        task: &TaskId,
        store: &mut Store,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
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

pub fn render(shell: &mut Shell, _window: &mut Window, cx: &mut Context<Shell>) -> AnyElement {
    let Some(review) = shell.review.review.clone() else {
        return div()
            .size_full()
            .flex()
            .child(empty_state(tr("ui.review.none")))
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
        criteria = criteria.child(
            div()
                .flex()
                .gap_2()
                .child(
                    div()
                        .text_color(c(if item.checked {
                            theme::SUCCESS
                        } else {
                            theme::TEXT_SUBTLE
                        }))
                        .child(if item.checked { "✓" } else { "○" }),
                )
                .child(
                    div()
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
                        ),
                ),
        );
    }

    let left = div()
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
        .child(
            div()
                .flex()
                .gap_2()
                .child(tag(
                    trn("ui.review.tests_passed", review.tests_passed),
                    viewmodel::TagKind::Ok,
                ))
                .child(tag(
                    trn("ui.review.blocking", review.blocking_points),
                    if review.blocking_points == 0 {
                        viewmodel::TagKind::Ok
                    } else {
                        viewmodel::TagKind::Bad
                    },
                )),
        )
        .child(section_label(trf(
            "ui.review.summary_by",
            &[("author", review.summary_author.clone())],
        )))
        .child(card().p_4().child(summary))
        .child(section_label(tr("ui.review.criteria")))
        .child(criteria)
        .child(section_label(tr("ui.review.comment")))
        .child(Textarea::new(&shell.review.comment))
        .child(
            div()
                .flex()
                .gap_2()
                .child(
                    button("review-approve", tr("ui.review.approve"), BtnKind::Primary).on_click(
                        cx.listener(move |this, _, window, cx| {
                            decide(this, Answer::Approve, window, cx)
                        }),
                    ),
                )
                .child(
                    button("review-reject", tr("ui.review.reject"), BtnKind::Danger).on_click(
                        cx.listener(move |this, _, window, cx| {
                            decide(this, Answer::Reject, window, cx)
                        }),
                    ),
                ),
        )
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
