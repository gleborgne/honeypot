//! The groups of the Board, their rows and their order.

use honeypot_core::{ProjectId, TaskId};
use jiff::Timestamp;
use std::collections::HashMap;

use super::Scene;
use super::row::{is_finished, row};
use super::scene::{came_back, over_at, waits_to_be_closed};
use crate::viewmodel;
use honeypot_client::board::BoardTask;
use honeypot_client::{Decision, DecisionBody, Links, TaskCard};
use honeypot_i18n::{tr, trf, trn};

/// The groups, in display order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Group {
    /// The task needs the human to go on.
    YourTurn,
    /// Kept at hand by the human. Only a place on the Board: the group of a [`Row`] stays the
    /// one its state gives.
    Pinned,
    Moving,
    /// Started or planned, but nothing works on it now.
    Waiting,
    /// Not started, and the proposals of the agents.
    Later,
    /// Put aside by the human, for some hours or until they act on it.
    Snoozed,
    /// Done or cancelled by the human, whatever the day.
    Finished,
    /// Closed by the human (§8): put away, to reopen or to delete.
    Closed,
}

impl Group {
    pub const ALL: [Self; 8] = [
        Self::YourTurn,
        Self::Pinned,
        Self::Moving,
        Self::Waiting,
        Self::Later,
        Self::Snoozed,
        Self::Finished,
        Self::Closed,
    ];

    pub fn title_key(self) -> &'static str {
        match self {
            Self::YourTurn => "ui.board.group.your_turn",
            Self::Pinned => "ui.board.group.pinned",
            Self::Moving => "ui.board.group.moving",
            Self::Waiting => "ui.board.group.waiting",
            Self::Later => "ui.board.group.later",
            Self::Snoozed => "ui.board.group.snoozed",
            Self::Finished => "ui.board.group.finished",
            Self::Closed => "ui.board.group.closed",
        }
    }
}

/// How the sentence of a row reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    /// Something is wrong: a stuck or failed task.
    Alert,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub task: BoardTask,
    pub group: Group,
    /// The request the human answers first. In [`Group::YourTurn`]; with [`Scene::board`] also
    /// in [`Group::Moving`], when the agents go on meanwhile.
    pub decision: Option<Decision>,
    /// Requests waiting after `decision`. The screens show [`Row::others_to_decide`].
    pub more: usize,
    pub sentence: String,
    pub tone: Tone,
    /// Its work is already in the main branch: only the human can say that it is over.
    pub landed: bool,
    /// Part done, 0 to 1.
    pub done: f32,
    /// The progress in words: `≈ 55 %`, "step 2 of 5", "not started".
    pub progress: String,
    /// Since when, at what time for a finished task, or how long ago a draft was written.
    pub when: String,
}

impl Row {
    /// Nothing is left to do in it, put aside or not.
    pub fn is_over(&self) -> bool {
        match self.group {
            Group::Finished | Group::Closed => true,
            Group::Snoozed => {
                is_finished(&self.task) && !came_back(&self.task) && self.decision.is_none()
            }
            _ => false,
        }
    }

    /// All that is asked, as the page of the task counts it: the requests, and the questions only
    /// a document asks.
    pub fn to_decide(&self) -> usize {
        usize::from(
            self.decision.is_some()
                && super::synthesis::reading(&self.task, self.decision.as_ref()).is_none(),
        ) + self.others_to_decide()
    }

    /// The same without `decision`.
    pub fn others_to_decide(&self) -> usize {
        self.more + self.task.glance.questions.count as usize
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board {
    pub your_turn: Vec<Row>,
    /// The pinned tasks, but those that ask the human something, are put aside or closed. One that
    /// only waits to be closed is here.
    pub pinned: Vec<Row>,
    pub moving: Vec<Row>,
    pub waiting: Vec<Row>,
    pub later: Vec<Row>,
    /// Tasks the agents propose, shown after `later`.
    pub proposals: Vec<Decision>,
    pub snoozed: Vec<Row>,
    pub finished: Vec<Row>,
    pub closed: Vec<Row>,
}

impl Board {
    pub fn rows(&self, group: Group) -> &[Row] {
        match group {
            Group::YourTurn => &self.your_turn,
            Group::Pinned => &self.pinned,
            Group::Moving => &self.moving,
            Group::Waiting => &self.waiting,
            Group::Later => &self.later,
            Group::Snoozed => &self.snoozed,
            Group::Finished => &self.finished,
            Group::Closed => &self.closed,
        }
    }

    /// Tasks started and not finished.
    pub fn open(&self) -> usize {
        let pinned = self.pinned.iter().filter(|row| is_open(row)).count();
        self.your_turn.len() + pinned + self.moving.len() + self.waiting.len()
    }

    /// The tasks counted by [`Board::open`] that cover this project.
    pub fn open_in(&self, project: &ProjectId) -> usize {
        let pinned = self.pinned.iter().filter(|row| is_open(row));
        let open = self.your_turn.iter().chain(pinned);
        open.chain(&self.moving)
            .chain(&self.waiting)
            .filter(|row| row.task.projects.contains(project))
            .count()
    }

    /// The Board without the group of the pinned tasks: each one is first in the group of its
    /// state.
    pub fn without_pins(mut self) -> Self {
        for row in std::mem::take(&mut self.pinned).into_iter().rev() {
            match row.group {
                Group::YourTurn => self.your_turn.insert(0, row),
                Group::Moving => self.moving.insert(0, row),
                Group::Waiting => self.waiting.insert(0, row),
                Group::Later => self.later.insert(0, row),
                _ => self.finished.insert(0, row),
            }
        }
        self
    }

    /// The group that shows this task: [`Group::Pinned`] for a pinned one.
    pub fn place_of(&self, task: &TaskId) -> Option<Group> {
        let holds = |group: &Group| self.rows(*group).iter().any(|row| &row.task.id == task);
        Group::ALL.into_iter().find(holds)
    }

    pub fn find(&self, task: &TaskId) -> Option<&Row> {
        Group::ALL
            .into_iter()
            .flat_map(|group| self.rows(group))
            .find(|row| &row.task.id == task)
    }

    /// The same in two parts: "3 tasks wait for you", then in small "of 13 in progress".
    pub fn heading(&self) -> (String, Option<String>) {
        match self.your_turn.len() {
            0 => (self.title(), None),
            yours => (
                trn("ui.tree.title.yours", yours),
                Some(trn("ui.board.title.of", self.open())),
            ),
        }
    }

    /// "13 tasks in progress, 3 wait for you".
    pub fn title(&self) -> String {
        let count = |key: &str, n: usize| trn(key, n).to_string();
        match (self.open(), self.your_turn.len()) {
            (0, _) => tr("ui.board.title.none"),
            (open, 0) => count("ui.board.title.open", open),
            (open, yours) => trf(
                "ui.board.title.both",
                &[
                    ("open", count("ui.board.title.open", open)),
                    ("yours", count("ui.board.title.yours", yours)),
                ],
            )
            .to_string(),
        }
    }
}

/// Started and not finished, wherever it is shown.
fn is_open(row: &Row) -> bool {
    matches!(row.group, Group::YourTurn | Group::Moving | Group::Waiting)
}

/// Is the task linked to one of these projects or groups?
fn is_linked(task: &BoardTask, only: &Links) -> bool {
    task.projects.iter().any(|p| only.projects.contains(p))
        || task.groups.iter().any(|g| only.groups.contains(g))
}

/// When a task is "your turn".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Turn {
    /// As soon as it asks something.
    Asked,
    /// When nothing goes on without the human.
    Held,
}

/// Everything the board shows, where a request always makes a task "your turn"; see
/// [`Scene::board`] for the other rule. `only`: the tasks linked to one of these.
pub fn board(
    tasks: &[BoardTask],
    cards: &[TaskCard],
    inbox: &[Decision],
    only: Option<&Links>,
    now: Timestamp,
) -> Board {
    let scene = Scene {
        tasks,
        cards,
        inbox,
        now,
    };
    board_by(&scene, Turn::Asked, only)
}

pub(super) fn board_by(scene: &Scene<'_>, turn: Turn, only: Option<&Links>) -> Board {
    // Match cards and decisions once for all rows, preserving inbox and first-card order.
    let mut cards = HashMap::with_capacity(scene.cards.len());
    for card in scene.cards {
        cards.entry(&card.id).or_insert(card);
    }
    let mut requests = HashMap::new();
    for decision in scene.inbox {
        requests
            .entry(&decision.task)
            .or_insert_with(Vec::new)
            .push(decision);
    }
    let mut board = Board::default();
    for task in scene.tasks {
        if only.is_some_and(|only| !is_linked(task, only)) {
            continue;
        }
        let card = cards.get(&task.id).copied();
        let asked = requests.get(&task.id).map_or(&[][..], Vec::as_slice);
        let row = row(task, scene, turn, card, asked);
        let pinned = task.pinned_at.is_some();
        let place = match row.group {
            // Nothing holds it up: the pin says that the human keeps it at hand.
            Group::YourTurn if pinned && waits_to_be_closed(&row) => Group::Pinned,
            Group::YourTurn | Group::Snoozed | Group::Closed => row.group,
            _ if pinned => Group::Pinned,
            _ => row.group,
        };
        match place {
            Group::YourTurn => board.your_turn.push(row),
            Group::Pinned => board.pinned.push(row),
            Group::Moving => board.moving.push(row),
            Group::Waiting => board.waiting.push(row),
            Group::Later => board.later.push(row),
            Group::Snoozed => board.snoozed.push(row),
            Group::Finished => board.finished.push(row),
            Group::Closed => board.closed.push(row),
        }
    }
    // Overdue first, then the longest wait, as the card says it.
    board.your_turn.sort_by_key(|row| {
        let since_change = viewmodel::seconds_since(row.task.updated_at, scene.now) / 60;
        let (overdue, minutes) = row.decision.as_ref().map_or((false, since_change), |d| {
            (d.overdue, u64::from(d.minutes_ago))
        });
        (!overdue, std::cmp::Reverse(minutes))
    });
    board.pinned.sort_by_key(|row| row.task.pinned_at);
    // The rows keep their place while the agents work: only a stuck task moves up.
    board
        .moving
        .sort_by_key(|row| (row.tone == Tone::Plain, row.task.created_at));
    board.waiting.sort_by_key(|row| row.task.created_at);
    board.later.sort_by_key(|row| {
        (
            row.task.todo_rank.unwrap_or(usize::MAX),
            row.task.created_at,
        )
    });
    board
        .finished
        .sort_by_key(|row| std::cmp::Reverse(over_at(&row.task)));
    board
        .snoozed
        .sort_by_key(|row| std::cmp::Reverse(row.task.snoozed_at));
    board
        .closed
        .sort_by_key(|row| std::cmp::Reverse(row.task.closed_at));
    board.proposals = scene
        .inbox
        .iter()
        .filter(|d| matches!(d.body, DecisionBody::TaskProposal { .. }))
        .filter(|d| only.is_none_or(|only| only.projects.contains(&d.project)))
        .cloned()
        .collect();
    board
}
