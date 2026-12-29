//! The pass through what waits for the human (docs/UX-SPEC.md, B5): which request comes next,
//! where it stands, and what became of each. The items keep their place for the whole visit; what
//! arrives meanwhile waits aside until the human takes it in.
//!
//! Nothing here answers a request: the screen sends the answers, and says what the service did.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody};
use honeypot_core::{ExecutionId, RequestId, TaskId};
use jiff::Timestamp;

use crate::board::{Board, needs_you};
use crate::viewmodel::quick_review_of;

/// What a visit goes through, told apart from every other for as long as it lasts.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Key {
    Request {
        run: ExecutionId,
        request: RequestId,
    },
    /// A stopped or finished run that asks nothing by itself.
    Recovery {
        task: TaskId,
        run: Option<ExecutionId>,
    },
}

impl Key {
    pub fn of(decision: &Decision) -> Self {
        Self::Request {
            run: decision.execution.clone(),
            request: decision.id.clone(),
        }
    }

    pub fn recovery(task: &BoardTask) -> Self {
        Self::Recovery {
            task: task.id.clone(),
            run: task.latest_execution.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Waiting,
    /// Passed: still open, seen again when the human asks for it.
    Deferred,
    /// The answer left; the service has not confirmed it.
    Sending,
    Handled,
    /// Answered from another place, or no longer asked.
    Elsewhere,
}

impl State {
    /// Nothing is left to do about it.
    fn is_settled(self) -> bool {
        matches!(self, Self::Handled | Self::Elsewhere)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub key: Key,
    pub task: TaskId,
    pub state: State,
    /// Settled, and gone from the service too: the same key seen again is a new request.
    gone: bool,
}

impl Item {
    fn new(key: Key, task: TaskId) -> Self {
        Self {
            key,
            task,
            state: State::Waiting,
            gone: false,
        }
    }
}

/// "Task 2 of 8 · request 1 of 3", counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Position {
    pub task: usize,
    pub tasks: usize,
    pub request: usize,
    pub requests: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub handled: usize,
    pub deferred: usize,
    pub elsewhere: usize,
    /// Arrived during the visit, and not taken in.
    pub new: usize,
    /// Not seen yet, the one on screen included.
    pub left: usize,
}

/// The requests of a task the human must answer, in the order of the Board: the overdue ones, then
/// the oldest.
pub fn requests_of<'a>(task: &TaskId, inbox: &'a [Decision], now: Timestamp) -> Vec<&'a Decision> {
    ordered_requests(inbox.iter().filter(|d| &d.task == task), now)
}

pub(crate) fn ordered_requests<'a>(
    asked: impl Iterator<Item = &'a Decision>,
    now: Timestamp,
) -> Vec<&'a Decision> {
    let mut yours: Vec<_> = asked.filter(|d| needs_you(d, now)).collect();
    yours.sort_by_key(|d| (!d.overdue, Reverse(d.minutes_ago)));
    let told = told_elsewhere(yours.iter().copied());
    yours.retain(|d| !told.contains(&d.id));
    yours
}

/// The last reviews of a task that another card already tells. Several agents of one task may
/// each wait for the same thing: the human looks at the work of the task, then closes it, once.
/// The latest review speaks for them all. One that a reviewer blocks keeps its own card.
pub fn told_elsewhere<'a>(asked: impl Iterator<Item = &'a Decision>) -> BTreeSet<RequestId> {
    let mut latest: BTreeMap<&TaskId, &Decision> = BTreeMap::new();
    let mut told = BTreeSet::new();
    for one in asked.filter(|d| ends_quietly(d)) {
        let Some(other) = latest.insert(&one.task, one) else {
            continue;
        };
        let (kept, left) = match one.minutes_ago <= other.minutes_ago {
            true => (one, other),
            false => (other, one),
        };
        latest.insert(&one.task, kept);
        told.insert(left.id.clone());
    }
    told
}

/// A review that ends its run, and that nobody blocks.
fn ends_quietly(decision: &Decision) -> bool {
    let ends = matches!(
        decision.body,
        DecisionBody::DiffReview {
            last_step: true,
            ..
        }
    );
    ends && quick_review_of(&decision.body).is_some_and(|rule| !rule.is_blocked())
}

/// What the tasks of "Your turn" ask, in the order of `board`: each request, or the task itself
/// when it stopped without a request.
pub fn pending(board: &Board, inbox: &[Decision], now: Timestamp) -> Vec<Item> {
    let mut items = Vec::new();
    for row in &board.your_turn {
        let task = &row.task;
        let requests = requests_of(&task.id, inbox, now);
        if requests.is_empty() {
            items.push(Item::new(Key::recovery(task), task.id.clone()));
        }
        for decision in requests {
            items.push(Item::new(Key::of(decision), task.id.clone()));
        }
    }
    items
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Queue {
    items: Vec<Item>,
    /// The item on screen; `None` once every other was seen.
    current: Option<usize>,
    arrivals: Vec<Item>,
}

impl Queue {
    pub fn new(items: Vec<Item>) -> Self {
        let current = (!items.is_empty()).then_some(0);
        Self {
            items,
            current,
            arrivals: Vec::new(),
        }
    }

    pub fn current(&self) -> Option<&Item> {
        self.items.get(self.current?)
    }

    /// The item that carries this request, the last one when it came back.
    pub fn key_of(&self, request: &RequestId) -> Option<&Key> {
        let mut keys = self.items.iter().rev().map(|item| &item.key);
        keys.find(|key| matches!(key, Key::Request { request: id, .. } if id == request))
    }

    pub fn is_current(&self, key: &Key) -> bool {
        self.current().is_some_and(|item| &item.key == key)
    }

    /// The last one: a request that came back counts, not its first time.
    fn find(&mut self, key: &Key) -> Option<&mut Item> {
        self.items.iter_mut().rev().find(|item| &item.key == key)
    }

    /// Where the current item stands. A task counts once, however many requests it has.
    pub fn position(&self) -> Option<Position> {
        let at = self.current?;
        let task = &self.items.get(at)?.task;
        let mut tasks: Vec<&TaskId> = Vec::new();
        for item in &self.items {
            if !tasks.contains(&&item.task) {
                tasks.push(&item.task);
            }
        }
        let same = |items: &[Item]| items.iter().filter(|item| &item.task == task).count();
        Some(Position {
            task: tasks.iter().position(|id| *id == task)? + 1,
            tasks: tasks.len(),
            request: same(&self.items[..=at]),
            requests: same(&self.items),
        })
    }

    pub fn counts(&self) -> Counts {
        let mut counts = Counts {
            new: self.arrivals.len(),
            ..Counts::default()
        };
        for item in &self.items {
            match item.state {
                State::Waiting | State::Sending => counts.left += 1,
                State::Deferred => counts.deferred += 1,
                State::Handled => counts.handled += 1,
                State::Elsewhere => counts.elsewhere += 1,
            }
        }
        counts
    }

    /// Reads again what waits. `visible`: what the filter of the Board shows, for the arrivals.
    /// `open`: everything still asked, whatever the filter. The item on screen never changes: when
    /// it was answered elsewhere it says so, and the human goes on.
    pub fn sync(&mut self, visible: Vec<Item>, open: &[Item]) {
        for item in &mut self.items {
            let asked = open.iter().any(|other| other.key == item.key);
            if asked || item.state == State::Sending {
                continue;
            }
            if !item.state.is_settled() {
                item.state = State::Elsewhere;
            }
            item.gone = true;
        }
        self.arrivals
            .retain(|new| open.iter().any(|other| other.key == new.key));
        for new in visible {
            let known = self.items.iter().any(|i| i.key == new.key && !i.gone)
                || self.arrivals.iter().any(|i| i.key == new.key);
            if !known {
                self.arrivals.push(new);
            }
        }
    }

    /// The answer to `key` left. `false`: one is already on its way, or it is settled.
    pub fn send(&mut self, key: &Key) -> bool {
        match self.find(key) {
            Some(item) if matches!(item.state, State::Waiting | State::Deferred) => {
                item.state = State::Sending;
                true
            }
            _ => false,
        }
    }

    /// The service refused the answer or did not reply: the request is still there.
    pub fn failed(&mut self, key: &Key) {
        if let Some(item) = self.find(key).filter(|i| i.state == State::Sending) {
            item.state = State::Waiting;
        }
    }

    /// The service took the answer: the next item comes when this one was on screen. Tells whether
    /// the screen changed.
    pub fn confirmed(&mut self, key: &Key) -> bool {
        let current = self.is_current(key);
        let Some(item) = self.find(key) else {
            return false;
        };
        item.state = State::Handled;
        if current {
            self.next();
        }
        current
    }

    /// The service says that nobody waits for this answer any more. The item stays on screen, for
    /// the human to read that their answer was not used.
    pub fn answered_elsewhere(&mut self, key: &Key) {
        if let Some(item) = self.find(key) {
            item.state = State::Elsewhere;
        }
    }

    /// Puts the current item at the end of the visit. Not while its answer is on its way.
    pub fn pass(&mut self) -> bool {
        let Some(item) = self.current.and_then(|at| self.items.get_mut(at)) else {
            return false;
        };
        match item.state {
            State::Sending => return false,
            State::Waiting => item.state = State::Deferred,
            _ => {}
        }
        self.next();
        true
    }

    /// The first item not seen yet. The passed ones do not come back by themselves, or the visit
    /// would never end.
    fn next(&mut self) {
        self.current = self
            .items
            .iter()
            .position(|item| matches!(item.state, State::Waiting | State::Sending));
    }

    /// Shows the passed items again, once each.
    pub fn revisit(&mut self) {
        for item in &mut self.items {
            if item.state == State::Deferred {
                item.state = State::Waiting;
            }
        }
        if self.current.is_none() {
            self.next();
        }
    }

    /// Takes the arrivals in, at the end. The item on screen stays.
    pub fn take_arrivals(&mut self) {
        self.items.append(&mut self.arrivals);
        if self.current.is_none() {
            self.next();
        }
    }

    /// The task to come back to on the Board: `seen` when it is still in the list, else the
    /// nearest one of the visit that is, below first.
    pub fn nearest(&self, seen: &TaskId, listed: &[TaskId]) -> Option<TaskId> {
        if listed.contains(seen) {
            return Some(seen.clone());
        }
        let at = self.items.iter().position(|item| &item.task == seen)?;
        let below = self.items[at..].iter();
        let above = self.items[..at].iter().rev();
        below
            .chain(above)
            .map(|item| &item.task)
            .find(|task| listed.contains(task))
            .cloned()
    }
}

#[cfg(test)]
mod tests;
