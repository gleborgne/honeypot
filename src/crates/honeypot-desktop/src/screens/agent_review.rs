//! A review of the work by another agent: asked in the head of the task (`ask.rs`), shown beside
//! the report of the agent (`cards.rs`, `opinion.rs`), at the end of a launch (`at_launch.rs`).
//! A remark opens its place in the changes (`review/remark_place.rs`). The words come from
//! `honeypot_view::agent_review`.

mod ask;
mod ask_readers;
mod at_launch;
mod cards;
mod demo;
mod opinion;

use std::collections::HashMap;

use gpui_kit::component::input::TextareaState;
use gpui_kit::*;
use honeypot_core::{ExecutionId, RequestId, TaskId};

use crate::app::{Route, Shell};
use crate::screens::menu_keys::MenuFocus;
use crate::screens::points::field::Field;
use crate::screens::task_filter;
use honeypot_client::board::BoardTask;
use honeypot_client::{ClientError, ClientResult, ReviewOffer, ServiceClient};
use honeypot_ui::i18n::tr;
use honeypot_view::agent_review::{self as model, AskForm, ReviewPane, Ticks};

pub use ask::head_buttons;
pub use at_launch::{answer as launch_answer, option as launch_option};
pub use cards::{frame, head, running, side_by_side};
pub use demo::demo;
pub use opinion::{card as opinion_card, in_review, review_card};

/// A gesture that asks something of the service: one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Act {
    Start,
    Stop,
    Decide,
}

/// What the human chose for one task, and has not sent yet.
#[derive(Default)]
struct Kept {
    form: AskForm,
    /// What the reviewers should look at, being written.
    instructions: Option<Entity<TextareaState>>,
    ticks: Option<Ticks>,
    /// Why the ticked remarks of a review are set aside, being written.
    reason: Option<Reason>,
    /// The conversation shows, in place of the report and the review.
    talk: bool,
    busy: Option<Act>,
    failed: Option<(Act, SharedString)>,
}

/// Another review does not take it over: it was written about the remarks of this one.
struct Reason {
    review: ExecutionId,
    field: Field,
}

pub struct AgentReviews {
    kept: HashMap<TaskId, Kept>,
    /// The keyboard, in the window that asks for a review.
    focus: FocusHandle,
    /// In the open list of one of its agents.
    models: MenuFocus,
    /// On the button that sets remarks aside, once the reason is closed.
    dismiss: FocusHandle,
}

impl AgentReviews {
    pub fn new(cx: &App) -> Self {
        Self {
            kept: HashMap::new(),
            focus: cx.focus_handle(),
            models: MenuFocus::new(cx),
            dismiss: cx.focus_handle().tab_index(0).tab_stop(true),
        }
    }

    fn of(&self, task: &TaskId) -> Option<&Kept> {
        self.kept.get(task)
    }

    fn of_mut(&mut self, task: &TaskId) -> &mut Kept {
        self.kept.entry(task.clone()).or_default()
    }
}

/// A field keeps its hint from its creation: another language makes it again, with its words.
pub fn rebuild_reasons(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let kept = shell.agent_review.kept.iter();
    let written: Vec<_> = kept
        .filter_map(|(task, kept)| {
            let reason = kept.reason.as_ref()?;
            let text = reason.field.text(cx);
            Some((task.clone(), reason.review.clone(), text))
        })
        .collect();
    for (task, review, text) in written {
        let reason = opinion::reason_field(shell, &task, &review, &text, window, cx);
        shell.agent_review.of_mut(&task).reason = reason;
    }
}

/// The task whose review is on screen.
fn on_screen(shell: &Shell) -> Option<TaskId> {
    match &shell.route {
        Route::Review(task) => Some(task.clone()),
        Route::Thread => shell.thread.task.clone(),
        _ => None,
    }
}

/// Esc: the reason being written goes first, unless it is on its way. `false`: nothing was open.
pub fn close(shell: &mut Shell) -> bool {
    let Some(task) = on_screen(shell) else {
        return false;
    };
    let Some(kept) = shell.agent_review.kept.get_mut(&task) else {
        return false;
    };
    if kept.busy == Some(Act::Decide) && kept.reason.is_some() {
        return true;
    }
    kept.reason.take().is_some()
}

fn gate(shell: &Shell, task: &BoardTask, offer: Option<&ReviewOffer>) -> Option<RequestId> {
    model::gate_reviewed(task, &shell.store.inbox, offer).cloned()
}

/// What a review would read, and by whom. Through the cache: it never waits. `None`: not known
/// yet, or the service is older.
fn offer(shell: &Shell, task: &TaskId) -> Option<ReviewOffer> {
    shell
        .store
        .at(task)
        .client
        .review_offer(task)
        .ok()
        .flatten()
}

/// Whether a review can be asked for is still on its way, for the first time.
pub fn is_loading(shell: &Shell, task: &TaskId) -> bool {
    let read = shell.store.at(task).client.review_offer(task);
    matches!(read, Err(ClientError::Loading))
}

/// What the task shows of its review, in place of its conversation. `None`: its usual page.
pub fn pane(shell: &Shell, task: &BoardTask) -> Option<ReviewPane> {
    let offer = offer(shell, &task.id);
    model::review_pane(
        task,
        gate(shell, task, offer.as_ref()).as_ref(),
        offer.as_ref().map(|offer| &offer.files),
        shell
            .agent_review
            .of(&task.id)
            .and_then(|k| k.ticks.as_ref()),
        task_filter::scene(shell).now,
    )
}

/// The human asked for the conversation of a task that shows its review.
pub fn shows_talk(shell: &Shell, task: &TaskId) -> bool {
    shell.agent_review.of(task).is_some_and(|kept| kept.talk)
}

pub fn show_talk(shell: &mut Shell, task: &TaskId, talk: bool, cx: &mut Context<Shell>) {
    // Only while there is a review: the next one shows by itself.
    let read = shell.store.board_task(task);
    if read.is_some_and(|task| pane(shell, task).is_some()) {
        shell.agent_review.of_mut(task).talk = talk;
    }
    cx.notify();
}

/// The gesture works, or why it did not.
fn state_of(shell: &Shell, task: &TaskId, act: Act) -> (bool, Option<SharedString>) {
    let kept = shell.agent_review.of(task);
    let failed = kept.and_then(|kept| kept.failed.clone());
    (
        kept.is_some_and(|kept| kept.busy.is_some()),
        failed.filter(|(of, _)| *of == act).map(|(_, why)| why),
    )
}

/// Asks the service, off the UI thread. `done` runs only when it worked; the reason of a refusal
/// stays beside the button.
fn call<T: Send + 'static>(
    shell: &mut Shell,
    task: &TaskId,
    act: Act,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, &TaskId) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, &TaskId, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let kept = shell.agent_review.of_mut(task);
    if kept.busy.is_some() {
        return;
    }
    kept.busy = Some(act);
    kept.failed = None;
    let (asked, task) = (task.clone(), task.clone());
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| Ok(job(client, &asked)),
        move |shell, result, window, cx| {
            shell.agent_review.of_mut(&task).busy = None;
            let failed: Option<SharedString> = match result {
                Ok(value) => {
                    done(shell, &task, value, window, cx);
                    None
                }
                Err(ClientError::Loading) => Some(tr("ui.sent.no_reply")),
                Err(error) => Some(error.to_string().into()),
            };
            shell.agent_review.of_mut(&task).failed = failed.map(|why| (act, why));
            cx.notify();
        },
    );
    cx.notify();
}
