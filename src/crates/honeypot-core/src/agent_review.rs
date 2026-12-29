//! The review of a work by another agent (spec §8, "A review by an agent"): what was asked, how
//! it ended, its remarks and what became of each.
//!
//! A remark is the opinion of an agent. It becomes a point of the human only when they say so;
//! what happens next is read on the point, never copied here.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::event::{NoteSide, PlaceLines, PointPlace};
use crate::roles::{RoleFallback, RoleModel};
use crate::{ExecutionId, HarnessKind, KanbanColumn, ProjectId, RequestId, TokenUsage};

/// The most remarks one review gives.
pub const MAX_REMARKS: usize = 30;

/// The most agents that read the same work together.
pub const MAX_READERS: usize = 5;

/// The most characters the human adds to what a reviewer is told.
pub const MAX_INSTRUCTIONS: usize = 8_000;

/// The fewest reviews of known size a cost is worked out from.
pub const MIN_COST_SAMPLES: usize = 3;

/// How much a remark matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemarkSeverity {
    Grave,
    Medium,
    Light,
}

impl RemarkSeverity {
    /// Chosen for a correction unless the human says otherwise.
    pub fn is_chosen_at_first(self) -> bool {
        self != Self::Light
    }
}

/// The code a remark is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkPlace {
    /// The repository, when the task has several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repo: Option<String>,
    pub path: String,
    /// Of the new version. `None`: the whole file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<PlaceLines>,
}

/// One remark of the reviewer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Remark {
    /// Its number in the review, from 1.
    pub id: u32,
    pub severity: RemarkSeverity,
    pub title: String,
    /// What follows the title. May be empty.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<RemarkPlace>,
    /// The success criterion it is about, from 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub criterion: Option<u32>,
    /// The point of the human it is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub point: Option<u64>,
    /// The run of the reviewer that made it, when several read the work.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<ExecutionId>,
}

impl Remark {
    /// Nothing says what it is about: the human is told so.
    pub fn is_unplaced(&self) -> bool {
        self.place.is_none() && self.criterion.is_none()
    }

    /// The words of the point it becomes.
    pub fn words(&self) -> String {
        if self.text.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.text)
        }
    }

    /// The point it becomes: its words and what it is about. Without lines, the file is in the
    /// words.
    pub fn as_point(&self) -> (String, Option<PointPlace>) {
        let mut text = self.words();
        let Some(place) = &self.place else {
            return (text, None);
        };
        let Some(lines) = place.lines else {
            let repo = place.repo.iter().map(|r| format!(" ({r})"));
            text.push_str(&format!("\n\n`{}`{}", place.path, repo.collect::<String>()));
            return (text, None);
        };
        let place = PointPlace::Code {
            repo: place.repo.clone(),
            path: place.path.clone(),
            revision: None,
            side: NoteSide::New,
            lines,
            excerpt: String::new(),
        };
        (text, Some(place))
    }
}

/// The remark a point was made from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkRef {
    /// The run of the reviewer.
    pub review: ExecutionId,
    /// The number of the remark in this review.
    pub id: u32,
}

/// What the human decided of a remark.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RemarkOutcome {
    /// It became this point of the task. The point says the rest: kept, sent, answered, good.
    Point { point: u64 },
    Dismissed {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandledRemark {
    pub id: u32,
    pub at: Timestamp,
    pub outcome: RemarkOutcome,
}

/// Which changes the reviewer looks at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewScope {
    /// What the last batch of work brought.
    LastBatch,
    /// Everything the run changed.
    #[default]
    All,
}

/// Why a review gave nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ReviewFailure {
    /// The reviewer stopped before it gave its opinion, asked twice.
    NoVerdict,
    /// Its opinion could not be read, asked twice.
    InvalidAnswer,
    /// The service stopped meanwhile.
    Interrupted,
    /// The account has nothing left.
    OutOfQuota,
    /// Its account asks to sign in.
    SignedOut,
    /// It could not work: what its program said.
    Error { message: String },
}

impl ReviewFailure {
    /// The text of the catalogs. `Error` takes `message`.
    pub fn key(&self) -> &'static str {
        match self {
            Self::NoVerdict => "agent_review.failure.no_verdict",
            Self::InvalidAnswer => "agent_review.failure.invalid_answer",
            Self::Interrupted => "agent_review.failure.interrupted",
            Self::OutOfQuota => "agent_review.failure.out_of_quota",
            Self::SignedOut => "agent_review.failure.signed_out",
            Self::Error { .. } => "agent_review.failure.error",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AgentReviewState {
    Running,
    Done,
    Failed { reason: ReviewFailure },
    Stopped,
}

/// What the reviewer says of the whole work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReviewOpinion {
    Approved,
    ChangesRequested,
}

/// What the reviewer says of one criterion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewedCriterion {
    /// From 1.
    pub id: u32,
    pub passed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// One of the agents that read the work of a review.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewReader {
    pub execution: ExecutionId,
    pub agent: RoleModel,
    pub state: AgentReviewState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opinion: Option<ReviewOpinion>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
}

impl ReviewReader {
    pub fn is_running(&self) -> bool {
        self.state == AgentReviewState::Running
    }
}

/// The last review of a task, by one agent or by several that read the same work together: their
/// remarks make one list, and it ends with the last of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentReview {
    /// The run of the reviewer, the first one when there are several: it names the review. It is
    /// not one of the runs of the task.
    pub execution: ExecutionId,
    pub project: ProjectId,
    /// The run whose work it reads.
    pub reviewed: ExecutionId,
    /// The gate that waited when it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub request: Option<RequestId>,
    pub state: AgentReviewState,
    pub scope: ReviewScope,
    pub started_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Timestamp>,
    pub agent: RoleModel,
    /// It is not on what the human chose, and why.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<RoleFallback>,
    /// Asked at the launch, not with a click.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opinion: Option<ReviewOpinion>,
    /// One or two sentences on the whole.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    #[serde(default)]
    pub criteria: Vec<ReviewedCriterion>,
    /// The gravest first.
    #[serde(default)]
    pub remarks: Vec<Remark>,
    #[serde(default)]
    pub handled: Vec<HandledRemark>,
    /// Every agent that reads, the first one included. Empty from an older service.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub readers: Vec<ReviewReader>,
    /// What the human asked the reviewers to look at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instructions: Option<String>,
}

impl AgentReview {
    pub fn is_running(&self) -> bool {
        self.state == AgentReviewState::Running
    }

    /// Several agents read the work.
    pub fn is_shared(&self) -> bool {
        self.readers.len() > 1
    }

    pub fn reader(&self, run: &ExecutionId) -> Option<&ReviewReader> {
        self.readers.iter().find(|r| r.execution == *run)
    }

    /// The models that read, in the order the human chose them.
    pub fn agents(&self) -> Vec<&RoleModel> {
        match self.readers.is_empty() {
            true => vec![&self.agent],
            false => self.readers.iter().map(|r| &r.agent).collect(),
        }
    }

    /// The runs that still read.
    pub fn running(&self) -> Vec<ExecutionId> {
        let running = self.readers.iter().filter(|r| r.is_running());
        running.map(|r| r.execution.clone()).collect()
    }

    pub fn remark(&self, id: u32) -> Option<&Remark> {
        self.remarks.iter().find(|r| r.id == id)
    }

    pub fn outcome_of(&self, id: u32) -> Option<&HandledRemark> {
        self.handled.iter().find(|h| h.id == id)
    }

    /// The remarks the human decided nothing of: the count every screen shows.
    pub fn open_remarks(&self) -> impl Iterator<Item = &Remark> {
        let open = |remark: &&Remark| self.outcome_of(remark.id).is_none();
        self.remarks.iter().filter(open)
    }

    /// Where the task stands, knowing where its runs put it. While the reviewer works, the task
    /// advances without the human. After it, a gate says that they are waited for; a run that
    /// ended without one has only the remarks to say it.
    pub fn column(&self, runs: KanbanColumn) -> KanbanColumn {
        use KanbanColumn as C;
        match runs {
            C::ToReview | C::Done | C::Failed | C::Cancelled if self.is_running() => C::InProgress,
            C::Done if self.request.is_none() && self.open_remarks().next().is_some() => {
                C::ToReview
            }
            column => column,
        }
    }
}

/// A review that ended, for what the next ones may cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PastReview {
    pub execution: ExecutionId,
    pub project: ProjectId,
    pub harness: HarnessKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Only a review that went to its end counts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tokens: Option<TokenUsage>,
}

/// What a review costs, from those that are known.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewCost {
    /// Tokens, read and written together.
    pub low: u64,
    pub high: u64,
    pub samples: u32,
}

impl ReviewCost {
    /// `None` under [`MIN_COST_SAMPLES`]: nothing is made up.
    pub fn of(totals: impl IntoIterator<Item = u64>) -> Option<Self> {
        let totals: Vec<u64> = totals.into_iter().collect();
        if totals.len() < MIN_COST_SAMPLES {
            return None;
        }
        Some(Self {
            low: *totals.iter().min()?,
            high: *totals.iter().max()?,
            samples: u32::try_from(totals.len()).unwrap_or(u32::MAX),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cost_needs_three_known_reviews() {
        assert_eq!(ReviewCost::of([40_000, 90_000]), None);
        assert_eq!(
            ReviewCost::of([60_000, 90_000, 40_000]),
            Some(ReviewCost {
                low: 40_000,
                high: 90_000,
                samples: 3
            })
        );
    }

    #[test]
    fn a_remark_without_lines_names_its_file_in_its_words() {
        let mut remark = Remark {
            id: 1,
            severity: RemarkSeverity::Grave,
            title: "Accents".into(),
            text: "Not found.".into(),
            place: Some(RemarkPlace {
                repo: None,
                path: "src/search.ts".into(),
                lines: None,
            }),
            criterion: None,
            point: None,
            by: None,
        };
        let (text, place) = remark.as_point();
        assert_eq!(text, "Accents\n\nNot found.\n\n`src/search.ts`");
        assert_eq!(place, None);
        let lines = Some(PlaceLines { start: 31, end: 31 });
        remark.place.as_mut().unwrap().lines = lines;
        let (text, place) = remark.as_point();
        assert_eq!(text, "Accents\n\nNot found.");
        assert!(place.is_some_and(|p| p.bounded().is_some()));
    }

    #[test]
    fn a_remark_without_place_nor_criterion_is_marked() {
        let mut remark = Remark {
            id: 1,
            severity: RemarkSeverity::Grave,
            title: "Accents".into(),
            text: String::new(),
            place: None,
            criterion: None,
            point: Some(4),
            by: None,
        };
        assert!(remark.is_unplaced());
        assert_eq!(remark.words(), "Accents");
        remark.criterion = Some(1);
        assert!(!remark.is_unplaced());
    }
}
