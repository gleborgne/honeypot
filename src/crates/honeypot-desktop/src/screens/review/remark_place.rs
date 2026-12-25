//! Opens the place of a remark of the reviewer: its line in the changes, or its criterion. The
//! review is read off the UI thread: the place is kept until it is there to be shown.

use gpui_kit::*;
use honeypot_core::{NoteLines, NoteSide, TaskId};

use super::guided;
use crate::app::{Route, Shell};
use crate::screens::points;
use honeypot_client::DiffData;
use honeypot_ui::theme::{self, c};
use honeypot_view::agent_review::{self, RemarkTarget};
use honeypot_view::review_places::{Anchor, Version, file_path};
use honeypot_view::review_selection::Selection;

/// Lines seen above the one of the remark.
const ABOVE: usize = 4;

/// The place of the last remark that was opened.
#[derive(Default)]
pub(super) struct RemarkPlace {
    /// Not shown yet.
    wanted: Option<(TaskId, RemarkTarget)>,
    /// The criterion, from 1, that stands out from the others.
    criterion: Option<u32>,
    /// It is not on screen yet.
    reveal: bool,
}

/// Goes to the place, in the review of `task`.
pub fn open_remark(
    shell: &mut Shell,
    task: &TaskId,
    target: RemarkTarget,
    window: &mut Window,
    cx: &mut Context<Shell>,
) {
    let route = Route::Review(task.clone());
    if shell.route != route {
        shell.go(route, window, cx);
    }
    shell.review.remark.wanted = Some((task.clone(), target));
    cx.notify();
}

/// Shows the place once the review is there.
pub(super) fn follow(shell: &mut Shell, window: &Window, cx: &mut Context<Shell>) {
    let review = shell
        .review
        .review
        .as_ref()
        .map(|review| review.task.clone());
    let wanted = shell.review.remark.wanted.as_ref().map(|(task, _)| task);
    // The wanted one may be of a review the human already left.
    if wanted.is_none() || review.as_ref() != wanted {
        return;
    }
    if (review.as_ref()).is_some_and(|task| shell.review.guided.is_waiting(task)) {
        return;
    }
    match shell.review.remark.wanted.take() {
        Some((_, RemarkTarget::Criterion(id))) => {
            shell.review.remark.criterion = Some(id);
            shell.review.remark.reveal = true;
        }
        Some((_, RemarkTarget::Code { repo, path, line })) => {
            shell.review.remark.criterion = None;
            if !show_line(shell, repo.as_deref(), &path, line, window, cx)
                && let Some(task) = review
            {
                say_gone(task, &path, window, cx);
            }
        }
        None => {}
    }
}

/// The name of this file in the changes. The reviewer may leave its repository out, or name it
/// from the folder that holds them all.
fn named(diff: &DiffData, repo: Option<&str>, path: &str) -> Option<String> {
    let whole = repo.map_or_else(|| path.to_owned(), |repo| format!("{repo}/{path}"));
    let mut files = diff.files.iter();
    let exact = files.clone().find(|file| file_path(file) == whole);
    exact
        .or_else(|| files.find(|file| file.path == path))
        .map(file_path)
}

/// The page is being drawn: said right after.
fn say_gone(task: TaskId, path: &str, window: &Window, cx: &mut Context<Shell>) {
    let words = agent_review::place_gone(path);
    let shell = cx.entity().downgrade();
    window.defer(cx, move |window, cx| {
        let _ = shell.update(cx, |shell, cx| {
            points::say(shell, &task, words, None, window, cx);
        });
    });
}

/// `false`: this file is not in the changes.
fn show_line(
    shell: &mut Shell,
    repo: Option<&str>,
    path: &str,
    line: Option<u32>,
    window: &Window,
    cx: &mut Context<Shell>,
) -> bool {
    let split = shell.review.changes.is_split(window);
    let split = guided::whole(shell, split, window);
    let view = &shell.review.changes;
    let Some(path) = named(view.all().diff(), repo, path) else {
        return false;
    };
    let lines = line.map(|n| NoteLines {
        side: NoteSide::New,
        start: n,
        end: n,
    });
    let of_line = Anchor {
        path: path.clone(),
        lines,
    };
    let found = [
        view.all().flat_line(&of_line),
        view.shown().flat_line(&of_line),
    ];
    // A line out of the changes: its file says at least where it is.
    let anchor = match found.iter().any(Option::is_some) {
        true => of_line,
        false => Anchor { path, lines: None },
    };
    shell.review.go_to(&anchor, "", split, cx);
    let view = &mut shell.review.changes;
    let Some(flat) = view.shown().flat_line(&anchor) else {
        return true;
    };
    if anchor.lines.is_some() {
        view.selection = Selection::first(view.shown(), flat, split.then_some(Version::New));
        if let Some(row) = view.row_of(flat, split) {
            view.show_row(row.saturating_sub(ABOVE), split);
        }
    }
    cx.notify();
    true
}

/// The row of a criterion, from 1: it stands out when a remark opened it.
pub(super) fn marked(shell: &Shell, criterion: u32, row: Div, cx: &mut Context<Shell>) -> Div {
    if shell.review.remark.criterion != Some(criterion) {
        return row;
    }
    row.relative()
        .p_2()
        .mx(px(-8.))
        .rounded(theme::radius_small())
        .bg(c(theme::SURFACE_MUTED))
        .children(spot(shell, criterion, cx))
}

/// Brings the criterion on screen. `None`: it is there, or it is not this one.
fn spot(shell: &Shell, criterion: u32, cx: &mut Context<Shell>) -> Option<AnyElement> {
    let remark = &shell.review.remark;
    if !remark.reveal || remark.criterion != Some(criterion) {
        return None;
    }
    let scroll = shell.review.guided.scroll.clone();
    let weak = cx.entity().downgrade();
    let found = move |bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App| {
        window.defer(cx, move |_, cx| {
            let mut to = scroll.offset();
            to.y -= bounds.center().y - scroll.bounds().center().y;
            to.y = to.y.min(px(0.)).max(-scroll.max_offset().y);
            scroll.set_offset(to);
            let _ = weak.update(cx, |shell, cx| {
                shell.review.remark.reveal = false;
                // The request that was open would take the column back.
                shell.review.guided.reveal = false;
                cx.notify();
            });
        });
    };
    let mark = canvas(found, |_, (), _, _| {});
    Some(mark.absolute().size_full().into_any_element())
}
