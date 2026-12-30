//! What the human can do with a point, what is said once it is done, and how it is undone.
//!
//! Only what the service accepts is offered: a point an agent has read is dropped, never deleted.

use std::collections::HashSet;

use honeypot_client::board::BoardTask;
use honeypot_client::points::{Judgement, PointsRoute};
use honeypot_core::PointPromise;
use honeypot_core::projection::{PointState, PointView};
use honeypot_i18n::{tr, trf};

use super::sending::band;
use super::words::some_agent;
use crate::style::AppIcon;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointGesture {
    /// Gives this point alone, the way of the button of the band ([`super::band`]).
    Send,
    /// `judge_point`, good.
    Good,
    /// Opens the form of `redo.rs`, then `judge_point`, not good.
    Redo,
    /// The same form, with the remark already there.
    Complete,
    /// `take_back_point`: sent, not read yet.
    TakeBack,
    /// Opens the form of `noting.rs`, then `edit_point` or `edit_private_point`.
    Edit,
    /// `share_private_point`.
    Share,
    /// `promise_points` with `None`.
    CancelPromise,
    /// `order_points` with [`moved`].
    Up,
    Down,
    /// `drop_point`.
    Drop,
    /// `restore_point`, of a dropped point.
    Restore,
    /// `restore_point`, of a point found good.
    Recheck,
    /// `delete_point` or `delete_private_point`.
    Delete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gesture {
    pub kind: PointGesture,
    pub label: String,
    pub icon: AppIcon,
    /// What it does, when the label does not say it all.
    pub hint: Option<String>,
}

/// The buttons of the row, then what is in its menu "…".
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Gestures {
    pub main: Vec<Gesture>,
    pub menu: Vec<Gesture>,
}

impl Gestures {
    pub fn offers(&self, kind: PointGesture) -> bool {
        let mut all = self.main.iter().chain(&self.menu);
        all.any(|gesture| gesture.kind == kind)
    }
}

fn plain(kind: PointGesture) -> Gesture {
    use PointGesture as G;
    let (key, icon) = match kind {
        G::Send => ("ui.points.gesture.send", AppIcon::Send),
        G::Good => ("ui.points.gesture.good", AppIcon::Check),
        G::Redo => ("ui.points.gesture.redo", AppIcon::Relaunch),
        G::Complete => ("ui.points.gesture.complete", AppIcon::Edit),
        G::TakeBack => ("ui.points.gesture.take_back", AppIcon::Rollback),
        G::Edit => ("ui.points.gesture.edit", AppIcon::Edit),
        G::Share => ("ui.points.gesture.share", AppIcon::Send),
        G::CancelPromise => ("ui.points.gesture.cancel_promise", AppIcon::Close),
        G::Up => ("ui.points.gesture.up", AppIcon::MoveUp),
        G::Down => ("ui.points.gesture.down", AppIcon::MoveDown),
        G::Drop => ("ui.points.gesture.drop", AppIcon::Kept),
        G::Restore => ("ui.points.gesture.restore", AppIcon::Rollback),
        G::Recheck => ("ui.points.gesture.recheck", AppIcon::Rollback),
        G::Delete => ("ui.points.gesture.delete", AppIcon::Trash),
    };
    let hint = match kind {
        G::Redo => Some("ui.points.redo.foot"),
        G::TakeBack => Some("ui.points.hint.take_back"),
        G::Drop => Some("ui.points.hint.drop"),
        G::Delete => Some("ui.points.hint.delete"),
        G::Share => Some("ui.points.hint.share"),
        G::CancelPromise => Some("ui.points.hint.cancel_promise"),
        _ => None,
    };
    Gesture {
        kind,
        label: tr(key),
        icon,
        hint: hint.map(tr),
    }
}

/// What can be done with a point now.
pub fn gestures(task: &BoardTask, point: &PointView) -> Gestures {
    use PointGesture as G;
    let unread = !point.was_received();
    let mut main = Vec::new();
    let mut menu = Vec::new();
    match point.state {
        PointState::ToCheck => main.extend([G::Good, G::Redo]),
        PointState::ToResume if point.opinion().is_some() => main.push(G::Complete),
        PointState::Sent => {
            main.push(G::TakeBack);
            main.extend(unread.then_some(G::Edit));
        }
        PointState::Available if unread => main.push(G::Edit),
        PointState::Good => {
            main.push(G::Redo);
            menu.extend((!point.undo.is_empty()).then_some(G::Recheck));
        }
        PointState::Dropped if point.moved_to.is_none() => main.push(G::Restore),
        _ => {}
    }
    if point.state.can_leave() && point.promised.is_some() {
        main.push(G::CancelPromise);
    }
    if !point.state.is_closed() {
        let ends = [(true, G::Up), (false, G::Down)];
        let can = ends
            .into_iter()
            .filter(|(up, _)| neighbour(task, point.id, *up).is_some());
        menu.extend(can.map(|(_, kind)| kind));
        menu.push(G::Drop);
        let deletes = matches!(point.state, PointState::Available | PointState::Sent);
        menu.extend((unread && deletes).then_some(G::Delete));
    }
    let gesture = |kind: PointGesture| {
        let mut gesture = plain(kind);
        if kind == G::Drop && point.state == PointState::Doing {
            let who = some_agent(task, point.open_round());
            gesture.hint = Some(trf("ui.points.hint.drop_doing", &[("who", who)]));
        }
        gesture
    };
    Gestures {
        main: main.into_iter().map(gesture).collect(),
        menu: menu.into_iter().map(gesture).collect(),
    }
}

/// The same where who would get the point is known (`route`): a point that can leave has its button.
pub(super) fn with_sending(
    task: &BoardTask,
    point: &PointView,
    route: Option<&PointsRoute>,
) -> Gestures {
    let mut all = gestures(task, point);
    let Some(band) = band(task, &HashSet::from([point.id]), route) else {
        return all;
    };
    let send = plain(PointGesture::Send);
    // The menu says in full what the button does here.
    all.menu.insert(
        0,
        Gesture {
            label: band.button,
            icon: band.icon,
            hint: Some(band.choices[0].detail.clone()),
            ..send.clone()
        },
    );
    if point.promised.is_none() {
        let hint = Some(band.full_detail);
        all.main.insert(0, Gesture { hint, ..send });
    }
    all
}

pub(super) fn private_gestures() -> Gestures {
    let main = [PointGesture::Share, PointGesture::Edit];
    Gestures {
        main: main.into_iter().map(plain).collect(),
        menu: vec![plain(PointGesture::Delete)],
    }
}

/// The order to send once the point went over (`up`) or under its neighbour of the same group.
/// `None` at the end of the group. Every point is named: those left out would go last.
pub fn moved(task: &BoardTask, id: u64, up: bool) -> Option<Vec<u64>> {
    let (at, other) = neighbour(task, id, up)?;
    let mut ids: Vec<u64> = task.points.iter().map(|p| p.id).collect();
    let id = ids.remove(at);
    ids.insert(other, id);
    Some(ids)
}

/// Where the point is, and where its neighbour of the same group is.
fn neighbour(task: &BoardTask, id: u64, up: bool) -> Option<(usize, usize)> {
    let points = &task.points;
    let at = points.iter().position(|p| p.is(id))?;
    let same = |ix: &usize| points[*ix].state == points[at].state;
    let other = match up {
        true => (0..at).rev().find(same),
        false => (at + 1..points.len()).find(same),
    };
    Some((at, other?))
}

/// The call that undoes a gesture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Undoing {
    /// `restore_point`.
    Restore(u64),
    /// `judge_point`, with the opinion of before.
    Judge(u64, Judgement),
    /// `take_back_point` for each. One an agent read since is refused (`point_received`).
    TakeBack(Vec<u64>),
    /// `promise_points` for each: what the points were promised to before.
    Promise(Vec<(Vec<u64>, Option<PointPromise>)>),
    /// `delete_point`: it was just written.
    Delete(u64),
    /// `delete_private_point`: it was just written.
    DeletePrivate(String),
    /// Nothing brings it back: hold the call while "Undo" shows ([`crate::undo::Undo`]).
    NotSentYet,
}

/// "Undo", for a few seconds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UndoWords {
    pub label: String,
    pub call: Undoing,
    /// What to say once it is undone.
    pub undone: String,
}

impl UndoWords {
    pub(super) fn new(call: Undoing, undone: String) -> Self {
        Self {
            label: tr("ui.points.undo"),
            call,
            undone,
        }
    }
}

/// What to say once a gesture is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Done {
    pub text: String,
    /// `None`: it cannot be undone, or the row shows how to.
    pub undo: Option<UndoWords>,
}

impl Done {
    fn silent() -> Self {
        Self {
            text: String::new(),
            undo: None,
        }
    }
}

/// `before`: the point as it was when the human acted.
pub fn done(kind: PointGesture, before: &PointView) -> Done {
    use PointGesture as G;
    let (id, number) = (before.id, before.number);
    let say = |key: &str| trf(key, &[("n", number.to_string())]);
    let undo = |call: Undoing, key: &str| Some(UndoWords::new(call, say(key)));
    let opinion = || {
        let given = before.opinion()?;
        let call = Undoing::Judge(
            id,
            Judgement {
                good: given.good,
                note: given.note.clone(),
                seen: given.seen.clone(),
            },
        );
        undo(call, "ui.points.undone.opinion")
    };
    let first = || undo(Undoing::Restore(id), "ui.points.undone.good");
    let (key, undo) = match kind {
        // Said by `sent` or `promised`, once the service answered.
        G::Send => return Done::silent(),
        G::Good => ("ui.points.done.good", opinion().or_else(first)),
        G::Redo => ("ui.points.done.redo", opinion().or_else(first)),
        G::Complete => (
            "ui.points.done.complete",
            opinion().map(|undo| UndoWords {
                undone: tr("ui.points.undone.complete"),
                ..undo
            }),
        ),
        G::TakeBack => ("ui.points.done.take_back", None),
        G::Edit => ("ui.points.done.edit", None),
        G::CancelPromise => (
            "ui.points.done.cancel_promise",
            before.promised.map(|to| {
                let undone = honeypot_i18n::trn("ui.points.undone.promise", 1);
                UndoWords::new(Undoing::Promise(vec![(vec![id], Some(to))]), undone)
            }),
        ),
        G::Drop => (
            "ui.points.done.drop",
            undo(Undoing::Restore(id), "ui.points.undone.back"),
        ),
        G::Restore => ("ui.points.done.restore", None),
        G::Recheck => ("ui.points.done.recheck", opinion()),
        G::Delete => (
            "ui.points.done.delete",
            undo(Undoing::Restore(id), "ui.points.undone.back"),
        ),
        G::Share => ("ui.points.done.share", None),
        // The list shows it.
        G::Up | G::Down => return Done::silent(),
    };
    Done {
        text: say(key),
        undo,
    }
}

/// The same for a point of the human alone. `shared`: the point it became.
pub fn done_private(kind: PointGesture, shared: Option<&PointView>) -> Done {
    let (text, undo) = match (kind, shared) {
        (PointGesture::Share, Some(point)) => return done(PointGesture::Share, point),
        (PointGesture::Delete, _) => (
            tr("ui.points.done.delete_private"),
            Some(UndoWords::new(
                Undoing::NotSentYet,
                tr("ui.points.undone.back_private"),
            )),
        ),
        _ => (tr("ui.points.done.edit_private"), None),
    };
    Done { text, undo }
}
