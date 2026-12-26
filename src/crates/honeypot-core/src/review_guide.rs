//! What a review shows, request by request (spec §8 "Reviewing the result"): the points of the
//! run with their code, then the changes that belong to none of them.
//!
//! What an agent thinks of a point is shown as the agent's: it never counts as the opinion of
//! the human.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::{EditedFile, FileChange};
use crate::file_class::FileClass;
use crate::projection::{BatchEntry, PointAnswer, PointState, TaskPoint, TaskRecord};
use crate::{ExecutionId, ItemStatus, RequestId};

/// Where a request is in the review that waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RequestState {
    ToCheck,
    /// The human found it good in this review.
    Good,
    /// The human wants it done again, in this review.
    Redo,
    /// No agent answered, or the human refused it before.
    ToResume,
    /// Found good in an earlier review, and none of its files changed since.
    Unchanged,
}

/// The code of a request in one repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RequestCode {
    pub repo: String,
    /// What to give to the diff route.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub to: Option<String>,
    pub files: Vec<EditedFile>,
    /// Those that are not in `files`, which has a limit.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_files: u32,
    /// The code of that time is gone: `files` says nothing.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // The signature serde asks for.
fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// What a reviewing agent says of a point.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointVerdict {
    pub id: u64,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One point of the run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewRequest {
    pub point: u64,
    /// What the human calls it.
    pub number: u32,
    pub title: String,
    /// From 1.
    pub round: u32,
    pub state: RequestState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer: Option<PointAnswer>,
    /// What the answer brings to be believed: all that follows its first paragraph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    /// What the human wrote the last time they sent it back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent_back: Option<String>,
    /// The criteria of the task a reviewing agent tied to it ([`ReviewCriterion::id`]).
    #[serde(default)]
    pub criteria: Vec<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<PointVerdict>,
    #[serde(default)]
    pub repos: Vec<RequestCode>,
    /// The points that advanced in the same folder meanwhile: this code is theirs too.
    #[serde(default)]
    pub mixed_with: Vec<u64>,
    /// The human found it good, and these files of it changed since. Empty: something may have
    /// changed, HoneyPot cannot tell what.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since_agreed: Option<Vec<RequestCode>>,
}

/// A changed file that belongs to no request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestFile {
    pub repo: String,
    #[serde(flatten)]
    pub file: EditedFile,
    /// Somebody changed it by hand while a review waited.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub by_hand: bool,
}

/// The changes no request explains.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewRest {
    pub core: Vec<RestFile>,
    pub tests: Vec<RestFile>,
    pub generated: Vec<RestFile>,
    /// Changed files that are in none of the lists, which have a limit.
    #[serde(skip_serializing_if = "is_zero")]
    pub more_files: u32,
}

impl ReviewRest {
    pub fn add(&mut self, class: FileClass, file: RestFile) {
        match class {
            FileClass::Core => self.core.push(file),
            FileClass::Tests => self.tests.push(file),
            FileClass::Generated => self.generated.push(file),
        }
    }

    pub fn len(&self) -> usize {
        self.core.len() + self.tests.len() + self.generated.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// What a reviewing agent says of a criterion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CriterionOpinion {
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The agent.
    pub by: String,
}

/// A success criterion of the task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCriterion {
    /// Its place in the task, from 1.
    pub id: u32,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verdict: Option<CriterionOpinion>,
    #[serde(default)]
    pub points: Vec<u64>,
}

/// What a review shows.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReviewGuide {
    /// The review that waits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestId>,
    /// The human answered a review of this run before.
    pub again: bool,
    /// The last batch, with its text.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batch: Option<BatchEntry>,
    /// Those the human sent back first.
    pub requests: Vec<ReviewRequest>,
    pub rest: ReviewRest,
    /// The changes outside the requests cannot be read any more.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub rest_gone: bool,
    pub criteria: Vec<ReviewCriterion>,
    /// The points an approval leaves behind: it needs a choice for them.
    pub open_points: Vec<u64>,
}

/// What the code says of a point the human found good.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SinceAgreed {
    Same,
    /// Or nothing tells that they did not.
    Moved,
}

/// `answered`: when the human answered the last review of the run.
pub fn request_state(
    point: &TaskPoint,
    state: PointState,
    answered: Option<Timestamp>,
    code: SinceAgreed,
) -> RequestState {
    let now = |at: Timestamp| answered.is_none_or(|answered| at > answered);
    match (state, point.opinion()) {
        (PointState::Good, _) if code == SinceAgreed::Moved => RequestState::ToCheck,
        (PointState::Good, Some(opinion)) if !now(opinion.at) => RequestState::Unchanged,
        (PointState::Good, _) => RequestState::Good,
        (PointState::ToCheck, _) => RequestState::ToCheck,
        (PointState::ToResume, Some(opinion)) if !opinion.good && now(opinion.at) => {
            RequestState::Redo
        }
        _ => RequestState::ToResume,
    }
}

/// The points an approval would leave behind: not done, or refused.
pub fn open_points(record: &TaskRecord, live: impl Fn(&ExecutionId) -> bool) -> Vec<u64> {
    let open = |point: &&TaskPoint| {
        use PointState as S;
        let state = crate::projection::point_state(point, &live);
        matches!(state, S::ToResume | S::Available | S::Sent | S::Doing)
    };
    record.points.iter().filter(open).map(|p| p.id).collect()
}

/// The points a review of `run` is about: the last time they went out, it was to this run or to one
/// below it. The dropped ones are not shown.
pub fn points_of<'a>(record: &'a TaskRecord, run: &ExecutionId) -> Vec<&'a TaskPoint> {
    let below = record.runs_below(run);
    let ours = |id: &ExecutionId| id == run || below.iter().any(|e| e.execution == *id);
    let mut points: Vec<&TaskPoint> = record.points.iter().collect();
    points.retain(|point| {
        let round = point.rounds.last().filter(|r| r.received_at.is_some());
        point.item.status != ItemStatus::Dropped
            && round.is_some_and(|round| {
                let worker = round.worker.as_ref().map(|w| &w.execution);
                round.execution.iter().chain(worker).any(ours)
            })
    });
    points
}

/// The answer without its first paragraph.
pub fn proof(answer: &str) -> Option<String> {
    let (_, proof) = answer.trim().split_once("\n\n")?;
    let proof = proof.trim();
    (!proof.is_empty()).then(|| proof.to_owned())
}

/// Whether two changes are about the same file, renamed or not.
pub fn same_file(a: &EditedFile, b: &EditedFile) -> bool {
    let names = |file: &'_ EditedFile, path: &str| {
        let former = file
            .from
            .as_deref()
            .filter(|_| file.change == FileChange::Renamed);
        file.path == path || former == Some(path)
    };
    names(a, &b.path) || b.from.as_deref().is_some_and(|from| names(a, from))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projection::SentTo;

    fn at(second: i64) -> Timestamp {
        Timestamp::from_second(second).unwrap()
    }

    fn judged(good: bool, when: i64) -> TaskPoint {
        let mut point = TaskPoint::new(1, at(1), "Menu", false);
        let run = ExecutionId::from("run");
        let sent = SentTo {
            execution: &run,
            message: None,
        };
        point.send(at(2), sent);
        point.judge(at(when), good, None, None);
        point
    }

    #[test]
    fn an_opinion_of_this_review_and_one_of_an_earlier_review_are_not_the_same() {
        let of =
            |point: &TaskPoint, state, answered, code| request_state(point, state, answered, code);
        let (good, bad) = (judged(true, 10), judged(false, 10));
        let (before, after) = (Some(at(5)), Some(at(20)));
        let same = SinceAgreed::Same;
        assert_eq!(of(&good, PointState::Good, None, same), RequestState::Good);
        assert_eq!(
            of(&good, PointState::Good, before, same),
            RequestState::Good
        );
        assert_eq!(
            of(&good, PointState::Good, after, same),
            RequestState::Unchanged
        );
        assert_eq!(
            of(&good, PointState::Good, after, SinceAgreed::Moved),
            RequestState::ToCheck
        );
        assert_eq!(
            of(&bad, PointState::ToResume, before, same),
            RequestState::Redo
        );
        assert_eq!(
            of(&bad, PointState::ToResume, after, same),
            RequestState::ToResume
        );
    }

    #[test]
    fn the_proof_is_what_follows_the_first_paragraph() {
        assert_eq!(proof("Done."), None);
        assert_eq!(
            proof("Done.\n\n`npm test`: 48 pass.\n").as_deref(),
            Some("`npm test`: 48 pass.")
        );
    }

    #[test]
    fn a_renamed_file_is_known_by_both_names() {
        let file = |path: &str, from: Option<&str>| EditedFile {
            path: path.into(),
            from: from.map(str::to_owned),
            change: match from {
                Some(_) => FileChange::Renamed,
                None => FileChange::Modified,
            },
            added: 0,
            removed: 0,
        };
        assert!(same_file(&file("a", None), &file("b", Some("a"))));
        assert!(same_file(&file("b", Some("a")), &file("a", None)));
        assert!(!same_file(&file("a", None), &file("b", None)));
    }
}
