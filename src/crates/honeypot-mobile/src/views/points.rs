//! The points of a task as the phone shows them: the list, one alone, the band that sends them.
//! What they say comes from `honeypot_view::points`.

use honeypot_client::board::BoardTask;
use honeypot_core::projection::{PointState, PointView};
use honeypot_core::{PrivatePoint, TaskId};
use honeypot_view::points::{
    self as model, GroupKind, OpenPoint, PlaceTarget, PlaceWords, PointDraft, PointGesture,
    PointKey, PointRow, RedoIn, Sight,
};

use super::links::document_text;
use super::point_pictures as pictures;
use crate::caller::{Pc, is_name};
use crate::dto::*;
use crate::paths::without_folders;
use crate::refusal::{Answer, Refusal};

/// The task, or 404.
pub(super) fn task_of(pc: &Pc<'_>, id: &TaskId) -> Answer<BoardTask> {
    Ok(pc.board_task(id)?)
}

pub(super) fn point_of(task: &BoardTask, id: u64) -> Answer<&PointView> {
    let found = task.points.iter().find(|point| point.is(id));
    found.ok_or_else(Refusal::not_found)
}

/// A private point of this task: that of another one is not found.
pub(super) fn private_of(pc: &Pc<'_>, task: &TaskId, id: &str) -> Answer<PrivatePoint> {
    let mut all = pc.private_points(task)?.into_iter();
    all.find(|point| point.id == id)
        .ok_or_else(Refusal::not_found)
}

pub(crate) fn list(pc: &Pc<'_>, id: &TaskId) -> Answer<PointsView> {
    let task = task_of(pc, id)?;
    let private = pc.private_points(id)?;
    let route = pc.points_route(id)?;
    let sight = Sight {
        private: &private,
        route: route.as_ref(),
        ..Sight::new(&task, pc.now)
    };
    let list = model::point_list(&sight);
    let ended = |one: &PointRow| {
        let found = match &one.key {
            PointKey::Shared(id) => task.points.iter().find(|p| p.is(*id)),
            PointKey::Private(_) => None,
        };
        row(one, found.map_or(PointMark::Private, |p| mark(p.state)))
    };
    let form = |keep| {
        let draft = PointDraft {
            keep,
            ..PointDraft::default()
        };
        model::note_form(&draft, Some(&task))
    };
    let (shared, kept) = (form(model::For::Task), form(model::For::Me));
    let [(_, share), (_, keep)] = shared.choices;
    Ok(PointsView {
        title: list.title,
        task: without_folders(&task.title),
        count: list.count,
        add: list.add,
        note: NoteWordsView {
            title: shared.title,
            placeholder: shared.placeholder,
            share,
            keep,
            foot_share: shared.foot,
            foot_keep: kept.foot,
            save: shared.save,
            close: shared.close,
            pictures: pictures::words(),
            send: route.as_ref().map(|route| PointSendView {
                label: model::send_to(route),
                way: way(&model::Way::Agent(route.to.agent.clone())),
            }),
        },
        groups: (list.groups.iter())
            .map(|group| {
                let of = match group.kind {
                    GroupKind::State(state) => mark(state),
                    GroupKind::Private => PointMark::Private,
                };
                PointGroupView {
                    mark: of,
                    title: group.title.clone(),
                    count: group.count,
                    why: group.why.clone(),
                    rows: group.rows.iter().map(|one| row(one, of)).collect(),
                }
            })
            .collect(),
        closed: list.closed.map(|closed| ClosedPointsView {
            rows: closed.rows.iter().map(ended).collect(),
            title: closed.title,
            detail: closed.detail,
        }),
        empty: list.empty.map(|empty| EmptyPointsView {
            title: empty.title,
            what: empty.what,
        }),
    })
}

/// The points to review across the tasks.
pub(crate) fn to_check(pc: &Pc<'_>) -> Answer<ToCheckView> {
    let tasks = pc.board()?;
    let found = model::to_check(&tasks, pc.now);
    Ok(ToCheckView {
        title: found.title,
        count: found.count,
        hint: found.hint,
        all: found.all,
        tasks: (found.tasks.into_iter())
            .map(|task| TaskToCheckView {
                task: task.task.to_string(),
                title: without_folders(&task.title),
                project: task.project,
                count: task.count,
                open: task.open,
                rows: (task.rows.iter())
                    .map(|one| row(one, PointMark::ToCheck))
                    .collect(),
            })
            .collect(),
    })
}

pub(crate) fn page(pc: &Pc<'_>, id: &TaskId, point: u64) -> Answer<PointPageView> {
    let task = task_of(pc, id)?;
    let point = point_of(&task, point)?;
    let route = pc.points_route(id)?;
    let sight = Sight {
        route: route.as_ref(),
        ..Sight::new(&task, pc.now)
    };
    let open = model::open_point(&sight, point);
    let form = model::redo_form(point, RedoIn::List);
    let redo = (open.gestures.offers(PointGesture::Redo)
        || open.gestures.offers(PointGesture::Complete))
    .then(|| {
        form_view(
            id,
            model::EditForm {
                title: form.title,
                text: form.text,
                placeholder: form.placeholder,
                picture: form.picture,
                save: form.save,
                cancel: form.cancel,
                foot: form.foot,
            },
        )
    });
    let edit =
        (open.gestures.offers(PointGesture::Edit)).then(|| form_view(id, model::edit_form(point)));
    let mut view = opened(&task, open, mark(point.state));
    (view.redo, view.edit) = (redo, edit);
    Ok(view)
}

pub(crate) fn private_page(pc: &Pc<'_>, id: &TaskId, point: &str) -> Answer<PointPageView> {
    let task = task_of(pc, id)?;
    let point = private_of(pc, id, point)?;
    let open = model::open_private(&Sight::new(&task, pc.now), &point);
    let form = open.gestures.offers(PointGesture::Edit);
    let form = form.then(|| form_view(id, model::edit_private_form(&point)));
    let held = model::done_private(PointGesture::Delete, None);
    let mut view = opened(&task, open, PointMark::Private);
    view.edit = form;
    view.delete_held = held.undo.map(|undo| PointHeldView {
        text: held.text,
        undo: undo.label,
        undone: undo.undone,
    });
    Ok(view)
}

fn form_view(task: &TaskId, form: model::EditForm) -> PointFormView {
    let (text, kept) = pictures::split(task, &form.text);
    PointFormView {
        pictures: kept,
        words: pictures::words(),
        title: form.title,
        text,
        placeholder: form.placeholder,
        save: form.save,
        cancel: form.cancel,
        foot: form.foot,
    }
}

fn opened(task: &BoardTask, open: OpenPoint, mark: PointMark) -> PointPageView {
    let names: Vec<&str> = (task.document_names.iter())
        .map(|document| document.name.as_str())
        .collect();
    let safe = |text: &str| without_folders(&document_text(&task.id, "", &names, text));
    // The pictures are shown beside the words.
    let apart = |text: &str| {
        let (words, pictures) = pictures::split(&task.id, text);
        (safe(&words), pictures)
    };
    let (text, shown) = apart(&open.text);
    let (title, text) = headed(&text, &open.text);
    let gestures = |list: &[model::Gesture]| {
        (list.iter())
            .filter_map(|gesture| {
                Some(PointGestureView {
                    kind: shown_gesture(gesture.kind)?,
                    label: gesture.label.clone(),
                    hint: gesture.hint.clone(),
                })
            })
            .collect::<Vec<_>>()
    };
    let moved_to = open.moved_to.map(|to| PointLinkView {
        id: to.to_string(),
        label: model::moved_to_task(1).1,
    });
    PointPageView {
        key: key(&open.key),
        title: without_folders(&title),
        name: open.title,
        task: without_folders(&open.task),
        mark,
        state: open.state,
        asked: open.asked,
        asked_at: open.asked_at,
        text,
        pictures: shown,
        place: open.place.map(|place| place_view(task, place)),
        rounds: (open.rounds.into_iter())
            .map(|round| PointRoundView {
                title: round.title,
                sent: round.sent,
                answer: round.answer.map(|answer| {
                    let (text, pictures) = apart(&answer.text);
                    PointAnswerView {
                        head: answer.head,
                        text,
                        pictures,
                        proof: answer.proof.map(|(title, text)| {
                            let (text, pictures) = apart(&text);
                            PointProofView {
                                title,
                                text,
                                pictures,
                            }
                        }),
                        checked: answer.checked,
                    }
                }),
                waiting: round.waiting.map(|text| without_folders(&text)),
                opinion: round.opinion.map(|opinion| {
                    let note = opinion.note.map(|note| apart(&note));
                    let (note, pictures) = note.unzip();
                    PointOpinionView {
                        good: opinion.good,
                        text: opinion.text,
                        note: note.filter(|note| !note.is_empty()),
                        pictures: pictures.unwrap_or_default(),
                    }
                }),
            })
            .collect(),
        ended: open.ended.map(|text| without_folders(&text)),
        moved_to,
        leaves: open.leaves,
        menu_label: model::menu_words(&open.gestures.menu, true),
        main: gestures(&open.gestures.main),
        menu: gestures(&open.gestures.menu),
        redo: None,
        edit: None,
        delete_held: None,
    }
}

fn place_view(task: &BoardTask, place: PlaceWords) -> PointPlaceView {
    let href = match &place.opens {
        Some(PlaceTarget::Document { name, .. }) => {
            let known = task.document_names.iter().any(|d| d.name == *name);
            (known && is_name(name)).then(|| format!("#/tasks/{}/documents/{name}", task.id))
        }
        _ => None,
    };
    PointPlaceView {
        code: is_code(&place),
        text: without_folders(&place.text),
        excerpt: place.excerpt.map(|text| without_folders(&text)),
        href,
    }
}

/// A place in a source file or in a terminal, which opens nothing.
pub(super) fn is_code(place: &PlaceWords) -> bool {
    matches!(place.opens, None | Some(PlaceTarget::Code { .. }))
}

/// The band under the list, for the points ticked on the phone.
pub(crate) fn band(pc: &Pc<'_>, id: &TaskId, ticked: &[u64]) -> Answer<PointBandAnswer> {
    let task = task_of(pc, id)?;
    let route = pc.points_route(id)?;
    let ticked = ticked.iter().copied().collect();
    let band = model::band(&task, &ticked, route.as_ref()).map(|band| PointBandView {
        to_task: model::to_task_form(&task, &band.ids).map(|form| PointToTaskView {
            title: form.title,
            name: form.name,
            placeholder: without_folders(&form.placeholder),
            detail: form.detail,
            create: form.create,
            cancel: form.cancel,
        }),
        ids: band.ids,
        detail: band.full_detail,
        button: band.full_button,
        way: way(&band.way),
        other: band.other,
        choices: (band.choices.into_iter())
            .map(|choice| PointChoiceView {
                way: way(&choice.way),
                label: choice.label,
                detail: choice.detail,
            })
            .collect(),
    });
    Ok(PointBandAnswer { band })
}

fn way(way: &model::Way) -> PointWayView {
    match way {
        model::Way::Agent(agent) => PointWayView::Agent {
            execution: agent.execution.to_string(),
            agent: agent.agent.clone(),
        },
        model::Way::Launch => PointWayView::Launch,
        model::Way::Promise(honeypot_core::PointPromise::NextBatch) => PointWayView::Next,
        model::Way::Promise(honeypot_core::PointPromise::Review) => PointWayView::Review,
        model::Way::NewTask => PointWayView::Task,
    }
}

/// The line of the task page: what waits for the human, else how far the points are.
pub(super) fn entry(task: &BoardTask) -> Option<PointsEntryView> {
    let waiting = task
        .points
        .iter()
        .filter(|p| p.state == PointState::ToCheck)
        .count();
    let detail = match (waiting, task.closed_at) {
        (_, _) if task.points.is_empty() => honeypot_i18n::tr("ui.points.empty.title"),
        (0, _) | (_, Some(_)) => model::handled_words(model::handled(task)),
        (n, None) => honeypot_i18n::trn("ui.glance.points.to_check", n),
    };
    Some(PointsEntryView {
        title: honeypot_i18n::tr("ui.points.tab"),
        detail,
        to_check: match task.closed_at {
            Some(_) => 0,
            None => waiting as u32,
        },
    })
}

fn key(key: &PointKey) -> PointKeyView {
    match key {
        PointKey::Shared(id) => PointKeyView::Shared { id: *id },
        PointKey::Private(id) => PointKeyView::Private { id: id.clone() },
    }
}

fn mark(state: PointState) -> PointMark {
    match state {
        PointState::ToCheck => PointMark::ToCheck,
        PointState::ToResume => PointMark::ToResume,
        PointState::Sent => PointMark::Sent,
        PointState::Doing => PointMark::Doing,
        PointState::Available => PointMark::Available,
        PointState::Good => PointMark::Good,
        PointState::Dropped => PointMark::Dropped,
    }
}

/// `None`: a gesture the phone does not offer (the order of the list).
fn shown_gesture(kind: PointGesture) -> Option<PointGestureKind> {
    use PointGesture as G;
    use PointGestureKind as K;
    Some(match kind {
        G::Good => K::Good,
        G::Redo => K::Redo,
        G::Complete => K::Complete,
        G::TakeBack => K::TakeBack,
        G::Edit => K::Edit,
        G::Share => K::Share,
        G::CancelPromise => K::CancelPromise,
        G::Drop => K::Drop,
        G::Restore => K::Restore,
        G::Recheck => K::Recheck,
        G::Delete => K::Delete,
        // The phone ticks the points, then sends them.
        G::Send | G::Up | G::Down => return None,
    })
}

fn row(row: &PointRow, mark: PointMark) -> PointRowView {
    let cancel = (row.gestures.main.iter()).find(|g| g.kind == PointGesture::CancelPromise);
    PointRowView {
        key: key(&row.key),
        number: row.number,
        mark,
        state: row.state.clone(),
        title: without_folders(&row.title),
        place: row.place.as_ref().map(|place| without_folders(&place.text)),
        line: row.line.as_deref().map(without_folders),
        side: row.side.clone(),
        leaves: row.leaves.clone(),
        cancel: cancel.map(|gesture| gesture.label.clone()),
        tick: row.tick.clone(),
    }
}

/// The most a title shows of a line, as `model::title` cuts it.
const TITLE: usize = 400;

/// The first line of a request is its title; under it, only what the title does not say. A line
/// the title cuts, or whose links it leaves out, is under it whole.
fn headed(words: &str, whole: &str) -> (String, String) {
    let words = words.trim();
    let (first, rest) = words.split_once('\n').unwrap_or((words, ""));
    if first.is_empty() || first.starts_with("```") {
        return (model::title(whole), words.to_owned());
    }
    let title = model::title(first);
    let short = title.chars().count() >= TITLE || first.contains("](");
    let under = if short { words } else { rest.trim() };
    (title, under.to_owned())
}

#[cfg(test)]
mod tests {
    use super::headed;

    #[test]
    fn the_first_line_is_the_title_and_the_rest_is_said_once() {
        let two = "The menu stays open\n\nIt must close when I choose.";
        let said = |title: &str, text: &str| (title.to_owned(), text.to_owned());
        assert_eq!(
            headed(two, two),
            said("The menu stays open", "It must close when I choose.")
        );
        assert_eq!(headed("One line", "One line"), said("One line", ""));
    }

    #[test]
    fn a_first_line_too_long_for_a_title_is_read_whole_under_it() {
        let long = format!(
            "{}. Never delete the old rows.",
            "Move every row ".repeat(40)
        );
        let (title, text) = headed(&long, &long);
        assert!(!title.contains("Never delete"), "{title}");
        assert_eq!(text, long);
        let linked = "See [the page](https://example.org/a)";
        assert_eq!(headed(linked, linked).1, linked);
    }
}
