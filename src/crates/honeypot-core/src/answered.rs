//! What the service says about one request of an agent, besides its content: who answered it, and
//! what an answer sets off outside the PC.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::{DeviceId, ExecutionId, HarnessKind};

/// The paired phone an answer came from. Absent: the answer was given on the PC.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeviceRef {
    pub id: DeviceId,
    /// Its name when it answered: the phone may be gone since.
    pub name: String,
}

/// `GET /requests/{id}/answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnsweredRequest {
    /// The run that asked. Absent: a chat, or an older service.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub execution: Option<ExecutionId>,
    pub outcome: AnsweredOutcome,
    pub by: AnsweredBy,
    /// With [`AnsweredBy::Phone`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<DeviceRef>,
    pub at: Timestamp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnsweredOutcome {
    Allowed,
    Denied,
    Approved,
    ChangesRequested,
    /// Words, or the choice after a failed step.
    #[serde(other)]
    Answered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnsweredBy {
    Pc,
    Phone,
    Concierge,
    /// A rule, a deadline, the end of the run.
    #[serde(other)]
    HoneyPot,
}

/// What leaves the PC, or runs a command written in the recipe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OutwardAction {
    Push,
    PullRequest,
    RunCommand,
    /// One a newer service invented.
    #[serde(other)]
    Unknown,
}

/// `GET /executions/{execution}/requests/{id}/effects`: what an answer sets off before the human is
/// asked again.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnswerEffects {
    /// The step that asks does it again when the answer is "retry".
    #[serde(default)]
    pub again: Vec<OutwardAction>,
    /// The steps after it.
    #[serde(default)]
    pub next: Vec<OutwardAction>,
    /// Asking for changes stops the run for good: its gate goes nowhere on a rejection.
    #[serde(default)]
    pub reject_ends: bool,
    /// What runs when changes are asked for. With `reject_ends`: only if the refusal itself fails.
    #[serde(default)]
    pub rejected: Vec<OutwardAction>,
}

/// `GET /projects/{project}/launch-effects` and `GET /tasks/{task}/launch-effects`, for one recipe,
/// or one agent alone (`agent:<name>`). Everything comes from one reading of the configuration:
/// the words shown are those of the revision.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LaunchEffects {
    /// What decides what would run now: the called recipes and, for a task, the repositories of
    /// its linked projects included. A start that sends it back is refused when it is no longer
    /// the same.
    pub revision: String,
    /// What a start does outside before it asks the human for the first time.
    pub actions: Vec<OutwardAction>,
    /// The words of a recipe about itself.
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub steps: usize,
    /// Of an agent alone.
    #[serde(default)]
    pub harness: Option<HarnessKind>,
    #[serde(default)]
    pub model: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_of_a_newer_service_is_understood_as_the_safe_one() {
        let action: OutwardAction = serde_json::from_str("\"deploy\"").unwrap();
        assert_eq!(action, OutwardAction::Unknown);
        let by: AnsweredBy = serde_json::from_str("\"robot\"").unwrap();
        assert_eq!(by, AnsweredBy::HoneyPot);
    }
}
