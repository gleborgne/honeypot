//! The guided review: the requests of the human one by one at the left, the code of the one that
//! is open at the right, the decision at the bottom. Its words and its rules come from
//! `honeypot_view::review`; the comments on the lines and the whole diff are those of the review
//! without a guide, which stays for a service that sends none.

use std::collections::{BTreeMap, HashMap};
use std::time::Instant;

use gpui_kit::component::input::{InputEvent, TextareaState};
use gpui_kit::*;
use honeypot_core::review_guide::{RequestCode, ReviewGuide};
use honeypot_core::{ExecutionId, TaskId};
use jiff::Timestamp;

use super::ReviewState;
use super::answers::pending_request;
use super::diff_view::ReadPlace;
use crate::app::Shell;
use crate::screens::points::field::Field;
use honeypot_client::board::BoardTask;
use honeypot_client::*;
use honeypot_ui::i18n::tr;
use honeypot_view::review::{Answering, Panel, Reads, Review, Selected, Writing, answers};
use honeypot_view::review_comments::ReviewComments;

mod code_pane;
mod column;
mod decide;
mod drafts;
mod foot;
mod judge;
mod line;
mod panels;
mod reads;
mod request;
mod screen;

pub(super) use code_pane::whole;
use decide::Asked;
pub use decide::choose;
pub(super) use decide::{key_approve, press_corrections};
pub(super) use judge::{key_bindings, on_keys};
pub(super) use line::{FILE_HEAD, slim_line};
pub use panels::open_line;
pub use reads::follow;
pub(super) use screen::{render, waiting};

/// A diff read for a request, or on its way (`None`).
type RequestDiff = (Vec<RequestCode>, Option<ClientResult<DiffData>>);

/// The review of one task, and what the human is doing in it.
pub(super) struct Guided {
    task: TaskId,
    execution: ExecutionId,
    guide: ReviewGuide,
    pub(super) writing: Writing,
    /// The code the human sees: what it became since is not in it.
    code: ReviewCode,
    documents: BTreeMap<String, u32>,
    diffs: Vec<RequestDiff>,
    /// What the changes on screen are of.
    shown: Option<Reads>,
    /// Where the human was in the code read before.
    places: Vec<(Reads, ReadPlace)>,
    /// The notes being written, one per request.
    notes: HashMap<u64, Field>,
    /// The draft is on its way to the service.
    saving: bool,
    /// The decision that waits for the draft, or for an opinion, to be in.
    held: Option<Asked>,
    /// The decision on its way.
    sending: bool,
    /// The service said no.
    refused: Option<(Asked, ClientError)>,
    /// The code read and shown since a refusal said that it changed.
    since: Option<ReviewCode>,
    /// Somebody answered the review elsewhere.
    over: bool,
    /// What to do once the guide is read again.
    next: Option<Next>,
}

/// What a button of a refusal asked for, once the review is read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Next {
    Choose {
        closes: bool,
    },
    TakeOther,
    KeepMine,
    Look,
    /// The code of an answer is an old one: the one of now is shown under the refusal.
    Fresh,
}

pub(super) struct GuidedState {
    /// The message of the corrections.
    message: Entity<TextareaState>,
    pub(super) open: Option<Guided>,
    /// The reviews left with something begun, without their diffs.
    left: HashMap<TaskId, Guided>,
    /// This task has no guide: the review without it.
    plain: Option<TaskId>,
    /// Goes up at each reading: an older answer is dropped.
    ticket: u64,
    reading: bool,
    read_at: Option<Instant>,
    read_for: Option<BoardTask>,
    /// Read again at once.
    stale: bool,
    /// A save of the draft is planned.
    planned: bool,
    /// The open request is brought on screen.
    pub(super) reveal: bool,
    /// The words of the agent that reviewed are unfolded.
    verdict: bool,
    /// An approval given elsewhere left points open: the choices show once the guide is read.
    choose: Option<Panel>,
    pub(super) scroll: ScrollHandle,
}

impl GuidedState {
    pub(super) fn new(window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 6)
                .placeholder(tr("ui.review.message"))
        });
        cx.subscribe_in(&message, window, |_, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        })
        .detach();
        Self {
            message,
            open: None,
            left: HashMap::new(),
            plain: None,
            ticket: 0,
            reading: false,
            read_at: None,
            read_for: None,
            stale: false,
            planned: false,
            reveal: false,
            verdict: false,
            choose: None,
            scroll: ScrollHandle::new(),
        }
    }

    /// The same state for another language.
    pub(super) fn rebuilt(&mut self, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let mut left = std::mem::take(&mut self.left);
        if let Some(open) = self.open.take() {
            left.insert(open.task.clone(), open);
        }
        // Their fields speak the language of before.
        for guided in left.values_mut() {
            guided.rebuild_notes(window, cx);
        }
        Self {
            left,
            ..Self::new(window, cx)
        }
    }

    /// The review on screen is about to be another one.
    fn leave(&mut self) {
        if let Some(mut open) = self.open.take() {
            // The code is read again when the human comes back.
            (open.diffs, open.shown) = (Vec::new(), None);
            if open.saving || open.sending || open.writing.is_begun() {
                self.left.insert(open.task.clone(), open);
            }
        }
        (self.plain, self.read_at, self.read_for) = (None, None, None);
        (self.reading, self.stale) = (false, true);
        (self.verdict, self.choose) = (false, None);
        self.ticket += 1;
    }

    /// The diff of the run changed: what is shown of it is worked out again.
    pub(super) fn code_moved(&mut self) {
        if let Some(open) = self.open.as_mut()
            && matches!(open.shown, Some(Reads::Files(_)))
        {
            open.shown = None;
        }
    }

    /// The changes on screen are those of the whole run.
    pub(super) fn shows_run(&self) -> bool {
        let shown = self.open.as_ref().map(|open| open.shown.as_ref());
        shown.is_none_or(|shown| shown == Some(&Reads::Run))
    }

    /// Neither this review nor the one without a guide is known yet.
    pub(super) fn is_waiting(&self, task: &TaskId) -> bool {
        self.open.is_none() && self.plain.as_ref() != Some(task)
    }
}

impl Guided {
    /// What the view reads. `None`: the task left the Board.
    fn review<'a>(&'a self, shell: &'a Shell, narrow: bool) -> Option<Review<'a>> {
        let old = shell.review.review.as_deref();
        let old = old.filter(|old| old.task == self.task);
        Some(Review {
            guide: &self.guide,
            task: shell.store.board_task(&self.task)?,
            writing: &self.writing,
            code: Some(&self.code),
            verdict: old.and_then(|old| old.verdict.as_ref()),
            documents: &self.documents,
            rollback: old.is_some_and(|old| old.rollback.is_some()),
            narrow,
            now: Timestamp::now(),
        })
    }

    /// The version of the code the opinions and the decisions are about.
    fn seen(&self) -> Option<String> {
        self.code.revision.clone()
    }

    /// The note of the open request.
    fn note(&mut self) -> Option<&mut Field> {
        let Some(Selected::Request(point)) = self.writing.selected else {
            return None;
        };
        self.notes.get_mut(&point)
    }

    /// What is typed in the notes goes with the rest.
    fn pull_notes(&mut self, cx: &App) {
        for (point, field) in &self.notes {
            if self.writing.note(*point).is_some() {
                let typed = field.text(cx);
                self.writing.type_note(*point, &typed);
            }
        }
    }

    /// The same notes, with their pictures, in fields of the language of now.
    fn rebuild_notes(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        let placeholder = tr("ui.points.redo.text");
        for field in self.notes.values_mut() {
            let (text, files) = (field.text(cx), field.added());
            *field = judge::note_field(&text, &placeholder, window, cx);
            field.restore(files, cx);
        }
    }
}

impl ReviewState {
    pub(super) fn is_guided(&self) -> bool {
        self.guided.open.is_some()
    }

    /// Takes in what the fields of the screen hold.
    pub(super) fn pull(&mut self, cx: &App) {
        let Some(open) = self.guided.open.as_mut() else {
            return;
        };
        open.writing.message = self.guided.message.read(cx).value().to_string();
        if open.writing.comments != self.comments.list {
            open.writing.comments = self.comments.list.clone();
        }
        open.pull_notes(cx);
    }

    /// Changes what is written, then shows it in the fields.
    fn rewrite(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Shell>,
        change: impl FnOnce(&mut Writing),
    ) {
        self.pull(cx);
        if let Some(open) = self.guided.open.as_mut() {
            change(&mut open.writing);
        }
        self.push(window, cx);
    }

    /// Shows what is written in the fields of the screen.
    fn push(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        let Some(open) = self.guided.open.as_ref() else {
            return;
        };
        let message = open.writing.message.clone();
        if self.comments.list != open.writing.comments {
            self.comments.list = open.writing.comments.clone();
            self.place_notes();
        }
        self.guided.message.update(cx, |input, cx| {
            if input.value() != message {
                super::comments::put_text(input, message, window, cx);
            }
        });
    }

    /// The review on screen is about to be another one: what is written stays.
    pub(super) fn leave_guided(&mut self, cx: &App) {
        self.pull(cx);
        self.guided.leave();
        self.changes.one_column = false;
    }

    /// Shows at once what was known of a review the human comes back to; it is read again after.
    pub(super) fn restore_guided(
        &mut self,
        task: &TaskId,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        let Some(mut open) = self.guided.left.remove(task) else {
            return;
        };
        (open.refused, open.next, open.held) = (None, None, None);
        open.since = None;
        open.writing.panel = None;
        // The changes on screen were those of another review.
        open.shown = None;
        self.guided.open = Some(open);
        self.guided.reveal = true;
        self.push(window, cx);
    }

    /// What is written on the guided review of `task`, for an answer given elsewhere.
    pub(super) fn guided_words<'a>(
        &'a self,
        task: &TaskId,
        cx: &App,
    ) -> Option<(&'a ReviewComments, String)> {
        let open = self.guided.open.as_ref().filter(|open| &open.task == task);
        if open.is_some() {
            let message = self.guided.message.read(cx).value().to_string();
            return Some((&self.comments.list, message));
        }
        let left = self.guided.left.get(task)?;
        Some((&left.writing.comments, left.writing.message.clone()))
    }

    /// The review was answered: nothing written for it is left.
    pub(super) fn forget_guided(
        &mut self,
        task: &TaskId,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        self.guided.left.remove(task);
        if self.guided.open.as_ref().is_some_and(|o| &o.task == task) {
            self.guided.open = None;
            self.guided.stale = true;
            let message = self.guided.message.clone();
            message.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }
}

/// Changes what the human is doing, and draws it.
fn change(shell: &mut Shell, cx: &mut Context<Shell>, act: impl FnOnce(&mut Guided)) {
    if let Some(open) = shell.review.guided.open.as_mut() {
        act(open);
    }
    cx.notify();
}

/// Opens a request, or a part of the rest of the code.
fn select(shell: &mut Shell, selected: Selected, cx: &mut Context<Shell>) {
    shell.review.keep_comment(cx);
    shell.review.pull(cx);
    shell.review.guided.reveal = true;
    change(shell, cx, |open| open.writing.select(selected));
}

/// This point, or the whole code.
fn show_whole(shell: &mut Shell, whole: bool, cx: &mut Context<Shell>) {
    shell.review.keep_comment(cx);
    change(shell, cx, |open| open.writing.whole = whole);
}

/// Closes what is open over the review. `false`: nothing was.
pub(super) fn close(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    if shell.review.is_guided() && std::mem::take(&mut shell.review.confirm_rollback) {
        cx.notify();
        return true;
    }
    if shell.review.is_guided() && std::mem::take(&mut shell.review.confirm_override) {
        cx.notify();
        return true;
    }
    shell.review.pull(cx);
    let Some(open) = shell.review.guided.open.as_mut() else {
        return false;
    };
    // Once it left, the answer is not taken back from here.
    if open.sending {
        return true;
    }
    let held = open.held.take().is_some();
    let note = match open.writing.selected {
        Some(Selected::Request(point)) if open.writing.note(point).is_some() => Some(point),
        _ => None,
    };
    if open.refused.take().is_some() || open.writing.panel.take().is_some() {
        // Closed.
    } else if let Some(point) = note {
        open.writing.close_note(point);
        open.notes.remove(&point);
    } else if !held {
        return false;
    }
    shell.review.focus.focus(window, cx);
    cx.notify();
    true
}

/// Whether the human can answer: the review on the screen still waits, and no decision is on its
/// way.
fn can_answer(shell: &Shell, open: &Guided) -> bool {
    let pending = pending_request(shell, &open.task);
    !open.over && !open.sending && answers(&open.guide, pending.as_ref())
}

fn answering(asked: Asked) -> Answering {
    match asked {
        Asked::Approve { .. } => Answering::Approve,
        Asked::Corrections => Answering::Corrections,
        Asked::Close => Answering::Close,
    }
}
