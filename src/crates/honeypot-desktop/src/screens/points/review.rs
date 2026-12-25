//! "Ask for changes" in a review takes along the points kept for it.

use std::sync::Arc;

use gpui_kit::*;
use honeypot_core::{PointPromise, RequestId, TaskId};

use super::band;
use crate::app::{Route, Shell};
use crate::screens::code_changed::{self, Resend};
use crate::screens::decisions::sending;
use crate::screens::{decision_queue, description};
use honeypot_client::ClientError;
use honeypot_ui::i18n::tr;
use honeypot_view::points as model;

/// What leaves, kept while the human looks at the code that changed meanwhile.
pub struct Sending {
    task: TaskId,
    request: RequestId,
    comment: String,
    ids: Vec<u64>,
    seen: Option<String>,
}

/// "Also leaving: 3 and 8, kept for your review", above the answers.
pub fn leaving(shell: &Shell, task: &TaskId) -> Option<Div> {
    let task = shell.store.board_task(task)?;
    let also = model::also_leaving(task, PointPromise::Review)?;
    Some(band::also(&also))
}

/// Sends the corrections with these points. `false`: no point was kept for the review.
pub fn send(
    shell: &mut Shell,
    task: &TaskId,
    request: &RequestId,
    comment: String,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let card = shell.store.board_task(task);
    let also = card.and_then(|task| model::also_leaving(task, PointPromise::Review));
    let Some(also) = also else {
        return false;
    };
    if shell.points.busy {
        return true;
    }
    shell.points.review = Some(Sending {
        task: task.clone(),
        request: request.clone(),
        comment,
        ids: also.ids,
        seen: None,
    });
    submit(shell, window, cx);
    true
}

/// Sends them again, now that the human saw the code.
pub fn submit_seen(
    shell: &mut Shell,
    seen: Option<String>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(sending) = shell.points.review.as_mut() {
        sending.seen = seen;
        submit(shell, window, cx);
    }
}

fn submit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(leaves) = &shell.points.review else {
        return;
    };
    let mut with = shell.review.words(&leaves.task, cx);
    if leaves.seen.is_some() {
        with.seen.clone_from(&leaves.seen);
    }
    let (task, ids) = (leaves.task.clone(), leaves.ids.clone());
    let (request, comment) = (leaves.request.clone(), leaves.comment.clone());
    let sent = request.to_string();
    let words = tr("ui.review.send_changes");
    if !sending::start(shell, &sent, words.clone()) {
        return;
    }
    shell.points.busy = true;
    let of = task.clone();
    description::spawn_on(
        Arc::clone(&shell.store.at(&task).client),
        window,
        cx,
        move |client| client.review_points(&of, &request, &ids, &comment, with),
        move |shell, result, window, cx| {
            let ours = decision_queue::holds(shell, &sent);
            shell.points.busy = false;
            let error = result.err();
            sending::finish(shell, &sent, error.as_ref(), window, cx);
            // The points stay ready under the question about the code.
            if let Some(error) = &error
                && code_changed::ask(shell, &sent, error, Resend::Points, words, window, cx)
            {
                return;
            }
            shell.points.review = None;
            match error {
                None => {
                    shell.review.forget(&task, window, cx);
                    let still = matches!(&shell.route, Route::Review(of) if *of == task);
                    if still && ours {
                        shell.review.from = None;
                        shell.go(Route::Decisions, window, cx);
                    } else if still {
                        shell.open_task(&task, window, cx);
                    }
                }
                Some(ClientError::Api { code, .. }) if code == "review_stops" => {
                    shell.review.message_error = Some(tr("ui.points.stops").to_string());
                }
                Some(_) => {
                    shell.review.message_error = Some(tr("ui.points.stale").to_string());
                }
            }
            cx.notify();
        },
    );
    cx.notify();
}
