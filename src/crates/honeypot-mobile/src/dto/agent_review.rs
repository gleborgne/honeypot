//! The review of a task by an agent: asked, running, and what it says.
//!
//! Every word comes from `honeypot_view::agent_review`, the same as on the PC.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{Confirm, DiffView};

/// Which changes the reviewer looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ReviewScopeView {
    All,
    LastBatch,
}

/// What the page of the task says of the review.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewEntryView {
    /// "Review in progress · Reviewer, 3 min".
    pub running: Option<ReviewRunningView>,
    /// "The review failed: …".
    pub failed: Option<String>,
    /// "Reviewer: 3 remarks, 1 of them serious.": it opens them.
    pub opinion: Option<String>,
    pub ask: Option<ReviewAskView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewRunningView {
    /// The review, sent back with [`StopReviewBody`].
    pub review: String,
    pub text: String,
    /// The name of the button that stops it.
    pub stop: String,
}

/// "Ask for a review", or "Start the review again".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewAskView {
    pub label: String,
    /// The last one failed: it starts again at once, on this scope. `None`: the form opens.
    pub again: Option<ReviewScopeView>,
    /// With `again`: the agents it failed on, [`ReviewModelView::id`].
    pub readers: Vec<String>,
    /// Why it cannot be pressed.
    pub problem: Option<String>,
}

/// `GET /api/tasks/{id}/review`. `form` may come with the `opinion` on an older work. Nothing at
/// all: no review was done, and none can be asked for now.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentReviewView {
    pub task: String,
    pub title: String,
    pub form: Option<ReviewFormView>,
    pub running: Option<ReviewReadingView>,
    pub failed: Option<String>,
    pub ask: Option<ReviewAskView>,
    pub opinion: Option<ReviewOpinionView>,
    /// The reading of the work by the human that waits: "Review" opens it.
    pub request: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewFormView {
    /// What the reviewer reads, does not see, and does not do.
    pub lead: String,
    /// "Agent", over the models.
    pub model_label: String,
    /// The chosen one is marked. Empty: nobody can review now.
    pub models: Vec<ReviewModelView>,
    /// "What it reads".
    pub scope_label: String,
    /// One or two. With one there is nothing to choose.
    pub scopes: Vec<ReviewScopeChoice>,
    /// Why no review can start, whatever the model.
    pub problem: Option<String>,
    pub start: String,
    /// The most agents that review together.
    pub most: usize,
    /// "What they should look at", over the field.
    pub instructions_label: String,
    pub instructions_hint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewModelView {
    /// Sent back as is.
    pub id: String,
    /// "Claude, Opus".
    pub name: String,
    /// "recommended".
    pub note: Option<String>,
    pub chosen: bool,
    /// What a review with it uses, or that nobody knows.
    pub cost: String,
    /// The model of the role cannot work now, and why.
    pub fallback: Option<String>,
    pub problem: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewScopeChoice {
    pub scope: ReviewScopeView,
    /// "The whole task".
    pub title: String,
    /// "12 files".
    pub detail: String,
    pub chosen: bool,
}

/// The review runs.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewReadingView {
    pub bar: ReviewRunningView,
    /// What it reads, and that the human need not wait.
    pub text: String,
    /// Where each reviewer is, when there are several.
    pub readers: Vec<String>,
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SeverityView {
    Grave,
    Medium,
    Light,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewOpinionView {
    /// The review, sent back with [`DecideRemarksBody`].
    pub review: String,
    /// "Reviewer, Claude Opus, 6 min".
    pub by: String,
    /// "6 min", in the header.
    pub time: String,
    /// It read the work before the last correction.
    pub before: Option<String>,
    pub fallback: Option<String>,
    /// Markdown.
    pub summary: Option<String>,
    pub remarks: Vec<RemarkView>,
    /// `None`: nothing is left to decide.
    pub decide: Option<DecideView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RemarkView {
    pub id: u32,
    pub title: String,
    /// "Claude Opus": who made it, when several agents reviewed.
    pub by: Option<String>,
    pub text: Option<String>,
    pub severity: SeverityView,
    /// "serious", "medium", "minor".
    pub severity_word: String,
    /// "src/search.ts, line 31", "Criterion 2: The search works by name".
    pub place: Option<String>,
    /// `place` opens the code: `GET /api/tasks/{id}/review/code/{remark}`.
    pub opens: bool,
    /// "no place".
    pub unplaced: Option<String>,
    /// At first: the human ticks and unticks on the phone.
    pub ticked: bool,
    /// `None`: still to decide, it has a box.
    pub became: Option<RemarkBecame>,
    /// The name of the box.
    pub label: String,
}

/// What the human decided of a remark.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RemarkBecame {
    /// "Point 14, to check", "Dismissed: translated with the texts".
    pub text: String,
    /// The point to open.
    #[ts(type = "number | null")]
    pub point: Option<u64>,
}

/// The buttons under the remarks. Each list goes by the number of ticked ones, from none to all.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DecideView {
    pub fix: Vec<String>,
    /// To ask before "fix"; the body then carries `confirmed`.
    pub confirm: Option<Confirm>,
    pub keep: String,
    /// "Dismiss".
    pub dismiss: String,
    /// "Dismiss 2 remarks": the title of its sheet.
    pub dismiss_titles: Vec<String>,
    pub why: String,
    pub hints: Vec<String>,
    /// For the remark that alone is not ticked: "The last one stays here."
    pub stays: Vec<RemarkStays>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RemarkStays {
    pub remark: u32,
    pub text: String,
}

/// `GET /api/tasks/{id}/review/code/{remark}`: the changes of the file a remark is about. 409
/// `place_gone`: they no longer hold it, or several repositories do.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RemarkCodeView {
    pub title: String,
    pub place: String,
    pub diff: DiffView,
    /// Where the place starts: a line of the first file, from 0. `None`: the whole file.
    pub at: Option<u32>,
}

/// `POST /api/tasks/{id}/review`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartReviewBody {
    /// Like [`super::MessageBody::key`].
    pub key: String,
    /// [`ReviewModelView::id`] of each agent that reviews; empty: the model of the role, or
    /// those of the review that starts again. One that is no longer offered: 409
    /// `state_changed`.
    #[serde(default)]
    pub readers: Vec<String>,
    /// What to look at first, in the words of the human.
    #[serde(default)]
    pub instructions: Option<String>,
    pub scope: ReviewScopeView,
}

/// `POST /api/tasks/{id}/review/stop`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StopReviewBody {
    pub key: String,
    /// The review on the screen. Another one runs: 409 `state_changed`.
    pub review: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RemarkGesture {
    Fix,
    Keep,
    Dismiss,
}

/// `POST /api/tasks/{id}/review/remarks`. Answers [`Said`]. 409 `state_changed`: another review
/// took its place; 409 `already_answered`: a decision was made elsewhere meanwhile.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct DecideRemarksBody {
    pub key: String,
    /// The review on the screen.
    pub review: String,
    pub remarks: Vec<u32>,
    pub action: RemarkGesture,
    /// Why they are dismissed.
    #[serde(default)]
    pub reason: Option<String>,
    /// The human said yes to `DecideView::confirm`.
    #[serde(default)]
    pub confirmed: bool,
}

/// What was done, ready to show.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Said {
    pub text: String,
}

/// The option "a review at the end" of a launch.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewAtLaunchView {
    /// "Ask for a review at the end".
    pub label: String,
    /// The last answer of the human for this project.
    pub ticked: bool,
    /// "Claude, Sonnet": who would review.
    pub model: Option<String>,
    pub detail: String,
    /// Shown once ticked. `None`: not known.
    pub cost: Option<String>,
    pub fallback: Option<String>,
    /// Nobody can review now: the box cannot be ticked.
    pub problem: Option<String>,
}
