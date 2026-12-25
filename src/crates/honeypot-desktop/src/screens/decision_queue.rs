//! "Work through N tasks" (docs/UX-SPEC.md, B5): what waits for the human, one request at a time,
//! in the order of the Board. The order and the moves are in `honeypot_view::decision_queue`;
//! this keeps the visit, what it must put back on the way out, and tells it what became of the
//! answers. `page` draws it.
//!
//! A visit lasts while the human looks at the task, its details or its review: a bar brings them
//! back. Any other screen ends it. Leaving answers nothing.

use std::cell::Cell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;
use honeypot_core::{GroupId, ProjectId, TaskId};
use jiff::Timestamp;

use crate::app::{NavTarget, Route, Shell};
use crate::screens::{board, task_filter};
use honeypot_client::{ControlAction, Decision};
use honeypot_ui::i18n::tr;
use honeypot_ui::layers;
use honeypot_view::board::{self as shown_board, Group};
use honeypot_view::decision_queue::{Counts, Item, Key, Queue, State, pending};

mod page;

pub use page::{bar, render, summary};

/// The second half of a double click must not answer the request that just came.
const SETTLE: Duration = Duration::from_millis(400);

/// What limits the tasks of the Board: a project or a group, the words typed, and what was chosen
/// in the band of the news.
struct Filter {
    project: Option<ProjectId>,
    group: Option<GroupId>,
    words: String,
    news: Option<shown_board::Filter>,
}

impl Filter {
    fn of(shell: &Shell) -> Self {
        Self {
            project: shell.project.clone(),
            group: shell.group.clone(),
            words: shell.filter.query.clone(),
            news: shell.board.filter(),
        }
    }

    /// Changes places with the filter of the app. The field of the words does not follow.
    fn swap(&mut self, shell: &mut Shell) {
        std::mem::swap(&mut self.project, &mut shell.project);
        std::mem::swap(&mut self.group, &mut shell.group);
        std::mem::swap(&mut self.words, &mut shell.filter.query);
        shell.board.swap_filter(&mut self.news);
    }
}

struct Visit {
    queue: Queue,
    /// The filter and the open task of the start, put back at the end.
    filter: Filter,
    selected: Option<TaskId>,
    /// When the item on screen came.
    shown_at: Instant,
    /// The task of the last item seen: the Board comes back to it.
    seen: Option<TaskId>,
    /// The last request drawn: its card stays until the service confirms the answer.
    drawn: Option<Decision>,
}

pub struct DecisionQueueState {
    visit: Option<Visit>,
    /// What the last visit did, said on the Board until the human closes it.
    last: Option<Counts>,
    /// The title of the page: the keyboard goes there with each item, never on an answer.
    pub heading: FocusHandle,
    scroll: ScrollHandle,
    /// The card of the Board that takes the keyboard after a visit.
    pub back_on: Option<TaskId>,
    pub back_focus: FocusHandle,
    /// That card must still be brought into view.
    pub back_hidden: Rc<Cell<bool>>,
}

impl DecisionQueueState {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        Self {
            visit: None,
            last: None,
            heading: cx.focus_handle().tab_index(0).tab_stop(true),
            scroll: ScrollHandle::default(),
            back_on: None,
            back_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            back_hidden: Rc::default(),
        }
    }

    fn queue(&self) -> Option<&Queue> {
        self.visit.as_ref().map(|visit| &visit.queue)
    }

    fn queue_mut(&mut self) -> Option<&mut Queue> {
        self.visit.as_mut().map(|visit| &mut visit.queue)
    }

    pub fn is_open(&self) -> bool {
        self.visit.is_some()
    }

    fn current(&self) -> Option<&Item> {
        self.queue()?.current()
    }

    fn keep_shown(&mut self, decision: &Decision) {
        if let Some(visit) = self.visit.as_mut()
            && visit.drawn.as_ref() != Some(decision)
        {
            visit.drawn = Some(decision.clone());
        }
    }

    fn kept(&self, key: &Key) -> Option<Decision> {
        let drawn = self.visit.as_ref()?.drawn.as_ref();
        drawn.filter(|d| Key::of(d) == *key).cloned()
    }
}

/// The name of an item among the answers sent: the request, or the task that stopped.
fn sent_id(key: &Key) -> &str {
    match key {
        Key::Request { request, .. } => request.as_str(),
        Key::Recovery { task, .. } => task.as_str(),
    }
}

fn key_of(shell: &Shell, id: &str) -> Option<Key> {
    let queue = shell.queue.queue()?;
    if let Some(item) = queue.current().filter(|item| sent_id(&item.key) == id) {
        return Some(item.key.clone());
    }
    queue.key_of(&id.into()).cloned()
}

// ---------------------------------------------------------------- the visit

/// Starts a pass through what the Board shows in "Your turn".
pub fn start(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let items = pending(&board::visible(shell), &shell.store.inbox, Timestamp::now());
    if items.is_empty() {
        return;
    }
    shell.queue.last = None;
    shell.queue.visit = Some(Visit {
        seen: items.first().map(|item| item.task.clone()),
        queue: Queue::new(items),
        filter: Filter::of(shell),
        selected: shell.cockpit.selected.clone(),
        shown_at: Instant::now(),
        drawn: None,
    });
    shell.go(Route::Decisions, window, cx);
}

/// How many tasks a visit started now would go through. None is offered during a visit, nor in the
/// Configuration, where the project is the one being edited.
pub fn waiting(shell: &Shell) -> usize {
    if shell.queue.is_open() || NavTarget::of(&shell.route) == NavTarget::Config {
        return 0;
    }
    task_filter::filtered(shell).your_turn.len()
}

/// Another item is on screen: at its top, with the keyboard on its title.
fn shown(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(visit) = shell.queue.visit.as_mut() {
        visit.shown_at = Instant::now();
        if let Some(item) = visit.queue.current() {
            visit.seen = Some(item.task.clone());
        }
    }
    if shell.route == Route::Decisions {
        shell.queue.scroll.set_offset(Point::default());
        if crate::focus::overlay_open(shell, window, cx) {
            // Never the same button for another task: Enter would answer it.
            layers::come_back_to(&shell.queue.heading, window, cx);
        } else {
            shell.queue.heading.focus(window, cx);
        }
    }
    cx.notify();
}

/// The route is now the queue. Without a visit there is nothing to show: the page says so.
pub fn enter(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    sync(shell);
    shell.queue.heading.focus(window, cx);
}

/// Another screen is about to open: the ones about the task keep the visit, the others end it.
pub fn leaving(shell: &mut Shell, to: &Route, window: &mut Window, cx: &mut Context<Shell>) {
    let stays = matches!(
        to,
        Route::Decisions | Route::Thread | Route::Cockpit | Route::Review(_)
    );
    if stays || !shell.queue.is_open() {
        return;
    }
    sync(shell);
    let Some(visit) = shell.queue.visit.take() else {
        return;
    };
    if shell.filter.query != visit.filter.words {
        shell.filter.write(&visit.filter.words, window, cx);
    }
    (shell.project, shell.group) = (visit.filter.project, visit.filter.group);
    shell.board.set_filter(visit.filter.news);
    let counts = visit.queue.counts();
    if counts != Counts::default() {
        shell.queue.last = Some(counts);
    }
    let kept = |task: &TaskId| shell.store.board_task(task).is_some();
    if let Some(task) = visit.selected.filter(kept) {
        shell.cockpit.select(&task, &mut shell.store, window, cx);
    }
    let board = board::visible(shell);
    if *to != Route::Board || !board::is_open(shell, &board, Group::YourTurn) {
        return;
    }
    let listed: Vec<TaskId> = board
        .rows(Group::YourTurn)
        .iter()
        .map(|row| row.task.id.clone())
        .collect();
    let back = visit
        .seen
        .and_then(|seen| visit.queue.nearest(&seen, &listed));
    if back.is_some() {
        shell.queue.back_focus.focus(window, cx);
    }
    shell.queue.back_hidden.set(back.is_some());
    shell.queue.back_on = back;
}

fn pass(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if just_shown(shell) {
        return;
    }
    if shell.queue.queue_mut().is_some_and(Queue::pass) {
        shown(shell, window, cx);
    }
}

fn revisit(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(queue) = shell.queue.queue_mut() {
        queue.revisit();
    }
    shown(shell, window, cx);
}

/// Takes the new requests in. The item on screen stays, and so does the keyboard.
fn take_arrivals(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) {
    let Some(queue) = shell.queue.queue_mut() else {
        return;
    };
    let ended = queue.current().is_none();
    queue.take_arrivals();
    if ended {
        shown(shell, window, cx);
    } else {
        // The button that was pressed is gone.
        shell.queue.heading.focus(window, cx);
        cx.notify();
    }
}

/// Reads again what waits, in the filter of the visit.
pub fn sync(shell: &mut Shell) {
    let Some(mut visit) = shell.queue.visit.take() else {
        return;
    };
    let now = Timestamp::now();
    visit.filter.swap(shell);
    let visible = pending(&board::visible(shell), &shell.store.inbox, now);
    visit.filter.swap(shell);
    let all = task_filter::board_of(shell, None);
    let open = pending(&all, &shell.store.inbox, now);
    visit.queue.sync(visible, &open);
    shell.queue.visit = Some(visit);
}

// ---------------------------------------------------------------- the answers

/// `true` for a moment after an item came on the page.
pub fn just_shown(shell: &Shell) -> bool {
    let visit = shell.queue.visit.as_ref();
    shell.route == Route::Decisions && visit.is_some_and(|visit| visit.shown_at.elapsed() < SETTLE)
}

/// Is `id` the item of the visit on screen now?
pub fn shows(shell: &Shell, id: &str) -> bool {
    shell.route == Route::Decisions && holds(shell, id)
}

/// Is `id` the current item of the visit, whatever the screen?
pub fn holds(shell: &Shell, id: &str) -> bool {
    let current = shell.queue.current();
    current.is_some_and(|item| sent_id(&item.key) == id)
}

/// Back to the queue after an answer given on another screen. `false`: it was not about its item.
pub fn return_from(
    shell: &mut Shell,
    id: &str,
    window: &mut Window,
    cx: &mut Context<Shell>,
) -> bool {
    let ours = holds(shell, id);
    if ours {
        shell.review.from = None;
        shell.go(Route::Decisions, window, cx);
    }
    ours
}

pub fn sending(shell: &mut Shell, id: &str) {
    if let Some(key) = key_of(shell, id)
        && let Some(queue) = shell.queue.queue_mut()
    {
        queue.send(&key);
    }
}

pub fn failed(shell: &mut Shell, id: &str) {
    if let Some(key) = key_of(shell, id)
        && let Some(queue) = shell.queue.queue_mut()
    {
        queue.failed(&key);
    }
}

pub fn too_late(shell: &mut Shell, id: &str) {
    if let Some(key) = key_of(shell, id)
        && let Some(queue) = shell.queue.queue_mut()
    {
        queue.answered_elsewhere(&key);
    }
}

pub fn confirmed(shell: &mut Shell, id: &str, window: &mut Window, cx: &mut Context<Shell>) {
    if let Some(key) = key_of(shell, id)
        && let Some(queue) = shell.queue.queue_mut()
        && queue.confirmed(&key)
    {
        shown(shell, window, cx);
    }
}

/// Takes a stopped run up again, from its card.
pub fn resume(
    shell: &mut Shell,
    task: &TaskId,
    execution: &honeypot_core::ExecutionId,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    use crate::screens::decisions::sending;
    let words = tr("ui.board.act.resume");
    if !sending::start(shell, task.as_str(), words) {
        return;
    }
    let (id, execution) = (task.to_string(), execution.clone());
    shell.call_to(
        shell.machine_of(task),
        window,
        cx,
        move |client| Ok(client.control(&execution, ControlAction::Resume)),
        move |shell, result, window, cx| {
            let error = result.err();
            sending::finish(shell, &id, error.as_ref(), window, cx);
            // The task may stop again: nothing about this time must hold it back.
            if error.is_none() || !holds(shell, &id) {
                shell.decisions.forget_sent(&id);
            }
            if let Some(error) = error.filter(|_| !shows(shell, &id)) {
                shell.store.acted::<()>(Err(error));
            }
        },
    );
    cx.notify();
}

// ---------------------------------------------------------------- demos

/// `--screen queue…`: a visit in each of its states, reached by the same moves as by hand.
pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    use crate::screens::decisions::sending;
    use honeypot_client::{Answer, AnswerRequest};
    let answer = |shell: &Shell, id: &str| {
        let request = AnswerRequest::from(Answer::Reply("UTC".into()));
        let _ = shell.store.client.answer(&id.into(), request);
    };
    // The requests of the demo that a new one stands for, held back until the visit started.
    let new = ["queue-new", "queue-end"].contains(&name);
    let held: Vec<_> = if new {
        let inbox = &mut shell.store.inbox;
        inbox
            .extract_if(.., |d| d.id.as_str() == "req-plan")
            .collect()
    } else {
        Vec::new()
    };
    start(shell, window, cx);
    shell.store.inbox.extend(held);
    match name {
        // Four requests down: the permission, whose task asks twice.
        "queue-permission" => go_to(shell, "req-perm"),
        "queue-question" => go_to(shell, "req-question"),
        "queue-failure" => go_to(shell, "req-failure"),
        "queue-stopped" => go_to(shell, "t-perf"),
        "queue-sending" => {
            go_to(shell, "req-perm");
            sending::demo(shell, "req-perm", false);
        }
        "queue-failed" => {
            go_to(shell, "req-perm");
            sending::demo(shell, "req-perm", true);
        }
        "queue-elsewhere" => {
            go_to(shell, "req-question");
            answer(shell, "req-question");
            shell.store.refresh();
        }
        "queue-end" => {
            answer(shell, "req-question");
            while shell.queue.current().is_some() {
                let key = shell.queue.current().map(|item| item.key.clone());
                let Some((key, queue)) = key.zip(shell.queue.queue_mut()) else {
                    break;
                };
                if sent_id(&key).starts_with("t-") {
                    queue.send(&key);
                    queue.confirmed(&key);
                } else {
                    queue.pass();
                }
            }
            shell.store.refresh();
        }
        _ => {}
    }
    sync(shell);
    shown(shell, window, cx);
}

/// Passes until `id` is on screen.
fn go_to(shell: &mut Shell, id: &str) {
    while shell.queue.current().is_some() && !holds(shell, id) {
        let Some(queue) = shell.queue.queue_mut() else {
            return;
        };
        queue.pass();
    }
}

fn is_elsewhere(item: &Item) -> bool {
    item.state == State::Elsewhere
}
