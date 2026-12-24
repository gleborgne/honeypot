//! Under which account of its harness a run or a chat works.

use serde::{Deserialize, Serialize};

use super::Attachment;
use crate::accounts::AccountRef;
use crate::{HarnessKind, StepId};

/// Why a run or a chat left an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SwitchCause {
    /// The human chose another one.
    Human,
    /// Nothing was left of it, and the settings allow HoneyPot to take the next one.
    Exhausted,
    /// It was removed from HoneyPot since: the default one replaces it.
    Removed,
}

/// The agents of `harness` go on under another account, each at the end of its turn.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSwitched {
    pub harness: HarnessKind,
    /// `None`: the sign-in of the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<AccountRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to: Option<AccountRef>,
    pub cause: SwitchCause,
}

/// Nothing is left of the account an agent works under. What it was asked is kept here, to go
/// on with it later.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentOutOfCredit {
    pub step: StepId,
    pub agent: String,
    pub harness: HarnessKind,
    /// `None`: the sign-in of the machine.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub account: Option<AccountRef>,
    pub text: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<Attachment>,
}
