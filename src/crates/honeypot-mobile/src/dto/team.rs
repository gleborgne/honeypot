//! The team of agents of a task: the offer, who does what, and what it asks the human.
//!
//! Every word comes from `honeypot_view::team`, the same as on the PC. A choice of the PC alone
//! (to unite a file by hand) has no name here: no phone can send it.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::Confirm;

/// Where a request about a team is answered: not on its own page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TeamPlace {
    /// `GET /api/tasks/{id}/team`: the offer.
    Offer,
    /// `GET /api/tasks/{id}/team/requests/{request}`: an agent that failed.
    Team,
    /// `GET /api/tasks/{id}/versions/{request}`.
    Versions,
}

/// The line of the page of a task that opens its team.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamEntryView {
    /// "2 agents at work", or "The team" once it is over.
    pub title: String,
    pub detail: Option<String>,
}

/// `GET /api/tasks/{id}/team`: an offer, or a team; neither when there is none any more.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamPageView {
    pub task: String,
    pub title: String,
    /// The request that shows the offered plan, where changes are asked for.
    pub plan: Option<String>,
    /// "Open the plan".
    pub open_plan: String,
    pub offer: Option<TeamOfferView>,
    /// `None` too when no team works on the task.
    pub team: Option<TeamDetailView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamOfferView {
    /// The name of the plan it is about, sent back with [`AnswerTeamBody`].
    pub document: String,
    /// The version of that plan, sent back too.
    pub version: u32,
    /// The code that waits with the plan, sent back too. `None`: nothing waits with it.
    pub seen: Option<String>,
    /// "3 parts of the plan can move at the same time. Start 3 agents? …"
    pub lead: String,
    pub parts: Vec<TeamPartView>,
    /// "No planned file in common…"
    pub apart: String,
    /// The models chosen in the settings that cannot run now, and why.
    pub fallback: Option<String>,
    pub cost: String,
    /// "Start the 3 agents".
    pub start: String,
    /// "Start a single agent".
    pub alone: String,
    /// To ask before both; the body then carries `confirmed`.
    pub confirm: Option<Confirm>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamPartView {
    pub name: String,
    /// "Sonnet".
    pub model: String,
    pub work: Option<String>,
    /// "Steps 2, 3 and 5. Planned files: …"
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamDetailView {
    /// Sent back with [`ChooseForAgentBody`].
    pub run: String,
    /// What waits for the human, first.
    pub down: Vec<AgentDownView>,
    pub versions: Option<VersionsCardView>,
    pub groups: Vec<TeamGroupView>,
    pub shared: Vec<SharedFileView>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TeamAgentState {
    Works,
    Waits,
    Done,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamGroupView {
    /// "At work". `None`: everybody together, under the card of a failure.
    pub title: Option<String>,
    pub agents: Vec<TeamAgentView>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct TeamAgentView {
    pub id: String,
    pub name: String,
    pub state: TeamAgentState,
    /// "34 min".
    pub time: Option<String>,
    /// "Writes the search. 1 of 5 done".
    pub words: String,
    /// "Open the conversation of Écran".
    pub open: String,
    /// The card in one sentence, for a screen reader.
    pub spoken: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum TeamChoiceView {
    Restart,
    LetSupervisor,
    WithoutIt,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentDownView {
    pub agent: String,
    /// The request a choice answers.
    pub request: String,
    /// "Service failed".
    pub title: String,
    /// "11:07".
    pub at: String,
    pub text: String,
    pub choices: Vec<AgentDownChoice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct AgentDownChoice {
    pub choice: TeamChoiceView,
    pub label: String,
    /// The dark button: one at most.
    pub primary: bool,
    /// "Restart: Service goes on in its copy."
    pub does: String,
    pub confirm: Option<Confirm>,
}

/// Two versions of a file to choose from.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct VersionsCardView {
    /// The last part of `GET /api/tasks/{id}/versions/{which}`.
    pub which: String,
    pub title: String,
    pub at: String,
    pub text: String,
    /// "Compare".
    pub compare: String,
    pub kept: String,
    pub more: Option<String>,
}

/// A file that changes in several copies.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SharedFileView {
    pub path: String,
    /// "changes in two copies: Écran and Service."
    pub text: String,
    pub detail: String,
    pub compare: Option<CompareLink>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CompareLink {
    pub which: String,
    pub label: String,
    /// "Compare the versions of src/Speakers.tsx": for a screen reader.
    pub spoken: String,
}

/// `GET /api/tasks/{id}/versions/{which}`: two versions of one file of the team.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct VersionsPageView {
    pub task: String,
    pub path: String,
    /// "Écran and Service changed the same lines."
    pub detail: String,
    pub left: VersionView,
    pub right: VersionView,
    pub settle: Option<SettleView>,
    /// Why there is nothing to choose.
    pub read_only: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct VersionView {
    /// "Version of Écran".
    pub title: String,
    /// What its author said it did.
    pub said: Option<String>,
    pub lines: Vec<VersionLine>,
    /// Why there is no text, or not all of it.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct VersionLine {
    pub text: String,
    /// The version both come from does not have it.
    pub added: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SettleView {
    pub request: String,
    /// "Keep the version of Écran".
    pub keep_left: String,
    pub keep_right: String,
    /// "Say what to keep"; `None`: nobody leads who could read it.
    pub say: Option<String>,
    /// An example, in the empty field.
    pub example: Option<String>,
    /// Instead of the button that unites the file on the PC.
    pub on_pc: Option<String>,
    /// "The other version stays in its copy."
    pub kept: String,
    pub confirm: Option<Confirm>,
}

/// `POST /api/tasks/{id}/team`: starts the team, or a single agent.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct AnswerTeamBody {
    pub key: String,
    /// [`TeamOfferView::document`] as it was shown. No longer the one of the PC: 409
    /// `state_changed`, and nothing starts.
    pub document: String,
    /// [`TeamOfferView::version`], in the same way.
    pub version: u32,
    /// [`TeamOfferView::seen`]: 409 `code_changed` when it is no longer the code of the PC.
    #[serde(default)]
    pub seen: Option<String>,
    /// `false`: a single agent.
    pub start: bool,
    #[serde(default)]
    pub confirmed: bool,
}

/// `POST /api/tasks/{id}/team/agents/{agent}`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct ChooseForAgentBody {
    pub key: String,
    /// [`TeamDetailView::run`] as it was shown.
    pub run: String,
    /// [`AgentDownView::request`] as it was shown: the agent may have failed again since.
    pub request: String,
    pub choice: TeamChoiceView,
    #[serde(default)]
    pub confirmed: bool,
}

/// What to keep of two versions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum VersionGesture {
    Left,
    Right,
    /// `text` tells the supervisor.
    Say,
}

/// `POST /api/tasks/{id}/versions/{request}`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct SettleVersionsBody {
    pub key: String,
    pub keep: VersionGesture,
    #[serde(default)]
    pub text: Option<String>,
    #[serde(default)]
    pub confirmed: bool,
}
