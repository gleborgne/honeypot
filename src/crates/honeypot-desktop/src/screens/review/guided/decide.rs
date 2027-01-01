//! Approving the review or asking for corrections: once what is written is with the service, and
//! with a way on for everything it can refuse.

use gpui_kit::*;
use honeypot_core::{OpenChoice, RequestId, TaskId};

use super::super::answers::verdict_rule;
use super::{Next, change, reads, show_whole};
use crate::app::{Route, Shell};
use crate::screens::decision_queue;
use crate::screens::decisions::sending;
use crate::screens::points;
use crate::screens::{close_task, thread};
use honeypot_client::*;
use honeypot_ui::i18n::tr;
use honeypot_view::review::{
    After, Answering, Approval, Panel, Way, after_approval, after_corrections, approve,
    can_send_anyway, corrections_panel, is_approved, is_other_code, keeps_draft,
};

/// A decision of the human.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Asked {
    /// With what becomes of the points it leaves open. `closes`: the task is closed after.
    Approve {
        choice: Option<OpenChoice>,
        closes: bool,
    },
    Corrections,
    /// The review is approved, and the task is still to close.
    Close,
}

/// "Approve", or its key.
pub(in crate::screens::review) fn press_approve(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.review.pull(cx);
    let Some(open) = ready(shell) else {
        return;
    };
    let asks = open.review(shell, false).map(|review| approve(&review));
    match asks {
        Some(Approval::Ask(_)) => change(shell, cx, |open| {
            open.refused = None;
            // Pressed over the choices: they stay what they are.
            if !matches!(open.writing.panel, Some(Panel::OpenPoints { .. })) {
                open.writing.panel = Some(Panel::OpenPoints { closes: false });
            }
        }),
        Some(Approval::Send(_)) => {
            let asked = Asked::Approve {
                choice: None,
                closes: false,
            };
            ask(shell, asked, window, cx)
        }
        None => {}
    }
}

/// The key of "Approve". One key never skips a blocker: it opens the explanation, and only the
/// button "Approve anyway" goes on.
pub(in crate::screens::review) fn key_approve(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let Some(open) = ready(shell) else {
        return;
    };
    let choosing = matches!(open.writing.panel, Some(Panel::OpenPoints { .. }));
    let rule = shell.review.review.as_deref().map(verdict_rule);
    if choosing || !rule.is_some_and(|rule| rule.is_blocked()) {
        press_approve(shell, window, cx);
        return;
    }
    shell.review.confirm_override = true;
    change(shell, cx, |open| {
        (open.writing.panel, open.refused) = (None, None);
    });
}

/// "Approve anyway".
pub(super) fn approve_anyway(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.confirm_override = false;
    press_approve(shell, window, cx);
}

/// An approval given on the Board or in the list leaves points open: the human chooses what they
/// become in the review. `closes`: the task was to be closed too. `false`: this request is not a
/// review.
pub fn choose(
    shell: &mut Shell,
    request: &str,
    closes: bool,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let asked = shell.store.inbox.iter().find(|d| d.id.as_str() == request);
    let Some(task) = asked.map(|asked| asked.task.clone()) else {
        return false;
    };
    // All of it waits: the panel is for this review, not for the one on screen until then.
    let again = request.to_owned();
    if shell.waits_to_turn(window, cx, move |shell, window, cx| {
        choose(shell, &again, closes, window, cx);
    }) {
        shell.decisions.forget_sent(request);
        return true;
    }
    // Not a failure to say: the review says what is missing.
    shell.decisions.forget_sent(request);
    shell.go(Route::Review(task), window, cx);
    shell.review.guided.choose = Some(Panel::OpenPoints { closes });
    reads::again(shell, None, window, cx);
    true
}

/// "Request changes", or its key: opens the panel; the key pressed again sends.
pub(in crate::screens::review) fn press_corrections(
    shell: &mut Shell,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    shell.review.confirm_override = false;
    let Some(open) = ready(shell) else {
        return;
    };
    if open.writing.panel == Some(Panel::Corrections) {
        ask(shell, Asked::Corrections, window, cx);
        return;
    }
    write_message(shell, window, cx);
}

fn write_message(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    change(shell, cx, |open| {
        open.refused = None;
        open.writing.panel = Some(Panel::Corrections);
    });
    let message = shell.review.guided.message.clone();
    message.update(cx, |input, cx| input.focus(window, cx));
}

/// The review, when it can be answered now.
fn ready(shell: &Shell) -> Option<&super::Guided> {
    let open = shell.review.guided.open.as_ref()?;
    let cut = shell.store.cut_for(&open.task).is_some();
    (!cut && !shell.review.confirm_rollback && super::can_answer(shell, open)).then_some(open)
}

/// Sends a decision, once what is written and said is with the service.
pub(super) fn ask(shell: &mut Shell, asked: Asked, window: &mut Window, cx: &mut Context<Shell>) {
    shell.review.keep_comment(cx);
    shell.review.pull(cx);
    cx.notify();
    if ready(shell).is_none() {
        return;
    }
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    open.refused = None;
    if open.writing.conflict().is_some() {
        return;
    }
    if open.saving || open.writing.is_judging() {
        open.held = Some(asked);
        return;
    }
    send(shell, asked, window, cx);
}

/// The draft or an opinion is in: the decision that waited for it goes.
pub(super) fn resume(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    if open.saving || open.writing.is_judging() {
        return;
    }
    if let Some(asked) = open.held.take() {
        ask(shell, asked, window, cx);
    }
}

/// What the service answered.
enum Taken {
    Approved(Decided),
    /// Approved, then closed when nothing was sent back.
    Closed(ApprovedTask),
    Corrections,
}

fn send(shell: &mut Shell, asked: Asked, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(open) = shell.review.guided.open.as_ref() else {
        return;
    };
    let task = open.task.clone();
    // The request that was looked at: another one may wait by now.
    let request = open.guide.request.clone();
    let request = request.filter(|_| super::can_answer(shell, open));
    let (Some(review), Some(request)) = (open.review(shell, false), request) else {
        return;
    };
    let (decision, words) = match asked {
        Asked::Approve { choice, closes } => {
            let words = match closes {
                true => "ui.review.quick.approve_close",
                false => "ui.guided.approve",
            };
            (review.decision(choice), tr(words))
        }
        Asked::Corrections => {
            let panel = corrections_panel(&review);
            if !panel.can_send {
                write_message(shell, window, cx);
                return;
            }
            let message = open.writing.message.trim();
            let words = match message.is_empty() {
                true => panel.title,
                false => message.to_owned(),
            };
            (review.decision(None), words.into())
        }
        Asked::Close => return,
    };
    if !sending::start(shell, request.as_str(), words) {
        return;
    }
    change(shell, cx, |open| open.sending = true);
    let (of, id) = (task.clone(), request.clone());
    let frees = match asked {
        Asked::Approve { choice, closes } => closes && choice != Some(OpenChoice::SendBack),
        Asked::Corrections | Asked::Close => false,
    };
    // The folders of the task can go only when no shell stands in them.
    let stopped = frees.then(|| thread::stop_all(shell, &task, cx));
    reads::run(
        shell,
        &task.clone(),
        window,
        cx,
        move |client| {
            if let Some(stopped) = stopped {
                stopped();
            }
            match asked {
                Asked::Approve { closes: true, .. } => {
                    client.approve_task(&of, &id, &decision).map(Taken::Closed)
                }
                Asked::Approve { .. } => client.approve_review(&id, &decision).map(Taken::Approved),
                _ => client
                    .ask_corrections(&of, &id, None, &decision)
                    .map(|()| Taken::Corrections),
            }
        },
        move |shell, result, window, cx| {
            answered(shell, &task, &request, asked, result, window, cx)
        },
    );
}

fn answered(
    shell: &mut Shell,
    task: &TaskId,
    request: &RequestId,
    asked: Asked,
    result: ClientResult<Taken>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if let Some(guided) = shell.review.guided.of(task) {
        guided.sending = false;
    }
    let taken = match result {
        Ok(taken) => taken,
        // Approved: only the task is still open.
        Err(error) if is_approved(&error) => {
            sending::finish(shell, request.as_str(), None, window, cx);
            if let Some(guided) = shell.review.guided.of(task) {
                guided.writing.sent(None);
                (guided.over, guided.refused) = (true, Some((Asked::Close, error)));
            }
            if shell.review.guided.is_open(task) {
                shell.review.push(window, cx);
            }
            return;
        }
        Err(error) => {
            sending::finish(shell, request.as_str(), Some(&error), window, cx);
            let moved = is_other_code(&error);
            if let Some(guided) = shell.review.guided.of(task) {
                guided.writing.refused(&error);
                (guided.since, guided.refused) = (None, Some((asked, error)));
            }
            // The human says yes to changes they can see.
            if moved && shell.review.guided.is_open(task) {
                reads::again(shell, Some(Next::Fresh), window, cx);
            }
            return;
        }
    };
    // Said from what was decided, before anything is read again.
    let after = after(shell, task, &taken);
    let ours = decision_queue::holds(shell, request.as_str());
    let closed = match taken {
        Taken::Closed(done) if !done.decided.goes_on() => {
            let known = shell.store.board_task(task);
            known.map(|known| close_task::Closed::new(known, done.resources))
        }
        _ => None,
    };
    sending::finish(shell, request.as_str(), None, window, cx);
    let choice = match asked {
        Asked::Approve { choice, .. } => choice,
        _ => None,
    };
    if let Some(guided) = shell.review.guided.of(task) {
        guided.writing.sent(choice);
    }
    if keeps_draft(choice) {
        shell.review.guided.stale = true;
    } else {
        shell.review.forget(task, window, cx);
    }
    if shell.route == Route::Review(task.clone()) {
        if ours {
            shell.review.from = None;
            shell.go(Route::Decisions, window, cx);
        } else if closed.is_some() {
            shell.review.from = None;
            shell.go(shell.after_task(), window, cx);
        } else {
            shell.open_task(task, window, cx);
        }
    }
    if let Some(closed) = closed {
        points::say_closed(shell, closed, after, window, cx);
    } else if let Some(After { text, opens, .. }) = after {
        points::say(shell, task, text, opens, window, cx);
    }
}

fn after(shell: &Shell, task: &TaskId, taken: &Taken) -> Option<After> {
    let state = &shell.review.guided;
    let open = state.open.as_ref().filter(|open| &open.task == task);
    let review = open
        .or_else(|| state.left.get(task))?
        .review(shell, false)?;
    Some(match taken {
        Taken::Approved(decided) => after_approval(&review, decided),
        Taken::Closed(done) => after_approval(&review, &done.decided),
        Taken::Corrections => after_corrections(&review),
    })
}

/// Closes the task of a review already approved: its run was still ending.
fn close_task_now(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(task) = shell.review.guided.open.as_ref().map(|o| o.task.clone()) else {
        return;
    };
    let Some(project) = shell.store.board_task(&task).map(close_task::project_of) else {
        return;
    };
    change(shell, cx, |open| open.sending = true);
    // The folders of the task can go only when no shell stands in them.
    let stopped = thread::stop_all(shell, &task, cx);
    let of = task.clone();
    let close = move |client: &dyn ServiceClient| {
        stopped();
        client.close_task(&project, &of)
    };
    let at = task.clone();
    reads::run(
        shell,
        &at,
        window,
        cx,
        close,
        move |shell, result, w, cx| {
            let guided = shell.review.guided.of(&task);
            if let Some(guided) = guided {
                guided.sending = false;
                guided.refused = result.as_ref().err().map(|e| (Asked::Close, e.clone()));
            }
            let Ok(freed) = result else {
                return;
            };
            let known = shell.store.board_task(&task);
            let closed = known.map(|known| close_task::Closed::new(known, freed));
            shell.store.refresh();
            shell.review.forget(&task, w, cx);
            if shell.route == Route::Review(task.clone()) {
                shell.review.from = None;
                shell.go(shell.after_task(), w, cx);
            }
            if let Some(closed) = closed {
                points::say_closed(shell, closed, None, w, cx);
            }
        },
    );
}

/// A button of a refusal. `of`: what was refused.
pub(super) fn go(
    shell: &mut Shell,
    way: Way,
    of: Answering,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    cx.notify();
    let refused = match shell.review.guided.open.as_mut() {
        // Kept to send again: it says which answer.
        Some(open) if of != Answering::Diff && way != Way::SendAnyway => open.refused.take(),
        _ => None,
    };
    match way {
        Way::Choose => {
            let closes = matches!(refused, Some((Asked::Approve { closes: true, .. }, _)));
            reads::again(shell, Some(Next::Choose { closes }), window, cx)
        }
        Way::TakeOther => reads::again(shell, Some(Next::TakeOther), window, cx),
        Way::KeepMine => reads::again(shell, Some(Next::KeepMine), window, cx),
        Way::Look => reads::again(shell, Some(Next::Look), window, cx),
        Way::SendAnyway => {
            let open = shell.review.guided.open.as_mut();
            let Some(open) = open.filter(|open| open.refused.is_some()) else {
                return;
            };
            if !can_send_anyway(open.since.as_ref(), &open.code) {
                reads::again(shell, Some(Next::Fresh), window, cx);
            } else if let Some((asked, _)) = open.refused.take() {
                ask(shell, asked, window, cx);
            }
        }
        Way::WholeCode => show_whole(shell, true, cx),
        Way::Leave => {
            if let Some(task) = shell.review.task.clone() {
                shell.open_task(&task, window, cx);
            }
        }
        Way::Write => write_message(shell, window, cx),
        Way::Retry if of == Answering::Diff => change(shell, cx, |open| {
            open.diffs.retain(|(_, read)| !matches!(read, Some(Err(_))));
            open.shown = None;
        }),
        Way::Retry => match refused {
            Some((Asked::Close, _)) => close_task_now(shell, window, cx),
            Some((asked, _)) => ask(shell, asked, window, cx),
            None => {}
        },
        Way::Close => {}
    }
}
