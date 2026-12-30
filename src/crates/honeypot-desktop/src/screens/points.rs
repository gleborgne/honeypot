//! The points of a task: the numbered remarks of the human. Their tab in the page of the task,
//! the note written from anywhere, those to check on the Board, those a launch or a review takes
//! along. What they say comes from `honeypot_view::points`.

use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};

use gpui_kit::*;
use honeypot_core::{Relocated, TaskId};
use jiff::Timestamp;

use crate::app::{Route, Shell};
use crate::screens::pickers::Menu;
use crate::screens::thread;
use honeypot_client::ServiceClient;
use honeypot_client::board::BoardTask;
use honeypot_client::points::PointsRoute;
use honeypot_core::PrivatePoint;
use honeypot_ui::components::*;
use honeypot_ui::i18n::{tr, trn};
use honeypot_view::points::{self as model, Picture, PlaceWords, PointKey, Sight};
use honeypot_view::undo::Undo;

mod across;
mod band;
mod demo;
pub(in crate::screens) mod field;
mod form;
pub use form::editor;
pub use tip::with_point_tip;
mod gestures;
mod included;
mod notice;
mod open;
mod page;
mod pick;
mod places;
mod quick;
mod review;
mod row;
mod tab;
mod tip;
mod to_task;
mod window;

pub use across::render as to_check;
pub use demo::demo;
pub use included::{included, list};
pub use notice::{follow, render as notice, say, say_closed, was_last};
pub use pick::{picking, step};
pub use places::message;
pub use quick::{note_at, note_here, render as note};
pub use review::{leaving, send as send_review, submit_seen};
pub use row::state_sign;
pub use tab::render as page;
pub use to_task::render as to_task;
pub use window::{demo as demo_window, open as open_window};

/// What was read of the points of a task, beside the task itself.
#[derive(Default)]
struct Read {
    private: Vec<PrivatePoint>,
    /// Who gets the points now.
    route: Option<PointsRoute>,
    /// Where the places are today.
    found: HashMap<PointKey, Relocated>,
}

#[derive(Default)]
pub struct Points {
    read: HashMap<TaskId, Read>,
    /// Ticked in the tab.
    checked: HashMap<TaskId, HashSet<u64>>,
    /// Left out of the next launch.
    excluded: HashMap<TaskId, HashSet<u64>>,
    /// Unfolded, in the tab and on the Board.
    open: HashMap<TaskId, PointKey>,
    /// The handled points are shown.
    handled: HashSet<TaskId>,
    form: Option<form::Form>,
    note: Option<quick::Note>,
    to_task: Option<to_task::ToTask>,
    notice: Undo<notice::Told>,
    /// Private points deleted here: the service is told once it can no longer be undone.
    leaving: HashSet<(TaskId, String)>,
    /// A call is on its way: a second click does nothing.
    busy: bool,
    review: Option<review::Sending>,
    /// The card of the point under the pointer, on the first page of a task.
    pub tip: tip::PointTip,
    /// The message of a conversation the mouse was last pressed on.
    pressed: Option<(TaskId, String)>,
    /// How far the list is read.
    scrolls: HashMap<TaskId, ScrollHandle>,
}

impl Points {
    fn private(&self, task: &TaskId) -> Vec<PrivatePoint> {
        self.visible_private(task).cloned().collect()
    }

    fn visible_private<'a>(&'a self, task: &'a TaskId) -> impl Iterator<Item = &'a PrivatePoint> {
        let read = self.read.get(task).into_iter();
        let all = read.flat_map(|read| &read.private);
        all.filter(move |point| {
            self.leaving.is_empty() || !self.leaving.contains(&(task.clone(), point.id.clone()))
        })
    }

    pub fn shows_handled(&self, task: &TaskId) -> bool {
        self.handled.contains(task)
    }

    /// Closes the note, or what is asked before a new task. `false` when nothing was open.
    pub fn close(&mut self) -> bool {
        if self.busy && (self.note.is_some() || self.to_task.is_some()) {
            return true;
        }
        self.to_task.take().is_some() || self.note.take().is_some()
    }

    /// Closes what is being written in a row.
    pub fn close_form(&mut self) -> bool {
        !self.busy && self.form.take().is_some()
    }

    /// A point is being noted: the keys are for it.
    pub fn noting(&self) -> bool {
        self.note.is_some()
    }

    pub fn writing(&self) -> bool {
        self.noting() || self.form.as_ref().is_some_and(form::Form::is_editor)
    }

    fn is_open(&self, task: &TaskId, key: &PointKey) -> bool {
        self.open.get(task) == Some(key)
    }
}

/// What the list and an open point are worked out from.
struct Eyes {
    task: BoardTask,
    private: Vec<PrivatePoint>,
}

impl Eyes {
    fn of(shell: &Shell, task: &TaskId) -> Option<Self> {
        Some(Self {
            task: shell.store.board_task(task)?.clone(),
            private: shell.points.private(task),
        })
    }

    fn sight<'a>(&'a self, shell: &'a Shell) -> Sight<'a> {
        let read = shell.points.read.get(&self.task.id);
        Sight {
            private: &self.private,
            route: read.and_then(|read| read.route.as_ref()),
            found: read.map(|read| &read.found),
            tasks: &shell.store.board,
            ..Sight::new(&self.task, Timestamp::now())
        }
    }
}

/// Where a point is and its pictures, as the tab draws them, for another screen. `of`: which of
/// the pictures of the point these are.
pub fn signs(
    shell: &Shell,
    task: &TaskId,
    point: u64,
    of: &str,
    place: Option<&PlaceWords>,
    pictures: &[Picture],
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let Some(eyes) = Eyes::of(shell, task) else {
        return Vec::new();
    };
    let key = PointKey::Shared(point);
    let place = place.map(|words| row::place(task, &key, words, cx));
    let pictures = row::pictures(shell, &eyes.sight(shell), of, &key, pictures, cx);
    place.into_iter().chain(pictures).collect()
}

/// Reads what the tab shows, from the cache of the client.
pub fn read(shell: &mut Shell, client: &dyn ServiceClient, task: &TaskId) {
    if let Some(private) = shell.store.keep(client.private_points(task)) {
        shell.points.read.entry(task.clone()).or_default().private = private;
    }
    if let Some(route) = shell.store.keep(client.points_route(task)) {
        shell.points.read.entry(task.clone()).or_default().route = route;
    }
    let found = places::follow(shell, client, task);
    shell.points.read.entry(task.clone()).or_default().found = found;
}

/// Esc: the list of the tasks, then the note, then what is written in a row.
pub fn escape(shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>) -> bool {
    if shell.lightbox.is_some() || shell.code_changed.is_some() || shell.open_menu.is_some() {
        return false;
    }
    if shell.points.note.is_some() {
        return quick::back(shell, window, cx) || shell.points.close();
    }
    let form = shell.points.form.as_ref();
    form.is_some_and(|form| form.is_editor() || form.has_keyboard(window, cx))
        && form::close(shell, window, cx)
}

/// Opens the points of a task, on one point when `point` names it.
pub fn show(
    shell: &mut Shell,
    task: &TaskId,
    point: Option<PointKey>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if shell.thread.task.as_ref() != Some(task) || shell.route != Route::Thread {
        shell.open_task(task, window, cx);
    }
    if point.is_none() {
        // The section may be open already: the click still has to show something.
        let points = shell.store.board_task(task).map(|task| &task.points);
        if points.is_some_and(|points| points.iter().all(|p| p.state.is_closed())) {
            shell.points.handled.insert(task.clone());
        }
    }
    if let Some(key) = point {
        let closed = shell.store.board_task(task).is_some_and(|task| {
            let named = |id: u64| key == PointKey::Shared(id);
            let mut points = task.points.iter();
            points.any(|p| named(p.id) && p.state.is_closed())
        });
        if closed {
            shell.points.handled.insert(task.clone());
        }
        shell.points.open.insert(task.clone(), key);
    }
    thread::open_points(shell, cx);
}

/// Keep the launch screen underneath the editor.
pub fn edit(
    shell: &mut Shell,
    task: &TaskId,
    point: u64,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let kind = model::PointGesture::Edit;
    gestures::act(shell, task, &PointKey::Shared(point), kind, window, cx);
}

/// The menu of a row.
fn menu_of(task: &TaskId, key: &PointKey) -> Menu {
    let mut hasher = DefaultHasher::new();
    (task, key).hash(&mut hasher);
    Menu::Point(hasher.finish())
}

/// The words of a button that opens the points of a task: how many wait, or "Add a point".
pub fn label(n: usize) -> SharedString {
    if n == 0 {
        tr("ui.points.add")
    } else {
        trn("ui.points.count", n)
    }
}

/// The button on the preview of a task and in its review: its points, or a first one.
pub fn entry(task: &BoardTask, cx: &mut Context<Shell>) -> Option<Stateful<Div>> {
    let id = task.id.clone();
    let none = task.points.is_empty();
    Some({
        button(
            "task-points",
            label(model::pending(task)),
            BtnKind::Secondary,
        )
        .on_click(cx.listener(move |shell, _, window, cx| {
            cx.stop_propagation();
            if none {
                note_at(shell, Some(id.clone()), None, window, cx);
            } else {
                show(shell, &id, None, window, cx);
            }
        }))
    })
}
