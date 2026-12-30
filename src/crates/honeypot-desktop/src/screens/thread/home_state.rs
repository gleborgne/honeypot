//! What the first page of a task knows of its logbook, of the questions of its documents, of the
//! notes of the human and of the files left out; and the gestures on their way.

use std::collections::{HashMap, HashSet};

use gpui_kit::component::input::InputState;
use gpui_kit::*;
use honeypot_core::batch::BatchId;
use honeypot_core::{PrivateNote, TaskId};

use super::logbook_edit::NoteEdit;
use crate::app::Shell;
use crate::screens::{cut_notice, task_filter};
use honeypot_client::logbook::Logbook;
use honeypot_client::results::TaskQuestion;
use honeypot_client::{ClientError, ClientResult, ServiceClient};
use honeypot_ui::components::*;
use honeypot_ui::i18n::tr;
use honeypot_ui::theme::{self, c};
use honeypot_view::board::Row;
use honeypot_view::thread::{self as model, Line, LogbookView, Standing, Waits};

/// A gesture that asks something of the service: one at a time for each of these.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Key {
    Save(BatchId),
    Redo(BatchId),
    Orphan(String),
    Note(String),
    Concierge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Step {
    Busy,
    Failed(SharedString),
}

/// The parts of the column the human unfolds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Part {
    StepsDone,
    StepsToDo,
    Notes,
    Criteria,
}

#[derive(Default)]
pub(super) struct HomeData {
    pub(super) request_folds: super::request_card::Folds,
    pub(super) book: Logbook,
    pub(super) questions: Vec<TaskQuestion>,
    pub(super) private: Vec<PrivateNote>,
    pub(super) orphans: Vec<String>,
    /// The file just published, until another gesture: its document is one click away.
    pub(super) published: Option<String>,
    /// Cards the human opened or folded.
    pub(super) folds: HashMap<BatchId, bool>,
    /// A card of the logbook to bring on screen at the next draw.
    pub(super) reveal: Option<BatchId>,
    /// Only the logbook shows in the conversation.
    pub(super) only: bool,
    pub(super) open: HashSet<Part>,
    /// The corrections being written, by card: opening one never drops another.
    pub(super) edits: HashMap<BatchId, NoteEdit>,
    /// "Writing it again will erase your correction" shows on this card.
    pub(super) confirm: Option<BatchId>,
    pub(super) steps: HashMap<Key, Step>,
}

impl HomeData {
    pub(super) fn is_busy(&self, key: &Key) -> bool {
        self.steps.get(key) == Some(&Step::Busy)
    }

    pub(super) fn toggle(&mut self, part: Part) {
        if !self.open.remove(&part) {
            self.open.insert(part);
        }
    }
}

/// Gives a field its hint in the language of now. Its words stay.
pub(super) fn say_hint(field: &Entity<InputState>, key: &str, window: &mut Window, cx: &mut App) {
    field.update(cx, |field, cx| field.set_placeholder(tr(key), window, cx));
}

/// An older service knows nothing of these: the page then shows less, not an error.
pub(super) fn known<T: Default>(shell: &mut Shell, read: ClientResult<T>) -> Option<T> {
    match read {
        Err(ClientError::NotFound(_)) => Some(T::default()),
        read => shell.store.keep(read),
    }
}

/// Reads all of it for the open task. Through the cache: it never waits.
pub(super) fn read(shell: &mut Shell, client: &dyn ServiceClient, task: &TaskId) {
    if let Some(book) = known(shell, client.logbook(task)) {
        shell.thread.home_mut().book = book;
    }
    if let Some(questions) = known(shell, client.task_questions(task)) {
        shell.thread.home_mut().questions = questions;
    }
    if let Some(notes) = known(shell, client.private_notes(task)) {
        shell.thread.home_mut().private = notes;
    }
    if let Some(orphans) = known(shell, client.orphans(task, None)) {
        shell.thread.home_mut().orphans = orphans;
    }
}

/// Asks the service of the open task, off the UI thread. The key says it on the button meanwhile,
/// and why it failed after; `done` runs only when it worked.
pub(super) fn ask<T: Send + 'static>(
    shell: &mut Shell,
    key: Key,
    window: &mut Window,
    cx: &mut Context<Shell>,
    job: impl FnOnce(&dyn ServiceClient, &TaskId) -> ClientResult<T> + Send + 'static,
    done: impl FnOnce(&mut Shell, &TaskId, T, &mut Window, &mut Context<Shell>) + 'static,
) {
    let Some(task) = shell.thread.task.clone() else {
        return;
    };
    let home = shell.thread.home_mut();
    if home.is_busy(&key) {
        return;
    }
    home.steps.insert(key.clone(), Step::Busy);
    home.published = None;
    let asked = task.clone();
    shell.call_to(
        shell.machine_of(&task),
        window,
        cx,
        move |client| Ok(job(client, &asked)),
        move |shell, result, window, cx| {
            let failed = match result {
                Ok(value) => {
                    done(shell, &task, value, window, cx);
                    None
                }
                Err(ClientError::Loading) => Some(tr("ui.sent.no_reply")),
                Err(error) => Some(error.to_string().into()),
            };
            if let Some(home) = shell.thread.home_of(&task) {
                match failed {
                    Some(why) => home.steps.insert(key, Step::Failed(why)),
                    None => home.steps.remove(&key),
                };
            }
            cx.notify();
        },
    );
    cx.notify();
}

/// Why the last try failed, above the button that tries again.
pub(super) fn failed_line(shell: &Shell, key: &Key) -> Option<Div> {
    let Some(Step::Failed(why)) = shell.thread.home().steps.get(key) else {
        return None;
    };
    Some(
        div()
            .flex()
            .items_start()
            .gap_2()
            .text_size(theme::text_secondary())
            .text_color(c(theme::DANGER))
            .child(div().flex_none().mt(px(2.)).child(icon_colored(
                AppIcon::CircleAlert,
                ICON_SMALL,
                theme::DANGER,
            )))
            .child(div().min_w_0().child(why.clone())),
    )
}

/// "Saving…", with its loader.
pub(super) fn busy_line(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .min_h(px(28.))
        .text_size(theme::text_secondary())
        .text_color(c(theme::TEXT_STRONG_MUTED))
        .child(div().text_color(c(theme::RUNNING)).child(spinner(id)))
        .child(text.into())
}

/// All the texts of one draw, made together from the same instant.
pub(super) struct Told {
    pub(super) request: Option<honeypot_view::thread::request_standing::RequestStanding>,
    pub(super) logbook: LogbookView,
    pub(super) standing: Option<Standing>,
    pub(super) waits: Waits,
    pub(super) lines: Vec<Line>,
}

/// `f` with what the page knows of the open task.
pub(super) fn with_page<T>(shell: &Shell, row: &Row, f: impl FnOnce(&model::Page<'_>) -> T) -> T {
    let scene = task_filter::scene(shell);
    let st = &shell.thread;
    let home = st.home();
    f(&model::Page {
        row,
        scene: &scene,
        logbook: &home.book,
        thread: &st.thread,
        runs: &st.runs,
        documents: &st.documents,
        questions: &home.questions,
        cut: cut_notice::open_cut(shell).map(|known| known.at),
    })
}

fn conversation(shell: &Shell, row: &Row, page: &model::Page<'_>) -> (model::HomeTalk, Waits) {
    let blocks = if shell.thread.ready {
        model::blocks(page.thread, page.runs, page.scene.now)
    } else {
        Vec::new()
    };
    let talk = model::home_talk(blocks, &shell.store.inbox, &row.task.id);
    let waits = crate::prefs::visible_requests(model::waits(page, &talk));
    (talk, waits)
}

/// Other tabs need the actionable cards without building the Home timeline and logbook.
pub(super) fn summary_waits(shell: &Shell, row: &Row) -> Waits {
    with_page(shell, row, |page| conversation(shell, row, page).1)
}

/// Before the conversation arrived, only what waits is told: half of the rest would be wrong.
pub(super) fn told(shell: &Shell, row: &Row) -> Told {
    let ready = shell.thread.ready;
    with_page(shell, row, |page| {
        let (mut talk, waits) = conversation(shell, row, page);
        if !ready {
            return Told {
                logbook: LogbookView::default(),
                standing: None,
                request: None,
                waits,
                lines: Vec::new(),
            };
        }
        let said = std::mem::take(&mut talk.said);
        Told {
            logbook: model::logbook(page),
            standing: model::standing(page),
            request: model::request_standing::request_standing(page, &waits),
            waits,
            lines: model::timeline(page, said, shell.thread.home().only),
        }
    })
}
