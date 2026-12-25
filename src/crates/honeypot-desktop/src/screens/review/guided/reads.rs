//! Reads the guide, the draft and the documents of a review off the UI thread, again when the task
//! moves, and drops an answer that comes for another review.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::review_guide::ReviewGuide;
use honeypot_core::{ReviewDraft, TaskId};

use super::super::answers::pending_request;
use super::{Guided, Next, drafts};
use crate::app::Shell;
use honeypot_client::*;
use honeypot_view::review::{Panel, Writing, known_documents, same_code};

/// The task changes at each step of an agent: the guide is not read more often than this.
const SOON: Duration = Duration::from_secs(2);
/// Read again anyway: the code may move without the task.
const LATE: Duration = Duration::from_secs(10);
/// What comes from the cache of the client is "not yet" the first time.
const LOOKS: usize = 60;
const PAUSE: Duration = Duration::from_millis(50);

struct Fresh {
    guide: ReviewGuide,
    draft: ReviewDraft,
    /// The changes with the revision that is theirs, when those on the screen are older.
    review: Option<ReviewView>,
    documents: BTreeMap<String, u32>,
}

/// Runs `job` off the UI thread. Nothing else is read again after it: the callers do.
pub(super) fn run<T: Send + 'static>(
    shell: &Shell,
    task: &TaskId,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient) -> T + Send + 'static,
    done: impl FnOnce(&mut Shell, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let client = Arc::clone(&shell.store.at(task).client);
    let running = cx
        .background_executor()
        .spawn(async move { job(client.as_ref()) });
    cx.spawn_in(window, async move |this, cx| {
        let result = running.await;
        let _ = this.update_in(cx, |shell, window, cx| {
            done(shell, result, window, cx);
            cx.notify();
        });
    })
    .detach();
}

fn wait<T>(read: impl Fn() -> ClientResult<T>) -> ClientResult<T> {
    for _ in 0..LOOKS {
        match read() {
            Err(ClientError::Loading) => std::thread::sleep(PAUSE),
            read => return read,
        }
    }
    Err(ClientError::Loading)
}

/// Reads the review on screen again when it is time to.
pub fn follow(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(old) = shell.review.review.clone() else {
        return;
    };
    let (task, execution) = (old.task.clone(), old.execution.clone());
    let card = shell.store.board_task(&task).cloned();
    let request = pending_request(shell, &task);
    let seen = old.code.clone();
    let state = &mut shell.review.guided;
    let next = state.open.as_ref().and_then(|open| open.next);
    // The human waits for the code of now: without it, nothing is said to be it.
    let needs_code = matches!(next, Some(Next::Look | Next::Fresh));
    let known = state.open.as_ref().map(|open| open.documents.clone());
    let age = state.read_at.map(|at| at.elapsed());
    let moved = state.read_for != card;
    let due = age.is_none_or(|age| age >= LATE || (moved && age >= SOON));
    if state.reading || !(state.stale || due) {
        return;
    }
    (state.reading, state.stale) = (true, false);
    state.ticket += 1;
    state.read_for = card;
    if let Some(open) = state.open.as_mut() {
        open.writing.asks();
    }
    let ticket = state.ticket;
    let of = task.clone();
    let job = move |client: &dyn ServiceClient| -> ClientResult<Fresh> {
        let guide = client.review_guide(&execution, request.as_ref())?;
        let documents = wait(|| client.documents(&of));
        let review = match client.review_code(&execution) {
            Ok(code) if same_code(&code, &seen) => Ok(None),
            Ok(_) => client.review_now(&of).map(Some),
            Err(error) => Err(error),
        };
        Ok(Fresh {
            draft: wait(|| client.review_draft(&of))?,
            review: match needs_code {
                true => review?,
                // What is on the screen stays, with the revision that is its own.
                false => review.unwrap_or_default(),
            },
            documents: known_documents(known.as_ref(), documents)?,
            guide,
        })
    };
    let at = task.clone();
    run(shell, &at, window, cx, job, move |shell, fresh, w, cx| {
        if shell.review.guided.ticket != ticket {
            return;
        }
        let state = &mut shell.review.guided;
        state.reading = false;
        state.read_at = Some(Instant::now());
        match fresh {
            Ok(fresh) if fresh.guide.request.is_some() => take(shell, old, fresh, w, cx),
            // Nothing waits any more: what is on screen stays, and says it.
            Ok(_) if shell.review.guided.open.is_some() => {
                if let Some(open) = shell.review.guided.open.as_mut() {
                    open.over = !open.sending;
                }
            }
            // What the human asked for is still to do: tried again with the next read.
            Err(error) if shell.review.guided.open.is_some() => {
                if next.is_some() && error != ClientError::Loading {
                    shell.store.error = Some(error.into());
                }
            }
            // Not known yet: asked for again soon.
            Err(ClientError::Loading) => {
                shell.review.guided.read_at = Instant::now().checked_sub(LATE - SOON);
            }
            Ok(_) | Err(ClientError::NotFound(_) | ClientError::Unavailable(_)) => {
                plain(shell, &task);
            }
            Err(error) => {
                if shell.review.guided.plain.as_ref() != Some(&task) {
                    shell.store.error = Some(error.into());
                }
                plain(shell, &task);
            }
        }
        if shell.review.guided.stale {
            follow(shell, w, cx);
        }
    });
}

/// Reads again at once, then does `next`.
pub(super) fn again(
    shell: &mut Shell,
    next: Option<Next>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let state = &mut shell.review.guided;
    if let Some(open) = state.open.as_mut() {
        open.next = next;
    }
    // What is on its way was asked before this.
    (state.reading, state.stale) = (false, true);
    follow(shell, window, cx);
}

/// This service has no guide for this review.
fn plain(shell: &mut Shell, task: &TaskId) {
    if shell.review.guided.plain.as_ref() == Some(task) {
        return;
    }
    shell.review.guided.plain = Some(task.clone());
    let review = shell.review.review.clone();
    shell.review.changes.one_column = false;
    shell.review.changes.set(review.as_deref());
    shell.review.place_notes();
}

fn take(
    shell: &mut Shell,
    old: std::rc::Rc<ReviewView>,
    fresh: Fresh,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if fresh.review.is_some() {
        shell.review.show(fresh.review, cx);
    }
    // The revision that goes with an answer is the one of the changes on the screen, never one
    // that was read apart from them.
    let code = shell.review.review.as_ref().map(|review| &review.code);
    let code = code.unwrap_or(&old.code).clone();
    shell.review.guided.plain = None;
    let choose = std::mem::take(&mut shell.review.guided.choose);
    let Some(open) = shell.review.guided.open.as_mut() else {
        let mut writing = Writing::open(&fresh.guide, fresh.draft);
        writing.panel = choose;
        // Until now the review was shown without its guide: what was written there comes along.
        shell.review.keep_comment(cx);
        let typed = shell.review.comment.clone();
        let message = typed.read(cx).value().to_string();
        writing.join(&message, &shell.review.comments.list);
        typed.update(cx, |input, cx| input.set_value("", window, cx));
        shell.review.asking_changes = false;
        shell.review.guided.open = Some(Guided {
            task: old.task.clone(),
            execution: old.execution.clone(),
            guide: fresh.guide,
            writing,
            code,
            documents: fresh.documents,
            diffs: Vec::new(),
            shown: None,
            notes: HashMap::new(),
            saving: false,
            held: None,
            sending: false,
            refused: None,
            since: None,
            over: false,
            next: None,
        });
        shell.review.guided.reveal = true;
        shell.review.push(window, cx);
        return;
    };
    let next = open.next.take().or(choose.map(|panel| Next::Choose {
        closes: panel.closes(),
    }));
    if open.guide.request != fresh.guide.request {
        // Another review of the same task: nothing seen for the last one counts.
        open.diffs.clear();
        open.shown = None;
        (open.refused, open.since, open.held) = (None, None, None);
        open.code = code.clone();
    }
    (open.over, open.documents) = (false, fresh.documents);
    open.execution = old.execution.clone();
    open.guide = fresh.guide;
    let saving = open.saving;
    let guide = open.guide.clone();
    shell.review.rewrite(window, cx, |writing| {
        writing.settle(&guide);
        if !saving {
            writing.read(fresh.draft);
        }
        match next {
            Some(Next::Choose { closes }) => writing.panel = Some(Panel::OpenPoints { closes }),
            Some(Next::TakeOther) => writing.take_other(),
            Some(Next::KeepMine) => writing.keep_mine(),
            _ => {}
        }
    });
    let Some(open) = shell.review.guided.open.as_mut() else {
        return;
    };
    let writing = &open.writing;
    (open.notes).retain(|point, _| writing.note(*point).is_some() || writing.is_sending(*point));
    // The refusal stays with its buttons: they are about this code from now on.
    if let Some(Next::Look | Next::Fresh) = next {
        open.since = Some(code.clone());
        open.code = code;
        open.diffs.clear();
        open.shown = None;
    }
    drafts::keep(shell, window, cx);
}
