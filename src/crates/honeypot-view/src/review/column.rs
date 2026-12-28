//! The left column, which is the first screen of the phone: the batch, the requests of the human,
//! the rest of the code, the criteria.

use honeypot_core::FileClass;
use honeypot_core::review_guide::{RequestState, RestFile, ReviewGuide, ReviewRequest};
use honeypot_i18n::{tr, trf, trn};

use super::batch::{BatchBlock, batch};
use super::code::rest_key;
use super::criteria::{CriteriaList, criteria};
use super::{Review, Selected, files_count, state_icon, state_word};
use crate::board::linked_text;
use crate::style::AppIcon;

#[derive(Debug, Clone, PartialEq)]
pub struct Column {
    /// "HoneyPot, review", "HoneyPot, second review", under the title of the task.
    pub subtitle: String,
    pub batch: Option<BatchBlock>,
    /// `None`: no point in this review.
    pub requests: Option<RequestList>,
    pub rest: Option<RestList>,
    pub criteria: Option<CriteriaList>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestList {
    /// "Your requests".
    pub title: String,
    /// "1 of 4 looked at", "3 reviewed, 1 to resume".
    pub count: String,
    pub reading: Option<Reading>,
    /// In the order of the service: those that came back first.
    pub rows: Vec<RequestRow>,
    pub folded: Option<Folded>,
}

/// The requests that did not change since the human found them good.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Folded {
    /// "1 unchanged since you agreed".
    pub text: String,
    /// "11".
    pub numbers: String,
    pub open: bool,
    pub rows: Vec<RequestRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRow {
    pub point: u64,
    pub number: u32,
    pub title: String,
    pub state: RequestState,
    pub icon: AppIcon,
    /// "to review".
    pub word: String,
    /// "changed since you agreed": it was good, and it is to review again.
    pub moved: Option<String>,
    pub selected: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestList {
    /// "The rest of the code"; "The code" when there is no request.
    pub title: String,
    /// "5 files".
    pub count: String,
    /// "Core, tests, generated", on one line of the phone.
    pub parts: String,
    pub rows: Vec<RestRow>,
    /// "and 3 more files", or that these changes cannot be read any more.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestRow {
    pub class: FileClass,
    pub icon: AppIcon,
    /// "Core".
    pub label: String,
    /// "1 file".
    pub count: String,
    /// "1 file changed by hand".
    pub by_hand: Option<String>,
    /// Every file of it was opened.
    pub seen: bool,
    pub selected: bool,
}

pub fn column(review: &Review<'_>) -> Column {
    Column {
        subtitle: subtitle(review),
        batch: batch(review),
        requests: requests(review),
        rest: rest(review),
        criteria: criteria(review),
    }
}

fn subtitle(review: &Review<'_>) -> String {
    // The guide says that there was a review before, not how many: the rounds tell the second.
    let rounds = review.guide.requests.iter().map(|r| r.round).max();
    let key = match (review.guide.again, rounds) {
        (false, _) => "ui.guided.title",
        (true, Some(2)) => "ui.guided.title.second",
        (true, _) => "ui.guided.title.again",
    };
    match linked_text(review.task).as_str() {
        "" => crate::board::upper_first(&tr(key)),
        project => format!("{project}, {}", tr(key)),
    }
}

fn requests(review: &Review<'_>) -> Option<RequestList> {
    let all = &review.guide.requests;
    if all.is_empty() {
        return None;
    }
    let (unchanged, live): (Vec<_>, Vec<_>) =
        (all.iter()).partition(|r| review.state(r) == RequestState::Unchanged);
    let rows = |requests: &[&ReviewRequest]| requests.iter().map(|r| row(review, r)).collect();
    let folded = (!unchanged.is_empty()).then(|| Folded {
        text: trn("ui.guided.unchanged", unchanged.len()),
        numbers: review.listed(&unchanged.iter().map(|r| r.point).collect::<Vec<_>>()),
        open: review.writing.unfolded,
        rows: rows(&unchanged),
    });
    let tally = review.tally();
    Some(RequestList {
        title: tr("ui.guided.requests"),
        count: count_with(&tally, false),
        reading: reading(&tally),
        rows: rows(&live),
        folded,
    })
}

/// Only requests the human can judge this round belong in the meter.
/// Unchanged points and those waiting for an agent stay in the list count.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    pub looked: usize,
    pub total: usize,
    pub label: String,
    pub detail: String,
}

fn reading(tally: &super::Tally) -> Option<Reading> {
    let looked = tally.good + tally.redo;
    let total = looked + tally.to_check;
    if total == 0 {
        return None;
    }
    Some(Reading {
        looked,
        total,
        label: looked_label(looked, total),
        detail: count_with(tally, true),
    })
}

fn looked_label(looked: usize, total: usize) -> String {
    trf(
        "ui.guided.count.looked",
        &[("n", looked.to_string()), ("total", total.to_string())],
    )
}

fn count_with(tally: &super::Tally, beside_meter: bool) -> String {
    let looked = tally.good + tally.redo;
    let some = |key: &str, n: usize| (n > 0).then(|| trn(key, n));
    let first = match (looked, tally.to_check) {
        (done, n) if n > 0 && (beside_meter || done == 0 && tally.unchanged > 0) => {
            vec![trn("ui.guided.count.to_check", n)]
        }
        (_, 0) => [
            some("ui.guided.count.good", tally.good),
            some("ui.guided.count.redo", tally.redo),
        ]
        .into_iter()
        .flatten()
        .collect(),
        (_, left) => vec![looked_label(looked, looked + left)],
    };
    let rest = [
        some("ui.guided.count.to_resume", tally.to_resume),
        some("ui.guided.count.unchanged", tally.unchanged),
    ];
    let parts: Vec<String> = first
        .into_iter()
        .chain(rest.into_iter().flatten())
        .collect();
    parts.join(", ")
}

fn row(review: &Review<'_>, request: &ReviewRequest) -> RequestRow {
    let state = review.state(request);
    let moved = state == RequestState::ToCheck && request.since_agreed.is_some();
    RequestRow {
        point: request.point,
        number: request.number,
        title: request.title.clone(),
        state,
        icon: state_icon(state),
        word: state_word(state),
        moved: moved.then(|| tr("ui.guided.moved")),
        selected: review.writing.selected == Some(Selected::Request(request.point)),
    }
}

/// "Core", "Tests", "Generated".
pub fn class_name(class: FileClass) -> String {
    tr(match class {
        FileClass::Core => "ui.guided.class.core",
        FileClass::Tests => "ui.guided.class.tests",
        FileClass::Generated => "ui.guided.class.generated",
    })
}

pub fn class_icon(class: FileClass) -> AppIcon {
    match class {
        FileClass::Core => AppIcon::CodePlace,
        FileClass::Tests => AppIcon::Tests,
        FileClass::Generated => AppIcon::Action,
    }
}

pub(super) fn files_of(guide: &ReviewGuide, class: FileClass) -> &[RestFile] {
    match class {
        FileClass::Core => &guide.rest.core,
        FileClass::Tests => &guide.rest.tests,
        FileClass::Generated => &guide.rest.generated,
    }
}

/// "1 file changed by hand".
pub(super) fn by_hand(files: &[RestFile]) -> Option<String> {
    let count = files.iter().filter(|file| file.by_hand).count();
    (count > 0).then(|| trn("ui.review.edits.files", count))
}

fn rest(review: &Review<'_>) -> Option<RestList> {
    let guide = review.guide;
    let more = guide.rest.more_files as usize;
    let note = match (guide.rest_gone, more) {
        (true, _) => Some(tr("ui.guided.rest_gone")),
        (false, 0) => None,
        (false, more) => Some(trn("ui.review.edits.more_files", more)),
    };
    let total = guide.rest.len() + more;
    if total == 0 && note.is_none() {
        return None;
    }
    let classes = [FileClass::Core, FileClass::Tests, FileClass::Generated];
    let rows: Vec<RestRow> = classes
        .into_iter()
        .filter_map(|class| {
            let files = files_of(guide, class);
            let seen = |file: &RestFile| review.writing.has_seen(&rest_key(file));
            (!files.is_empty()).then(|| RestRow {
                class,
                icon: class_icon(class),
                label: class_name(class),
                count: files_count(files.len()),
                by_hand: by_hand(files),
                seen: files.iter().all(seen),
                selected: review.writing.selected == Some(Selected::Code(class)),
            })
        })
        .collect();
    let names: Vec<String> = rows.iter().map(|row| row.label.to_lowercase()).collect();
    Some(RestList {
        title: tr(match guide.requests.is_empty() {
            true => "ui.guided.code",
            false => "ui.guided.rest",
        }),
        count: files_count(total),
        parts: crate::board::upper_first(&names.join(", ")),
        rows,
        note,
    })
}
