//! What the phone page reads and writes. `ts-rs` writes these types in TypeScript for the page
//! (`src/mobile-web/src/api/types/`): a change here that breaks the page fails its type check.
//!
//! Every sentence is ready to show, in the language of the phone: the page computes no wording,
//! no order and no right.

mod accounts;
mod agent_review;
mod agents;
mod control;
mod conversation;
mod deletion;
mod document;
mod glance;
mod latest_report;
mod logbook;
mod points;
mod request_edit;
mod request_standing;
mod review;
mod steps;
mod team;
mod turns;

pub use accounts::*;
pub use agent_review::*;
pub use agents::*;
pub use control::*;
pub use conversation::*;
pub use deletion::*;
pub use document::*;
pub use glance::*;
pub use latest_report::*;
pub use logbook::*;
pub use points::*;
pub use request_edit::*;
pub use request_standing::*;
pub use review::*;
pub use steps::*;
pub use team::*;
pub use turns::*;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// The body of every refusal: `{"error": {...}}`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ErrorBody {
    /// `not_paired`, `bad_code`, `pairing_closed`, `already_answered`, `confirmation_required`,
    /// `code_changed`, `diff_unavailable`, `state_changed`, `recipe_changed`, `only_on_pc`,
    /// `partly_sent`, `not_confirmed`, `service_down`… The page has a sentence for the ones it
    /// knows.
    pub code: String,
    /// Ready to show.
    pub message: String,
    /// With `already_answered`.
    pub answered: Option<AnsweredElsewhere>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AnsweredElsewhere {
    /// "Allowed on the PC at 10:42."
    pub sentence: String,
}

/// `GET /api/session`: the phone is paired. A phone that is not gets 401 `not_paired`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Session {
    pub device_name: String,
    /// The page is served over HTTPS: it can be installed for real and open offline.
    pub secure: bool,
    pub version: String,
}

/// The answer of `POST /api/pair`. Cookies are shared between the ports of one host: the cookie
/// alone opens nothing.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Paired {
    pub session: Session,
    /// The second half of the credential, given once. The page keeps it in `localStorage`, which
    /// belongs to its origin, and sends it with every request: the header `X-HP-Key`, or the
    /// subprotocol `key.<key>` beside `hp` for `/api/events`.
    pub key: String,
}

/// `POST /api/pair`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct PairBody {
    /// Six digits, spaces allowed.
    pub code: String,
    pub name: String,
}

// ---------------------------------------------------------------- the Board

/// `GET /api/board?lang=fr`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BoardView {
    /// "3 wait for you", else "6 tasks in progress".
    pub title: String,
    pub since: Option<SinceView>,
    pub digest: Option<DigestCard>,
    /// What "Handle all" goes through, in this order: first what holds a task (the group
    /// `your_turn`), then what does not.
    pub turns: Vec<TurnView>,
    /// What the human is asked, in the same order.
    pub requests: Vec<RequestCard>,
    /// The tasks that stopped without a request.
    pub stopped: Vec<StoppedCard>,
    pub groups: Vec<BoardGroup>,
    /// "All" first, then every filter, with or without a chip.
    pub filters: Vec<ListFilter>,
    /// Every project; empty when there is only one, or when they cannot be read.
    pub projects: Vec<BoardProject>,
    /// The one everything above is about, of `projects`.
    pub project: Option<BoardProject>,
    /// Chats where an agent waits for a permission: the dot of the tab.
    pub chats_waiting: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DigestCard {
    /// "The 8:00 update".
    pub title: String,
    /// Markdown. A link to a task is `#/tasks/<id>`.
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum GroupKind {
    YourTurn,
    /// Kept at hand by the human.
    Pinned,
    /// They go on or will, with a problem or a request.
    Watch,
    Moving,
    Waiting,
    Later,
    /// Put aside by the human.
    Snoozed,
    Finished,
    Closed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BoardGroup {
    pub kind: GroupKind,
    pub title: String,
    pub rows: Vec<TaskRow>,
    /// What "Close all" closes, one after the other. Empty: not offered.
    pub closes: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TaskRow {
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    /// What the agent says stays between quotes.
    pub sentence: String,
    pub mood: MoodView,
    pub circles: bool,
    pub measure: Option<MeasureView>,
    pub chips: Vec<ChipView>,
    /// Something came after the last visit, and the task was not opened since.
    pub is_new: bool,
    pub when: String,
    /// The request the human answers first, one of `BoardView::requests`.
    pub request: Option<String>,
    /// "and 1 other request", in `your_turn`.
    pub more: Option<String>,
    pub sources: Vec<SourceView>,
    pub warning: Option<String>,
    pub parallel: Option<String>,
    pub recap: Vec<(String, String)>,
    pub recap_when: Option<String>,
    pub location: Option<String>,
    /// Kept at hand by the human, whatever its group.
    pub pinned: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum RequestKind {
    Permission,
    Question,
    PlanReview,
    Review,
    StepFailure,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestCard {
    pub id: String,
    pub kind: RequestKind,
    pub task: String,
    pub task_title: String,
    pub project: Option<String>,
    pub sentence: String,
    /// The command, for a permission.
    pub command: Option<String>,
    /// "since 10:30".
    pub since: String,
    pub overdue: bool,
    /// A review held while an agent works again on what there is to review: why it waits.
    pub held: Option<String>,
    /// The card may hold "Refuse" and "Allow": nothing to confirm, nothing more to read.
    pub quick: bool,
    /// Answered there, where each choice says what it does. `None`: on its own page.
    pub team: Option<TeamPlace>,
}

// ---------------------------------------------------------------- a request

/// `GET /api/requests/{id}`. 404 `unknown_request`, or 409 `already_answered`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RequestView {
    pub card: RequestCard,
    /// What the agent says about it (Markdown); empty when it says nothing.
    pub text: String,
    pub permission: Option<PermissionPart>,
    pub question: Option<QuestionPart>,
    pub review: Option<ReviewPart>,
    /// This review is read request by request: `GET /api/requests/{id}/review`.
    pub guided: bool,
    /// What the run under review gave.
    pub result: Option<ReportView>,
    pub plan: Option<PlanPart>,
    /// What was changed by hand since a review or a question of the recipe opened.
    pub hand_edits: Option<HandEditsPart>,
    /// The buttons, main one last. None for what a team asks ([`RequestCard::team`]).
    pub choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PermissionPart {
    /// "Runs 8 commands in a row, in the folder api". Says when the PC does not know it all.
    pub says: String,
    /// "Leaves your PC", "Cannot be undone"; `None`: nothing known, which is not "safe".
    pub risk: Option<String>,
    /// Of several commands, those that may do more than read.
    pub acts: Vec<String>,
    /// The whole command, or the file or address it acts on.
    pub command: String,
    pub facts: Vec<Fact>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Fact {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct QuestionPart {
    pub options: Vec<String>,
    /// Like [`ReviewPart::seen`], for a question of the recipe; `None` for one of an agent.
    pub seen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct HandEditsPart {
    /// "4 files changed by hand, 1 commit".
    pub title: String,
    pub lines: Vec<HandEditLine>,
    /// What happens to them, one sentence each.
    pub notes: Vec<String>,
    /// Asking for changes takes the code back: these edits are put aside. `None`: they stay.
    pub put_aside: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct HandEditLine {
    /// A file, a commit, a repository, or what cannot be listed.
    pub text: String,
    /// "modified, +3 −1"; empty when there is nothing to add.
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ReviewPart {
    /// "reviewer approves this work", or what blocks; `None` without a reviewer.
    pub verdict: Option<String>,
    pub approved: bool,
    /// Markdown (`summary.md`).
    pub summary: String,
    pub criteria: Vec<Criterion>,
    pub files: u32,
    pub added: u32,
    pub removed: u32,
    /// The changes could not be read: why. The three numbers above then say nothing.
    pub unreadable: Option<String>,
    /// Sent back with the answer: approving code that changed since is refused. The page keeps
    /// the first one the human was shown, until they open the changes again.
    pub seen: Option<String>,
    /// "Then the branch is pushed and the pull request opens."; `None` when nothing follows.
    pub next: Option<String>,
    /// What the reviewer wants changed: the first words of a message, for the human to edit.
    pub blocking: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Criterion {
    pub text: String,
    /// `None`: nobody checked it.
    pub met: Option<bool>,
    /// "Automatic test passed".
    pub proof: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct PlanPart {
    pub title: String,
    pub steps: Vec<String>,
    pub criteria: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum AnswerKind {
    Allow,
    Deny,
    Reply,
    Approve,
    RequestChanges,
    Retry,
    Skip,
    Abort,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Choice {
    pub kind: AnswerKind,
    pub label: String,
    /// What it does, when the label does not say it all: "The same step starts again."
    pub explains: Option<String>,
    pub primary: bool,
    /// The answer needs words (`text`).
    pub needs_text: bool,
    /// To ask before sending; the answer then carries `confirmed`.
    pub confirm: Option<Confirm>,
    /// Shown but not possible now: why. The server refuses it too.
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Confirm {
    /// "Push to the remote repository?"
    pub title: String,
    /// What cannot be taken back.
    pub text: String,
    /// "Yes, push".
    pub button: String,
}

/// `POST /api/requests/{id}/answer`. There is no "always": the server refuses what it does not
/// know.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AnswerBody {
    pub kind: AnswerKind,
    #[serde(default)]
    pub text: Option<String>,
    /// `ReviewPart::seen`, `QuestionPart::seen` or `DiffView::seen`: the code the human saw.
    #[serde(default)]
    pub seen: Option<String>,
    /// The human said yes to `Choice::confirm`.
    #[serde(default)]
    pub confirmed: bool,
    #[serde(default)]
    #[ts(optional = nullable)]
    pub images: Option<Vec<ImageBody>>,
}

// ---------------------------------------------------------------- a task

/// `GET /api/tasks/{id}`: the header and the "Where it stands" tab.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TaskView {
    pub summary_through: String,
    pub summary_changes: Vec<String>,
    pub summary_details: Vec<(String, String)>,
    pub id: String,
    pub title: String,
    pub project: Option<String>,
    /// The main project, one of `NewTaskChoices::projects`: its runners start this task.
    pub project_id: Option<String>,
    /// The run shown here, sent back with [`ControlBody`]; `None` when it never started.
    pub execution: Option<String>,
    pub ask: Option<AskView>,
    /// It waits for an account that has nothing left.
    pub credit: Option<CreditView>,
    /// Asked in its documents. One also asked in the conversation is here, and not in `ask`.
    pub questions: Vec<QuestionView>,
    pub circles: Option<CirclesView>,
    pub stands: StandsView,
    #[ts(optional)]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub request_standing: Option<RequestStandingView>,
    /// Its text and its facts take the place of those of `stands`. `None`: nothing is known.
    pub standing: Option<StandingView>,
    /// What the last run gave, once nobody works and unless `standing` says it.
    pub result: Option<ReportView>,
    /// Its text is not said again by `standing` nor `result` when they are about this document.
    pub latest_report: Option<LatestReportView>,
    /// The review by an agent: one that runs, what the last one says, or how to ask for one.
    pub agent_review: Option<ReviewEntryView>,
    /// The line that opens the team.
    pub team: Option<TeamEntryView>,
    /// `None`: nothing was asked of an agent yet.
    pub logbook: Option<LogbookPage>,
    /// Empty when nobody works.
    pub agents: Vec<AgentLine>,
    /// Every agent, those at work first. Empty until one started.
    pub crew: Vec<CrewSection>,
    /// `None` without steps.
    pub now: Option<StepNow>,
    pub steps: Vec<StepRow>,
    pub documents: Vec<DocumentLink>,
    /// The line that opens the points of the task.
    pub points: Option<PointsEntryView>,
    pub description: String,
    pub can_write: bool,
    pub accepts_images: bool,
    pub can_start: bool,
    /// One more agent can join, whatever already runs.
    pub can_add_agent: bool,
    pub can_pause: bool,
    pub can_resume: bool,
    pub can_cancel: bool,
    /// Its last run is over, and it is not closed yet.
    pub can_close: bool,
    /// It is still going: one tap ends the run, then closes the task.
    pub can_end_and_close: bool,
    pub shelf: ShelfView,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct BranchesView {
    /// "3 branches, 5 files not committed"; empty when there is nothing.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DocumentLink {
    pub name: String,
    pub title: String,
}

/// `GET /api/requests/{id}/diff`: what this review is about; `GET /api/tasks/{id}/diff`: the
/// changes of the last run. Cut when it is too long. 409 `diff_unavailable`: it cannot be read.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DiffView {
    pub files: Vec<DiffFileView>,
    /// Lines were left out.
    pub cut: bool,
    /// The code shown here, for the diff of a request: what an answer sends back as `seen`.
    pub seen: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DiffFileView {
    pub path: String,
    pub added: u32,
    pub removed: u32,
    pub lines: Vec<DiffLineView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    Hunk,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct DiffLineView {
    pub kind: DiffLineKind,
    pub text: String,
}

// ---------------------------------------------------------------- conversations

/// `GET /api/tasks/{id}/thread` and the messages of a chat.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ThreadView {
    /// Oldest first, the latest ones only.
    pub blocks: Vec<ThreadBlock>,
    /// Older blocks were left out.
    pub cut: bool,
    pub can_write: bool,
    pub accepts_images: bool,
    /// An agent works on an answer now.
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum ThreadBlock {
    /// Something that happened: "Lot 5 starts, 9:40".
    Event {
        id: String,
        text: String,
        alert: bool,
    },
    Mine {
        id: String,
        /// "10:05".
        stamp: String,
        text: String,
        images: Vec<ImageLink>,
        /// The agent has not read it yet.
        waiting: bool,
        /// It can still be changed.
        unread: Option<UnreadView>,
    },
    /// A task an agent proposes.
    Proposal {
        id: String,
        proposal: String,
        title: String,
        state: ProposalState,
        /// The task it became.
        task: Option<String>,
    },
    Theirs {
        id: String,
        author: String,
        /// The agent that speaks, when its work can be opened.
        agent: Option<AgentPlace>,
        stamp: String,
        /// Markdown.
        text: String,
        images: Vec<ImageLink>,
    },
    Document {
        id: String,
        name: String,
        title: String,
    },
    /// Waits for the human: opens `#/requests/<request>`, or is answered here in a chat.
    Ask {
        id: String,
        request: String,
        text: String,
        command: Option<String>,
        choices: Vec<Choice>,
    },
    Answered {
        id: String,
        question: String,
        answer: String,
        by: String,
        stamp: String,
    },
    /// What another agent asked of this one, on the page of an agent. It may be long.
    Order {
        id: String,
        /// "Asked by Lead".
        title: String,
        /// The agent that asks.
        agent: Option<AgentPlace>,
        stamp: String,
        /// Markdown.
        text: String,
    },
    /// What an agent did between two sentences.
    Work {
        id: String,
        /// "2 files read, 3 commands run".
        title: String,
        /// "1 failed".
        failed: Option<String>,
        /// The latest ones, oldest first.
        lines: Vec<ToolView>,
        /// Older ones were left out.
        cut: bool,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ImageLink {
    /// An address of the phone API.
    pub url: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ImageBody {
    pub name: String,
    /// `image/png`, `image/jpeg`, `image/gif` or `image/webp`.
    pub media_type: String,
    /// Base64.
    pub data: String,
}

/// `POST /api/tasks/{id}/messages` and `POST /api/chats/{id}/messages`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct MessageBody {
    /// Drawn by the page for each message: the same key twice sends only once.
    pub key: String,
    pub text: String,
    #[serde(default)]
    pub images: Vec<ImageBody>,
}

/// `GET /api/chats`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ChatRow {
    pub id: String,
    pub title: String,
    pub project: String,
    /// "claude, sonnet".
    pub agent: String,
    pub when: String,
    pub busy: bool,
    /// An agent waits for a permission there.
    pub waiting: bool,
}

/// `GET /api/chats/{id}`.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ChatView {
    pub row: ChatRow,
    pub session: SessionView,
    pub credit: Option<CreditView>,
    pub thread: ThreadView,
}

/// `POST /api/chats`: opens a chat with its first message. Answers [`Created`].
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewChatBody {
    pub project: String,
    pub message: MessageBody,
}

// ---------------------------------------------------------------- a new task

/// `GET /api/new-task`: what the form offers.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct NewTaskChoices {
    pub projects: Vec<ProjectChoice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct ProjectChoice {
    pub id: String,
    pub name: String,
    /// Who can do the task there, the default one first; empty when nothing can start.
    pub runners: Vec<RunnerChoice>,
    /// The review a start may ask for. `None`: the PC does not know these reviews.
    pub agent_review: Option<ReviewAtLaunchView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct RunnerChoice {
    /// Sent back as is.
    pub id: String,
    pub name: String,
    pub description: String,
    /// To ask before starting with it; the body then carries `confirmed`.
    pub confirm: Option<Confirm>,
    /// What it is made of now. Sent back as is with a start: the human says yes to what they were
    /// shown.
    pub revision: String,
}

/// `POST /api/tasks`. Answers [`Created`].
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NewTaskBody {
    /// Like [`MessageBody::key`].
    pub key: String,
    /// The first line is the title.
    pub text: String,
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub images: Vec<ImageBody>,
    /// Start it at once with this runner; `None` keeps it for later.
    #[serde(default)]
    pub start: Option<String>,
    /// With `start`: `RunnerChoice::revision` as it was shown. Missing, or no longer the one of
    /// the PC: 409 `recipe_changed`, and nothing is created.
    #[serde(default)]
    pub revision: Option<String>,
    /// The human said yes to `RunnerChoice::confirm`.
    #[serde(default)]
    pub confirmed: bool,
    /// With `start`: `ReviewAtLaunchView::ticked` as the human left it. `None`: not asked.
    #[serde(default)]
    pub agent_review: Option<bool>,
}

/// `POST /api/tasks/{id}/start`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct StartBody {
    pub key: String,
    pub runner: String,
    /// `RunnerChoice::revision` as it was shown. Missing, or no longer the one of the PC: 409
    /// `recipe_changed`, and nothing starts.
    #[serde(default)]
    pub revision: Option<String>,
    /// `TaskView::project_id` as it was shown with the runner. The task moved since, or none sent:
    /// 409 `recipe_changed`, and nothing starts.
    #[serde(default)]
    pub project: Option<String>,
    /// The human said yes to `RunnerChoice::confirm`.
    #[serde(default)]
    pub confirmed: bool,
    /// The points that leave with the launch.
    #[serde(default)]
    #[ts(type = "number[]")]
    pub points: Vec<u64>,
    /// Like [`NewTaskBody::agent_review`].
    #[serde(default)]
    pub agent_review: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct Created {
    pub id: String,
    /// It was created, but could not start: why.
    pub warning: Option<String>,
}

// ---------------------------------------------------------------- live updates

/// Sent on the WebSocket `/api/events`: read the screen again.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(tag = "type", rename_all = "snake_case")]
#[ts(export)]
pub enum LiveMessage {
    /// Increasing within one subscribed connection. Reconnect always reloads.
    Revision {
        revision: u32,
    },
    Changed,
    /// Every 25 seconds: without it for a minute, the connection is dead.
    Ping,
    /// This phone was revoked.
    Revoked,
}
