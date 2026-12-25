//! `--screen thread-points…` and `points-note…` (mock): the states of the points of a task.

use gpui_kit::*;
use honeypot_core::{NoteSide, PlaceLines, PointPlace, TaskId};

use super::form::{self, Asks};
use super::{quick, show};
use crate::app::Shell;
use crate::screens::pickers::Menu;
use honeypot_view::points::PointKey;

/// A task with a point in each state, one with none, one with private points.
const FULL: &str = "t-mails";
const EMPTY: &str = "t-sort";
const PRIVATE: &str = "t-vague";

pub fn demo(shell: &mut Shell, name: &str, window: &mut Window, cx: &mut Context<Shell>) {
    let task = match name {
        "thread-points-empty" => EMPTY,
        "thread-points-private" => PRIVATE,
        _ => FULL,
    };
    let task = TaskId::from(task);
    if name == "points-note-quick" {
        super::note_at(shell, None, None, window, cx);
        return;
    }
    // The points by the number the screen shows.
    let named = |number: u32| {
        let known = shell.store.board_task(&task).into_iter();
        let mut points = known.flat_map(|task| &task.points);
        let id = points.find(|p| p.number == number).map_or(0, |p| p.id);
        PointKey::Shared(id)
    };
    let (dropped, checked) = (named(2), named(9));
    let point = (name == "thread-points-open").then(|| checked.clone());
    show(shell, &task, point, window, cx);
    match name {
        "thread-points-redo" => {
            form::open(shell, &task, checked, Asks::Redo, window, cx);
        }
        "thread-points-drop" => {
            form::open(shell, &task, dropped, Asks::Drop, window, cx);
        }
        "thread-points-send" | "thread-points-ways" => {
            shell.points.checked.insert(task, [2, 3].into());
            if name == "thread-points-ways" {
                shell.open_menu = Some(Menu::PointWays);
            }
        }
        "thread-points-handled" => {
            shell.points.handled.insert(task);
        }
        "points-note" => {
            let place = PointPlace::Code {
                repo: None,
                path: "src/mails/layout.html".into(),
                revision: None,
                side: NoteSide::New,
                lines: PlaceLines { start: 42, end: 43 },
                excerpt: String::new(),
            };
            let text = "Le pied de page dépasse sur les petits écrans.";
            quick::demo(shell, &task, place, text, window, cx);
        }
        _ => {}
    }
    cx.notify();
}
