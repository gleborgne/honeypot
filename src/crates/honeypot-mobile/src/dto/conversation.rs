//! What the human does with a conversation besides writing to it: its model, its effort, a message
//! that waits, an account without credit, a task an agent proposes.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::AgentPlace;

/// How a conversation is set, and what may be changed from here.
#[derive(Debug, Clone, Default, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct SessionView {
    /// "Claude Opus".
    pub model: String,
    /// "Medium"; `None`: the usual one, or not known.
    pub effort: Option<String>,
    /// What the agent may do without asking: read here, changed on the PC. `None`: not known.
    pub rights: Option<String>,
    pub can_change_model: bool,
    pub can_change_effort: bool,
    /// Something runs, and it can be stopped.
    pub can_stop: bool,
}

/// `GET /api/tasks/{id}/agents/{execution}/{agent}/engine` and `GET /api/chats/{id}/engine`. The
/// harness is asked for its models: it may take seconds.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EngineView {
    /// Empty: the model cannot be changed.
    pub models: Vec<EngineChoice>,
    /// Empty: the effort cannot be changed.
    pub efforts: Vec<EngineChoice>,
    /// Why there is little to choose from.
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct EngineChoice {
    /// Sent back as is.
    pub id: String,
    pub name: String,
    /// In use now.
    pub on: bool,
}

/// `POST …/engine`: one of the choices of [`EngineView`], for the next turn. An absent field stays
/// as it is.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EngineBody {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub effort: Option<String>,
}

/// `POST /api/tasks/{id}/agents/{execution}/{agent}/name`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct NameBody {
    pub name: String,
}

/// A message its agent has not read yet: it can still be changed or taken back.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct UnreadView {
    /// Its id in the conversation of `agent`.
    pub message: String,
    /// In the conversation of a task: the agent that will read it. `None`: the one of the screen.
    pub agent: Option<AgentPlace>,
    /// What to change: the text as it was written.
    pub text: String,
    /// The agent can stop what it does to read it.
    pub can_send_now: bool,
}

/// `POST …/messages/{message}/edit`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct EditMessageBody {
    pub text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "snake_case")]
#[ts(export)]
pub enum ProposalState {
    /// Waits for `POST /api/proposals/{id}/accept` or `/dismiss`.
    Open,
    Accepted,
    Dismissed,
}

/// An account with nothing left, and what makes the work go on.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CreditView {
    /// Sent back as is.
    pub quota: String,
    /// "Claude has no credit left: back today 14:30."
    pub title: String,
    pub help: String,
    /// It can be tried again as it is. A chat is tried again with a message.
    pub can_retry: bool,
    /// The other accounts, those with credit first.
    pub others: Vec<CreditAccount>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[ts(export)]
pub struct CreditAccount {
    /// Sent back as is.
    pub quota: String,
    pub name: String,
    /// "28 % used", "Signed out".
    pub level: String,
    /// It can take over now.
    pub ready: bool,
}

/// `POST /api/tasks/{id}/credit` and `POST /api/chats/{id}/credit`.
#[derive(Debug, Clone, PartialEq, Deserialize, TS)]
#[serde(deny_unknown_fields)]
#[ts(export)]
pub struct CreditBody {
    /// [`CreditView::quota`], as shown.
    pub quota: String,
    /// The account that takes over; `None`: the same one is tried again.
    #[serde(default)]
    pub to: Option<String>,
}
