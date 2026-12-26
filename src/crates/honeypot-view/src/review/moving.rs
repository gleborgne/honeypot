//! Going from one request to the next: what is open first, what follows "It is good", up and down.

use honeypot_core::FileClass;
use honeypot_core::review_guide::{RequestState, ReviewGuide, ReviewRequest};
use honeypot_i18n::trf;

use super::column::files_of;
use super::{Review, Selected};

const CLASSES: [FileClass; 3] = [FileClass::Core, FileClass::Tests, FileClass::Generated];

/// The first request to review; else the first one that is not settled, the first request, the
/// first part of the code. `None`: the review has nothing but its text.
pub(super) fn first(
    guide: &ReviewGuide,
    state: impl Fn(&ReviewRequest) -> RequestState,
) -> Option<Selected> {
    use RequestState as S;
    let of = |wanted: &[S]| {
        let mut all = guide.requests.iter();
        all.find(|request| wanted.contains(&state(request)))
    };
    let request = of(&[S::ToCheck])
        .or_else(|| of(&[S::ToResume, S::Redo]))
        .or_else(|| guide.requests.first());
    let code = || {
        let mut classes = CLASSES.into_iter();
        classes.find(|class| !files_of(guide, *class).is_empty())
    };
    request
        .map(|request| Selected::Request(request.point))
        .or_else(|| code().map(Selected::Code))
}

/// What is selected when the review opens.
pub fn opening(review: &Review<'_>) -> Option<Selected> {
    first(review.guide, |request| review.state(request))
}

/// After "It is good" on `point`: the next request to review, from there and round to the top.
/// `None`: there is no other one, the screen stays where it is.
pub fn after_good(review: &Review<'_>, point: u64) -> Option<Selected> {
    let requests = &review.guide.requests;
    let at = requests.iter().position(|r| r.point == point)?;
    let mut round = requests[at + 1..].iter().chain(&requests[..at]);
    let next = round.find(|request| review.state(request) == RequestState::ToCheck)?;
    Some(Selected::Request(next.point))
}

/// The lines the arrows go through: those of the column that show.
fn lines(review: &Review<'_>) -> Vec<Selected> {
    let folded = |request: &&ReviewRequest| {
        review.state(request) == RequestState::Unchanged && !review.writing.unfolded
    };
    let requests = &review.guide.requests;
    let (unchanged, live): (Vec<_>, Vec<_>) =
        (requests.iter()).partition(|r| review.state(r) == RequestState::Unchanged);
    let shown = live.into_iter().chain(unchanged).filter(|r| !folded(r));
    let code = CLASSES.into_iter().filter(|class| {
        let files = files_of(review.guide, *class);
        !files.is_empty()
    });
    shown
        .map(|request| Selected::Request(request.point))
        .chain(code.map(Selected::Code))
        .collect()
}

/// The line under (`down`) or over the selected one. `None` at each end.
pub fn beside(review: &Review<'_>, down: bool) -> Option<Selected> {
    let lines = lines(review);
    let at = (review.writing.selected).and_then(|now| lines.iter().position(|line| *line == now));
    match (at, down) {
        (Some(at), true) => lines.get(at + 1),
        (Some(at), false) => lines.get(at.checked_sub(1)?),
        (None, true) => lines.first(),
        (None, false) => lines.last(),
    }
    .copied()
}

/// The bar of the phone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Progress {
    /// "request 3 of 4".
    pub text: String,
    /// From 1.
    pub at: usize,
    pub total: usize,
    /// For each request of the bar, whether nothing is left to say of it.
    pub done: Vec<bool>,
}

/// `None` on the code, and on a request that did not change since it was found good: the bar
/// does not count those.
pub fn progress(review: &Review<'_>) -> Option<Progress> {
    let Some(Selected::Request(point)) = review.writing.selected else {
        return None;
    };
    let requests = review.guide.requests.iter();
    let counted: Vec<_> = requests
        .filter(|r| review.state(r) != RequestState::Unchanged)
        .collect();
    let at = counted.iter().position(|r| r.point == point)? + 1;
    let total = counted.len();
    let done = |request: &&ReviewRequest| {
        matches!(
            review.state(request),
            RequestState::Good | RequestState::Redo
        )
    };
    Some(Progress {
        text: trf(
            "ui.guided.progress",
            &[("at", at.to_string()), ("total", total.to_string())],
        ),
        at,
        total,
        done: counted.iter().map(done).collect(),
    })
}
