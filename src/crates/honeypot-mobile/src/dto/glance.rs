//! Where a task stands without entering it: its sentence, its measure, its chips, and what is new
//! since the last visit. The rules are those of `honeypot_view::board`.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::{AgentPlace, GroupKind, RequestCard};

/// The colour behind the title of a task, the same as on the PC.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum HeadToneView {
    /// Yellow: it waits for the human.
    Yours,
    /// Blue: it goes on without them.
    Going,
    /// None: finished, put aside, or it waits for something else.
    Quiet,
}

/// The colour of a text or a mark.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum MoodView {
    Plain,
    /// Amber: nothing goes on without the human.
    Yours,
    Alert,
    Good,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum SegmentView {
    Done,
    /// Done by an agent, not checked by the human yet.
    ToCheck,
    Doing,
    Todo,
    /// To do, and added on the way.
    Added,
}

/// Where a task is among its steps: the line above the bar of its header.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StepNow {
    /// "Step 3 of 7", or "7 steps done".
    pub words: String,
    /// The title of that step; empty once they are all done.
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct MeasureView {
    /// One for each step, in order.
    pub segments: Vec<SegmentView>,
    /// "3 of 9 done, +3 steps".
    pub words: String,
    /// "3/9"; `None` without segments.
    pub count: Option<String>,
    /// The other plans, in words only.
    pub others: Vec<String>,
    pub mood: MoodView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ChipKindView {
    ToDecide,
    Points,
    Action,
    Files,
    AtWork,
    Plan,
    Tests,
    Document,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ChipView {
    pub kind: ChipKindView,
    pub text: String,
    pub mood: MoodView,
}

/// "Since your last visit".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SinceView {
    /// "yesterday, 18:40"; `None`: the service keeps no mark.
    pub when: Option<String>,
    /// Decisions, finished tasks, documents.
    pub news: Vec<SinceLine>,
    /// Still to look at, new or not.
    pub standing: Vec<SinceLine>,
    /// "What happened?", asked with `POST /api/story`. `None`: the concierge is off.
    pub story: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum FilterView {
    Decisions,
    Finished,
    Documents,
    Circles,
    PointsToCheck,
    Forgotten,
    Yours,
    Blocked,
    New,
}

/// What a filter of the task list keeps, counted by the PC.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ListFilter {
    /// `None`: every task.
    pub filter: Option<FilterView>,
    /// One of the chips over the list. The others are reached from "Since your last visit".
    pub chip: bool,
    /// "Blocked".
    pub label: String,
    /// Tasks, or points for "Points to check". 0 stays on screen.
    pub count: u32,
    /// The title of the page: "3 blocked tasks". `None`: the one of the Board.
    pub title: Option<String>,
    /// "No blocked task", in place of the tasks.
    pub nothing: Option<String>,
    pub sections: Vec<ListSection>,
}

/// A group of the list. Its rows are those of `BoardView::groups`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ListSection {
    pub kind: GroupKind,
    pub title: String,
    /// "4"; "1 of 4" when the filter leaves some out.
    pub count: String,
    pub tasks: Vec<String>,
}

/// One count, and the tasks a tap on it keeps.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SinceLine {
    pub filter: FilterView,
    /// "3 decisions".
    pub text: String,
    /// Over what the filter keeps: "3 decisions since yesterday".
    pub title: String,
    pub tasks: Vec<String>,
}

/// The answer of `POST /api/visit/seen`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SeenView {
    /// Sent back to undo; `None`: an older service, nothing to undo.
    pub old_mark: Option<String>,
}

/// `POST /api/visit/undo`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct UndoSeenBody {
    /// `SeenView::old_mark`.
    pub mark: String,
}

/// The card "Goes in circles".
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CirclesView {
    /// What `POST /api/alerts/{id}/hide` hides.
    pub alert: String,
    pub title: String,
    /// "Read the tickets failed the same test 4 times: …".
    pub reason: String,
    /// Latest first.
    pub attempts: Vec<AttemptView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AttemptView {
    pub time: String,
    /// "Same failure, after src/ticket.rs".
    pub line: String,
}

/// The card of what the task asks.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AskView {
    pub card: RequestCard,
    /// "Your turn", or "To decide" when the work goes on.
    pub title: String,
    /// "Does not hold up the work".
    pub detail: String,
    pub mood: MoodView,
    pub sentence: String,
    /// The answers that may be given from here, sent as `reply`: a question with a few short
    /// ones, nothing to confirm and no code to look at. Else empty.
    pub options: Vec<String>,
}

/// The card "Where it stands": facts, and the last words of the agent.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct StandsView {
    pub sentence: Option<String>,
    pub mood: MoodView,
    /// "at 10:24".
    pub when: Option<String>,
    pub measure: Option<MeasureView>,
    /// "212 tests passed, 3 changes since".
    pub tests: Option<String>,
    pub tests_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentLine {
    /// `null`: the one that reads the work of the others. It opens `#/tasks/<id>/review`.
    pub place: Option<AgentPlace>,
    pub name: String,
    /// "Runs the tests, 2 min".
    pub does: String,
    pub working: bool,
    /// The alert is about this one.
    pub circles: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SourceView {
    pub item: Option<String>,
    pub id: String,
    pub title: String,
    pub name: String,
    pub version: Option<u32>,
    pub markdown: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DigestCard {
    /// "The 8:00 update".
    pub title: String,
    /// Markdown. A link to a task is `#/tasks/<id>`.
    pub text: String,
}
