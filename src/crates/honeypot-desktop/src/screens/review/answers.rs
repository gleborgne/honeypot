//! Answering the review: approve, request changes, roll back, their keys, and opening the folder.

use gpui_kit::*;
use honeypot_core::{RequestId, TaskId};

use super::comments::put_text;
use super::guided;
use crate::app::Shell;
use crate::editor;
use crate::screens::decision_queue;
use crate::screens::decisions::sending;
use crate::screens::points;
use honeypot_client::*;
use honeypot_ui::i18n::{tr, trf};
use honeypot_view::hand_edits::asks_corrections;
use honeypot_view::review::pending;
use honeypot_view::viewmodel;

/// The request that the buttons answer: the one of the review on the screen.
pub(super) fn pending_request(shell: &Shell, task: &TaskId) -> Option<RequestId> {
    let review = shell.review.review.as_deref();
    let review = review.filter(|review| &review.task == task)?;
    pending(&shell.store.inbox, review)
}

/// The human is about to ask for corrections: what becomes of their edits may differ.
pub(super) fn asks_for_corrections(shell: &Shell) -> bool {
    shell.review.asking_changes || shell.review.fresh.as_ref().is_some_and(asks_corrections)
}

pub(super) fn decide(
    shell: &mut Shell,
    answer: Answer,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(review) = shell.review.review.clone() else {
        return;
    };
    let task = review.task.clone();
    let Some(request) = pending_request(shell, &task) else {
        return;
    };
    shell.review.keep_comment(cx);
    if shell.review.look.is_old(&review.code) {
        // The code moved since the human opened the review: they see it before the answer goes.
        shell.review.fresh = Some(answer);
        shell.review.confirm_override = false;
        cx.notify();
        return;
    }
    let message = shell.review.comment.read(cx).value().to_string();
    let comment = shell.review.comments.list.message(&message);
    // The points kept for the review say enough without a message.
    if asks_corrections(&answer)
        && points::send_review(shell, &task, &request, comment.clone(), window, cx)
    {
        return;
    }
    if asks_corrections(&answer) && comment.is_empty() {
        shell.review.message_error = Some(tr("ui.review.changes_need_message").to_string());
        cx.notify();
        return;
    }
    let comment = (!comment.is_empty()).then_some(comment);
    let said = match &answer {
        Answer::Approve => tr("ui.review.quick.approve"),
        _ => comment.clone().unwrap_or_default().into(),
    };
    let words = shell.review.words(&task, cx);
    let answer = AnswerRequest {
        answer,
        comment,
        words,
    };
    // Refused by the service, the message and the comments are still there.
    let draft = Some(task.clone());
    if !sending::send_request(shell, &request, answer, draft, said, window, cx) {
        return;
    }
    back_to_work(shell, &task, window, cx);
}

/// Where the human was before the review: in the decision queue, or on the task.
pub fn back_to_work(
    shell: &mut Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let request = pending_request(shell, task);
    if !request.is_some_and(|id| decision_queue::return_from(shell, id.as_str(), window, cx)) {
        shell.open_task(task, window, cx);
    }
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
            put_text(input, points, window, cx);
        }
        input.focus(window, cx);
    });
    cx.notify();
}

/// Goes back to the latest save, then returns to the task.
pub(super) fn roll_back(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some((task, execution, save)) = shell.review.review.as_ref().and_then(|r| {
        r.rollback
            .as_ref()
            .map(|s| (r.task.clone(), r.execution.clone(), s.id.clone()))
    }) else {
        return;
    };
    shell.review.confirm_rollback = false;
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| client.rewind(&execution, &save, false),
        move |this, _, window, cx| {
            this.review.forget(&task, window, cx);
            // Gone elsewhere meanwhile, the person stays there.
            if this.route == crate::app::Route::Review(task.clone()) {
                this.open_task(&task, window, cx);
            }
        },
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
            .to_string()
            .into(),
        );
        cx.notify();
    }
}

actions!(review, [ApproveReview, RequestChanges]);

/// The rule of the reviewer's verdict for the open review.
pub(super) fn verdict_rule(review: &ReviewView) -> viewmodel::QuickReview {
    viewmodel::quick_review(review.verdict.as_ref())
}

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
pub(super) fn on_key(
    shell: &mut Shell,
    answer: Answer,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(task) = shell.review.review.as_ref().map(|r| r.task.clone()) else {
        return;
    };
    if pending_request(shell, &task).is_none() {
        return;
    }
    if shell.review.is_guided() {
        return match answer {
            Answer::RequestChanges => guided::press_corrections(shell, window, cx),
            _ => guided::key_approve(shell, window, cx),
        };
    }
    if matches!(answer, Answer::RequestChanges) {
        shell.review.confirm_override = false;
        ask_changes(shell, window, cx);
        return;
    }
    // One key never skips a blocker: it opens the explanation, and only the button "Approve
    // anyway" goes on. Pressing the key again changes nothing.
    let rule = shell.review.review.as_deref().map(verdict_rule);
    if rule.is_some_and(|rule| rule.is_blocked()) {
        shell.review.confirm_rollback = false;
        shell.review.confirm_override = true;
        cx.notify();
        return;
    }
    decide(shell, answer, window, cx);
}
