//! The points of a task: the numbered remarks the human leaves on it.
//!
//! Every word comes from `honeypot_view::points`, the same as on the PC.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ImageBody;

/// Where a point is; `private` for one only the human sees. It chooses the icon of the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PointMark {
    ToCheck,
    ToResume,
    Sent,
    Doing,
    Available,
    Good,
    Dropped,
    Private,
}

/// A point of the task, or one only the human sees.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum PointKeyView {
    Shared {
        #[ts(type = "number")]
        id: u64,
    },
    Private {
        id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointRowView {
    pub key: PointKeyView,
    /// `None` for a private point.
    pub number: Option<u32>,
    pub mark: PointMark,
    /// "To review", for a reader.
    pub state: String,
    pub title: String,
    /// "menu.tsx, line 48".
    pub place: Option<String>,
    pub line: Option<String>,
    pub side: Option<String>,
    /// "Leaves with the next batch".
    pub leaves: Option<String>,
    /// "Cancel", beside `leaves`.
    pub cancel: Option<String>,
    /// The name of its box; `None`: it has none.
    pub tick: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointGroupView {
    pub mark: PointMark,
    pub title: String,
    #[ts(type = "number")]
    pub count: usize,
    pub why: String,
    pub rows: Vec<PointRowView>,
}

/// "5 handled", folded.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ClosedPointsView {
    pub title: String,
    pub detail: String,
    pub rows: Vec<PointRowView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EmptyPointsView {
    pub title: String,
    pub what: String,
}

/// A picture of the task a point shows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[ts(export)]
pub struct PointPictureView {
    /// What a form sends back to keep it.
    pub file: String,
    /// "picture 1".
    pub label: String,
    /// Read with the key of the phone.
    pub url: String,
}

/// The words around the pictures of a form.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PictureWordsView {
    /// "Photo".
    pub photo: String,
    /// "Another photo", once there is one.
    pub other: String,
    /// "Remove".
    pub remove: String,
}

/// The words of the form of a new point.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct NoteWordsView {
    pub title: String,
    pub placeholder: String,
    /// "Share with the task".
    pub share: String,
    /// "Keep for me".
    pub keep: String,
    pub foot_share: String,
    pub foot_keep: String,
    pub save: String,
    pub close: String,
    pub pictures: PictureWordsView,
    /// Sent as soon as it is noted, for a shared point. `None`: nobody works now.
    pub send: Option<PointSendView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointSendView {
    /// "Send to Dev".
    pub label: String,
    pub way: PointWayView,
}

/// `GET /api/tasks/{id}/points`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointsView {
    pub title: String,
    pub task: String,
    pub count: Option<String>,
    /// `None` on a closed task.
    pub add: Option<String>,
    pub note: NoteWordsView,
    pub groups: Vec<PointGroupView>,
    pub closed: Option<ClosedPointsView>,
    pub empty: Option<EmptyPointsView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TaskToCheckView {
    pub task: String,
    pub title: String,
    pub project: String,
    pub count: String,
    pub open: String,
    pub rows: Vec<PointRowView>,
}

/// `GET /api/points`: the points to review, across the tasks.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ToCheckView {
    pub title: String,
    #[ts(type = "number")]
    pub count: usize,
    pub hint: String,
    pub all: String,
    pub tasks: Vec<TaskToCheckView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PointGestureKind {
    Good,
    Redo,
    Complete,
    TakeBack,
    Edit,
    Share,
    CancelPromise,
    Drop,
    Restore,
    Recheck,
    Delete,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointGestureView {
    pub kind: PointGestureKind,
    pub label: String,
    pub hint: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointPlaceView {
    pub text: String,
    /// What was selected.
    pub excerpt: Option<String>,
    /// The excerpt is code, or what a terminal said.
    pub code: bool,
    /// The page of the phone it opens. `None`: it opens on the PC only.
    pub href: Option<String>,
}

/// Markdown under its own title: a proof.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointProofView {
    pub title: String,
    pub text: String,
    pub pictures: Vec<PointPictureView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointAnswerView {
    /// "Dev, yesterday at 17:20".
    pub head: String,
    pub text: String,
    pub pictures: Vec<PointPictureView>,
    pub proof: Option<PointProofView>,
    pub checked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointOpinionView {
    pub good: bool,
    pub text: String,
    pub note: Option<String>,
    /// Those of the note.
    pub pictures: Vec<PointPictureView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointRoundView {
    pub title: String,
    pub sent: Option<String>,
    pub answer: Option<PointAnswerView>,
    pub waiting: Option<String>,
    pub opinion: Option<PointOpinionView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointLinkView {
    pub id: String,
    pub label: String,
}

/// The form of "Do again", or of a change of the text.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointFormView {
    pub title: String,
    /// The text to start from.
    pub text: String,
    pub placeholder: String,
    pub save: String,
    pub cancel: String,
    pub foot: String,
    /// The pictures of the text the form starts from.
    pub pictures: Vec<PointPictureView>,
    pub words: PictureWordsView,
}

/// `GET /api/tasks/{id}/points/{point}` and `GET /api/tasks/{id}/private-points/{point}`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointPageView {
    pub key: PointKeyView,
    /// "Point 14"; the word of a private one.
    pub name: String,
    /// The request on one line.
    pub title: String,
    pub task: String,
    pub mark: PointMark,
    pub state: String,
    pub asked: String,
    pub asked_at: String,
    /// Markdown.
    pub text: String,
    /// Those of the request.
    pub pictures: Vec<PointPictureView>,
    pub place: Option<PointPlaceView>,
    pub rounds: Vec<PointRoundView>,
    pub ended: Option<String>,
    pub moved_to: Option<PointLinkView>,
    pub leaves: Option<String>,
    /// The buttons at the bottom.
    pub main: Vec<PointGestureView>,
    /// Behind "…".
    pub menu: Vec<PointGestureView>,
    pub menu_label: String,
    /// With the gestures `redo` and `complete`.
    pub redo: Option<PointFormView>,
    /// With the gesture `edit`.
    pub edit: Option<PointFormView>,
    /// A private point only: what to say while its deletion is held, before it leaves.
    pub delete_held: Option<PointHeldView>,
}

/// A deletion nothing brings back: the page holds the call while "Undo" shows.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointHeldView {
    pub text: String,
    pub undo: String,
    pub undone: String,
}

/// The call that takes a gesture back, sent as it came to `POST …/points/undo`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[ts(export)]
pub enum PointUndoCall {
    Restore {
        #[ts(type = "number")]
        id: u64,
    },
    Judge {
        #[ts(type = "number")]
        id: u64,
        good: bool,
        note: Option<String>,
        seen: Option<String>,
    },
    TakeBack {
        #[ts(type = "number[]")]
        ids: Vec<u64>,
    },
    Promise {
        back: Vec<PromiseBackView>,
    },
    Delete {
        #[ts(type = "number")]
        id: u64,
    },
    DeletePrivate {
        id: String,
    },
}

/// What points were promised to before. `review`: the next review; `next`: the next batch;
/// neither: nothing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PromiseBackView {
    #[ts(type = "number[]")]
    pub ids: Vec<u64>,
    pub to: Option<PointPromiseView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum PointPromiseView {
    Next,
    Review,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointUndoView {
    pub label: String,
    /// What to say once it is undone.
    pub undone: String,
    pub call: PointUndoCall,
}

/// What to say once a gesture is done. Selects a new shared point if an agent can take it.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointDoneView {
    pub text: String,
    pub undo: Option<PointUndoView>,
    #[serde(skip_serializing_if = "Option::is_none")]
    #[ts(optional, type = "number")]
    pub select: Option<u64>,
}

/// A passage of a document the point is about.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PointPassage {
    pub document: String,
    pub version: u32,
    pub quote: String,
}

/// `POST /api/tasks/{id}/points`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewPointBody {
    pub key: String,
    pub text: String,
    /// Kept for the human alone: no agent ever gets it.
    #[serde(default)]
    pub private: bool,
    #[serde(default)]
    pub passage: Option<PointPassage>,
    #[serde(default)]
    pub images: Vec<ImageBody>,
}

/// `POST …/points/{point}/judge`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct JudgePointBody {
    pub key: String,
    pub good: bool,
    #[serde(default)]
    pub note: Option<String>,
    /// The pictures of the note given before that stay. `None`: all of them.
    #[serde(default)]
    pub keep: Option<Vec<String>>,
    /// New ones for the note.
    #[serde(default)]
    pub images: Vec<ImageBody>,
    /// The code on the screen, from a guided review: what was judged.
    #[serde(default)]
    pub seen: Option<String>,
    /// The guided review the button is on. `None`: the page of the point.
    #[serde(default)]
    pub request: Option<String>,
}

/// `POST …/points/{point}/act`: a gesture without words.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ActPointBody {
    pub key: String,
    pub gesture: PointGestureKind,
    /// The guided review the button is on. `None`: the page of the point.
    #[serde(default)]
    pub request: Option<String>,
}

/// `POST …/points/{point}/edit` and `POST …/private-points/{point}/edit`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EditPointBody {
    pub text: String,
    /// The pictures of the text that stay. `None`: all of them.
    #[serde(default)]
    pub keep: Option<Vec<String>>,
}

/// `POST …/private-points/{point}/share`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SharePointBody {
    pub key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[ts(export)]
pub enum PointWayView {
    /// To this agent, at work now.
    Agent { execution: String, agent: String },
    /// Nobody works: a launch takes them.
    Launch,
    /// Later, with the next batch.
    Next,
    /// Later, with the answer to the review.
    Review,
    /// A new task takes them.
    Task,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointChoiceView {
    pub way: PointWayView,
    pub label: String,
    pub detail: String,
}

/// "New task with 2 points".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointToTaskView {
    pub title: String,
    pub name: String,
    pub placeholder: String,
    pub detail: String,
    pub create: String,
    pub cancel: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointBandView {
    /// What to send.
    #[ts(type = "number[]")]
    pub ids: Vec<u64>,
    /// "Points 13 and 15. Dev gets them when its current action ends."
    pub detail: String,
    /// "Send 2 points to Dev".
    pub button: String,
    pub way: PointWayView,
    pub other: String,
    pub choices: Vec<PointChoiceView>,
    pub to_task: Option<PointToTaskView>,
}

/// `POST …/points/band`: the points ticked on the phone.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PointBandBody {
    #[ts(type = "number[]")]
    pub ids: Vec<u64>,
}

/// `POST …/points/band`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointBandAnswer {
    /// `None`: none of them can leave.
    pub band: Option<PointBandView>,
}

/// `POST …/points/send`. `way` is `agent`, `next` or `review`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SendPointsBody {
    pub key: String,
    #[ts(type = "number[]")]
    pub ids: Vec<u64>,
    pub way: PointWayView,
}

/// `POST …/points/task`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PointsToTaskBody {
    pub key: String,
    #[ts(type = "number[]")]
    pub ids: Vec<u64>,
    #[serde(default)]
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointsMovedView {
    pub task: String,
    pub text: String,
    pub open: String,
}

/// The line of the task page that opens its points.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PointsEntryView {
    pub title: String,
    pub detail: String,
    /// The points that wait for the check of the human.
    pub to_check: u32,
}
