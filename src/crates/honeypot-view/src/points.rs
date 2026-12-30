//! The points the human adds to a task: their list, one alone, the sending, a new one. Pure
//! functions: the PC and the phone draw what they say and add no word.
//!
//! The state of a point comes from `honeypot_core::projection::point_state`, already in each
//! [`PointView`](honeypot_core::projection::PointView); [`state_word`] is its only name.

use honeypot_client::board::BoardTask;
use honeypot_core::TaskId;

use crate::board::is_finished;

mod drop;
mod gestures;
mod list;
mod noting;
mod place;
mod redo;
mod rounds;
mod sending;
mod to_check;
mod to_task;
mod words;

pub use drop::{DropForm, drop_form, reason};
pub use gestures::{
    Done, Gesture, Gestures, PointGesture, UndoWords, Undoing, done, done_private, gestures, moved,
};
pub use list::{
    ClosedPoints, EmptyPoints, GroupKind, PointGroup, PointKey, PointList, PointRow, Sight,
    drawer_words, groups, handled, handled_in, handled_words, menu_words, point_list, point_row,
    private_row, unfold_words,
};
pub use noting::{
    EditForm, For, NoteForm, Noting, PictureWords, PointDraft, edit_form, edit_private_form,
    edited, note_form, noted, noted_private,
};
pub use place::{PlaceTarget, PlaceWords, at_first, folders_of, place_words};
pub use redo::{RedoForm, RedoIn, good, redo, redo_form};
pub use rounds::{Answer, OpenPoint, Opinion, Round, answered_by, open_point, open_private};
pub use sending::{
    AlsoLeaving, Band, Choice, Way, also_leaving, band, pending, promised, ready, review, selected,
    send_note, send_to, sent,
};
pub use to_check::{TaskToCheck, ToCheck, to_check};
pub use to_task::{ToTaskForm, moved_to_task, task_title, to_task_form};
pub use words::{Picture, note, pictures, point_name, private_word, state_icon, state_word, title};
pub(crate) use words::{human_words, numbers, who, worded};

/// Where a new point can go.
pub struct Destinations<'a> {
    pub tasks: Vec<&'a BoardTask>,
    /// The finished tasks of the same search, listed or not.
    pub finished: usize,
}

/// The tasks a new point can go to, the last one used first, then the pinned one. The
/// finished ones come after them, and only when they are asked for.
pub fn destinations<'a>(
    tasks: &'a [BoardTask],
    query: &str,
    last: Option<&TaskId>,
    pin: Option<&str>,
    with_finished: bool,
    project: impl Fn(&TaskId, &honeypot_core::ProjectId) -> String,
) -> Destinations<'a> {
    let q = query.to_lowercase();
    let mut matches: Vec<_> = tasks
        .iter()
        .filter(|t| {
            if q.trim().is_empty() {
                return true;
            }
            let names = format!(
                "{} {} {} {}",
                t.title,
                t.projects
                    .iter()
                    .map(|p| project(&t.id, p))
                    .collect::<Vec<_>>()
                    .join(" "),
                t.group_names.join(" "),
                t.project_name.as_deref().unwrap_or_default()
            )
            .to_lowercase();
            q.split_whitespace().all(|word| names.contains(word))
        })
        .collect();
    let over = |t: &BoardTask| t.closed_at.is_some() || is_finished(t);
    let finished = matches.iter().filter(|t| over(t)).count();
    if !with_finished {
        matches.retain(|t| !over(t));
    }
    matches.sort_by_key(|t| {
        (
            over(t),
            Some(&t.id) != last,
            Some(t.id.as_str()) != pin,
            std::cmp::Reverse(t.updated_at),
        )
    });
    Destinations {
        tasks: matches,
        finished,
    }
}

#[cfg(test)]
mod tests;
