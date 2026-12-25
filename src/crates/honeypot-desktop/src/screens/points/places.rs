//! Where a point was written: the place on screen when the human notes one, where it is today, and
//! the page it opens.

use std::collections::HashMap;

use gpui_kit::base::TextSelection;
use gpui_kit::*;
use honeypot_core::{NoteSide, PointPlace, Relocated, TaskId, relocate};

use crate::app::{Route, Shell};
use crate::screens::{review, thread};
use honeypot_client::{FileContent, ServiceClient};
use honeypot_view::points::{PlaceTarget, PointKey, folders_of};
use honeypot_view::tabs::Tab;

/// What the human has under the eyes: the task, and what they selected in it.
pub fn here(
    shell: &Shell,
    window: &mut Window,
    cx: &mut App,
) -> (Option<TaskId>, Option<PointPlace>) {
    let (task, place) = match &shell.route {
        Route::Review(task) => (Some(task.clone()), review::selected_place(shell)),
        Route::Thread => {
            let task = shell.thread.task.clone();
            let place = selected(shell, task.as_ref(), window, cx);
            (task, place)
        }
        _ => (None, None),
    };
    (task, place.and_then(PointPlace::bounded))
}

fn selected(
    shell: &Shell,
    task: Option<&TaskId>,
    window: &mut Window,
    cx: &mut App,
) -> Option<PointPlace> {
    if let Some(excerpt) = thread::terminal_selection(shell, window, cx) {
        return Some(PointPlace::Terminal { excerpt });
    }
    let tabs = shell.thread.tabs();
    match tabs.panes()[tabs.focus()].active() {
        tab @ Tab::Document(_) => thread::document_place(shell, tab),
        Tab::Home => {
            let excerpt = TextSelection::selected_text(window, cx).trim().to_owned();
            let (of, entry) = shell.points.pressed.as_ref()?;
            (!excerpt.is_empty() && Some(of) == task).then(|| PointPlace::Message {
                entry: entry.clone(),
                excerpt,
            })
        }
        _ => None,
    }
}

/// A message of the conversation, which remembers that the mouse was pressed on it.
pub fn message(entry: &str, message: AnyElement, cx: &mut Context<Shell>) -> Div {
    let entry = entry.to_owned();
    let press = cx.listener(move |shell, _: &MouseDownEvent, _, _| {
        let task = shell.thread.task.clone();
        shell.points.pressed = task.map(|task| (task, entry.clone()));
    });
    div()
        .flex()
        .flex_col()
        .w_full()
        .capture_any_mouse_down(press)
        .child(message)
}

/// Where the places are in the text of today. Not in the map: not read yet, or nothing to say.
pub fn follow(
    shell: &Shell,
    client: &dyn ServiceClient,
    task: &TaskId,
) -> HashMap<PointKey, Relocated> {
    let shared = shell.store.board_task(task).into_iter();
    let shared = shared.flat_map(|task| &task.points).filter_map(|point| {
        let place = point.place.clone()?;
        Some((PointKey::Shared(point.id), place))
    });
    let private = shell.points.private(task).into_iter();
    let private = private.filter_map(|point| Some((PointKey::Private(point.id), *point.place?)));
    let places: Vec<(PointKey, PointPlace)> = shared.chain(private).collect();
    let mut found = HashMap::new();
    for (key, place) in places {
        let now = match &place {
            // The line of a version that is gone does not move.
            PointPlace::Code {
                repo, side, path, ..
            } if *side == NoteSide::New => {
                let folders = folders_of(&shell.thread.places, repo.as_deref()).into_iter();
                let texts =
                    folders.filter_map(|folder| match client.file(task, &folder.id, path) {
                        Ok(FileContent::Text { text }) => Some(relocate(&text, &place)),
                        _ => None,
                    });
                let all: Vec<Relocated> = texts.collect();
                let kept = all.iter().find(|now| **now != Relocated::Lost);
                kept.or(all.first()).copied()
            }
            PointPlace::Document { name, .. } => {
                // A document that is gone, or not read yet, says nothing: the row keeps its words.
                let detail = client.document(task, name).ok();
                detail.map(|detail| relocate(&detail.text, &place))
            }
            _ => None,
        };
        if let Some(now) = now {
            found.insert(key, now);
        }
    }
    found
}

pub fn open(
    shell: &mut Shell,
    task: &TaskId,
    target: &PlaceTarget,
    excerpt: Option<&str>,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    if shell.thread.task.as_ref() != Some(task) || shell.route != Route::Thread {
        shell.open_task(task, window, cx);
    }
    match target {
        PlaceTarget::Code {
            repo,
            path,
            side,
            line,
            ..
        } => {
            // The numbers of the old version say nothing of the file of today.
            let line = line.filter(|_| *side == NoteSide::New);
            thread::open_file(shell, repo.clone(), path.clone(), line, cx);
        }
        PlaceTarget::Message { entry } => thread::open_message(shell, entry, cx),
        PlaceTarget::Document {
            name,
            version,
            section,
        } => {
            let passage = thread::Passage {
                version: *version,
                section: section.clone(),
                excerpt: excerpt.unwrap_or_default().to_owned(),
            };
            thread::open_document_at(shell, name, passage, window, cx);
        }
    }
}
