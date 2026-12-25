//! The guided review: the requests of the human one by one, the rest of the code, then the
//! decision. Pure functions: the PC and the phone draw what they say and add no word.
//!
//! [`Review`] holds what the service answered and what the human is doing ([`Writing`]); every
//! function reads it. A point found good a moment ago counts at once, before the service says so.

use std::collections::BTreeMap;

use honeypot_client::board::BoardTask;
use honeypot_client::{ReviewCode, VerdictView};
use honeypot_core::projection::PointView;
use honeypot_core::review_guide::{RequestState, ReviewGuide, ReviewRequest};
use honeypot_i18n::{tr, trn};
use jiff::Timestamp;

use crate::points::point_name;
use crate::style::AppIcon;

mod after;
mod batch;
mod code;
mod column;
mod corrections;
mod criteria;
mod foot;
mod moving;
mod open_points;
mod refusals;
mod request;
mod shown;
mod writing;

pub use after::{After, after_approval, after_corrections};
pub use batch::{BatchBlock, ReviewerWords};
pub use code::{CodeBlock, CodeFile, CodeRepo, Reads, Scope, code};
pub use column::{
    Column, Folded, RequestList, RequestRow, RestList, RestRow, class_icon, class_name, column,
};
pub use corrections::{CorrectionsPanel, HandEdits, Leaving, LeavingKind, corrections_panel};
pub use criteria::{CriteriaList, CriterionRow};
pub use foot::{Button, Foot, FootGesture, MenuLine, foot};
pub use moving::{Progress, after_good, beside, opening, progress};
pub use open_points::{
    Approval, OpenLine, OpenPointsPanel, approve, keeps_draft, open_points_panel,
};
pub use refusals::{Answering, Refusal, RefusalButton, Way, is_approved, is_other_code, refusal};
pub use request::{AgentOpinion, OpenRequest, RequestGesture, Said, open_request};
pub use shown::{
    answers, can_send_anyway, code_of_files, is_of, known_documents, pending, same_code,
};
pub use writing::{Conflict, FileKey, NotSaved, Panel, Selected, Writing};

/// What the texts of a review are made from.
#[derive(Debug, Clone, Copy)]
pub struct Review<'a> {
    pub guide: &'a ReviewGuide,
    /// Its points hold the texts, the places and the pictures.
    pub task: &'a BoardTask,
    pub writing: &'a Writing,
    /// The state of the code when it was read: its revision goes with every answer.
    pub code: Option<&'a ReviewCode>,
    /// What the reviewing agent said of the whole work.
    pub verdict: Option<&'a VerdictView>,
    /// The documents on the screen: name -> version.
    pub documents: &'a BTreeMap<String, u32>,
    /// There is a checkpoint to go back to.
    pub rollback: bool,
    /// The short words: a phone, or a narrow window.
    pub narrow: bool,
    pub now: Timestamp,
}

/// How many requests are in each state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Tally {
    to_check: usize,
    good: usize,
    redo: usize,
    to_resume: usize,
    unchanged: usize,
}

impl Review<'_> {
    /// Where a request is, with what the human just said of it.
    pub fn state(&self, request: &ReviewRequest) -> RequestState {
        self.writing.judged(request.point).unwrap_or(request.state)
    }

    pub(crate) fn request(&self, point: u64) -> Option<&ReviewRequest> {
        self.guide.requests.iter().find(|r| r.point == point)
    }

    fn point(&self, id: u64) -> Option<&PointView> {
        self.task.points.iter().find(|p| p.is(id))
    }

    /// The numbers the human knows, for these ids, in the order of the numbers.
    fn numbers(&self, ids: &[u64]) -> Vec<u32> {
        let number = |id: &u64| {
            let request = self.request(*id).map(|r| r.number);
            request.or_else(|| self.point(*id).map(|p| p.number))
        };
        let mut numbers: Vec<u32> = ids.iter().filter_map(number).collect();
        numbers.sort_unstable();
        numbers
    }

    /// "12 and 14".
    fn listed(&self, ids: &[u64]) -> String {
        let numbers = self.numbers(ids);
        crate::thread::listed(&numbers.iter().map(u32::to_string).collect::<Vec<_>>())
    }

    fn tally(&self) -> Tally {
        let mut tally = Tally::default();
        for request in &self.guide.requests {
            *(match self.state(request) {
                RequestState::ToCheck => &mut tally.to_check,
                RequestState::Good => &mut tally.good,
                RequestState::Redo => &mut tally.redo,
                RequestState::ToResume => &mut tally.to_resume,
                RequestState::Unchanged => &mut tally.unchanged,
            }) += 1;
        }
        tally
    }

    /// The points an approval leaves behind, with what the human just said.
    fn open_points(&self) -> Vec<u64> {
        let state = |id: u64| self.writing.judged(id);
        let mut open = self.guide.open_points.clone();
        open.retain(|id| state(*id).is_none_or(|state| state == RequestState::Redo));
        let requests = self.guide.requests.iter().map(|r| r.point);
        let refused = requests.filter(|id| state(*id) == Some(RequestState::Redo));
        let refused: Vec<u64> = refused.filter(|id| !open.contains(id)).collect();
        open.extend(refused);
        open
    }

    /// The revision of the code on the screen.
    fn seen(&self) -> Option<String> {
        self.code.and_then(|code| code.revision.clone())
    }
}

/// "to review", "reviewed", "to do again", "to resume".
pub fn state_word(state: RequestState) -> String {
    tr(match state {
        RequestState::ToCheck => "ui.guided.state.to_check",
        RequestState::Good => "ui.guided.state.good",
        RequestState::Redo => "ui.guided.state.redo",
        RequestState::ToResume => "ui.guided.state.to_resume",
        RequestState::Unchanged => "ui.guided.state.unchanged",
    })
}

pub fn state_icon(state: RequestState) -> AppIcon {
    match state {
        RequestState::ToCheck => AppIcon::Asking,
        RequestState::Good | RequestState::Unchanged => AppIcon::Check,
        RequestState::Redo => AppIcon::Rollback,
        RequestState::ToResume => AppIcon::CircleTodo,
    }
}

fn request_name(request: &ReviewRequest) -> String {
    point_name(request.number)
}

/// "2 files".
fn files_count(count: usize) -> String {
    trn("ui.glance.files.count", count)
}

#[cfg(test)]
mod tests;
