//! The accounts a run or a chat works under, as its journal says.

use serde::{Deserialize, Serialize};

use crate::HarnessKind;
use crate::accounts::AccountRef;
use crate::event::{EventEnvelope, ExecutionEvent};

/// One account per harness: the first one an agent started under, then the last one chosen.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct AccountsInUse(Vec<AccountInUse>);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountInUse {
    pub harness: HarnessKind,
    /// `None`: the sign-in of the machine.
    #[serde(default)]
    pub account: Option<AccountRef>,
    /// The work was under another account before: its conversations may come from there.
    #[serde(default)]
    pub switched: bool,
}

impl AccountInUse {
    /// The quota of the account: `claude`, `claude/work`.
    pub fn quota(&self) -> String {
        match &self.account {
            Some(account) => format!("{}/{}", self.harness, account.id),
            None => self.harness.to_string(),
        }
    }
}

impl FromIterator<AccountInUse> for AccountsInUse {
    fn from_iter<I: IntoIterator<Item = AccountInUse>>(accounts: I) -> Self {
        Self(accounts.into_iter().collect())
    }
}

impl AccountsInUse {
    pub fn of(events: &[EventEnvelope<ExecutionEvent>]) -> Self {
        let mut out = Self::default();
        for env in events {
            out.apply(&env.event);
        }
        out
    }

    pub fn apply(&mut self, event: &ExecutionEvent) {
        match event {
            // A session that was starting while the human chose another account does not take
            // the choice back.
            ExecutionEvent::AgentSessionStarted {
                harness, account, ..
            } if self.get(*harness).is_none() => self.0.push(AccountInUse {
                harness: *harness,
                account: account.clone(),
                switched: false,
            }),
            ExecutionEvent::AccountSwitched(switched) => {
                self.0.retain(|used| used.harness != switched.harness);
                self.0.push(AccountInUse {
                    harness: switched.harness,
                    account: switched.to.clone(),
                    switched: true,
                });
            }
            _ => {}
        }
    }

    /// `None`: no agent of `harness` started yet.
    pub fn get(&self, harness: HarnessKind) -> Option<&AccountInUse> {
        self.0.iter().find(|used| used.harness == harness)
    }

    pub fn iter(&self) -> impl Iterator<Item = &AccountInUse> {
        self.0.iter()
    }
}

/// The account the last session of `agent` was started under: where its conversation is.
/// `None`: the sign-in of the machine.
pub fn session_account(
    events: &[EventEnvelope<ExecutionEvent>],
    agent: &str,
) -> Option<AccountRef> {
    events
        .iter()
        .rev()
        .find_map(|env| match &env.event {
            ExecutionEvent::AgentSessionStarted {
                agent: a, account, ..
            } if a == agent => Some(account.clone()),
            _ => None,
        })
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::StepId;
    use crate::event::{AccountSwitched, SwitchCause};
    use crate::projection::test_util::envelopes;

    fn account(id: &str) -> Option<AccountRef> {
        Some(AccountRef {
            id: id.into(),
            name: id.to_uppercase(),
        })
    }

    fn started(agent: &str, account: Option<AccountRef>) -> ExecutionEvent {
        ExecutionEvent::AgentSessionStarted {
            step: StepId::from("s"),
            agent: agent.into(),
            name: "dev".into(),
            harness: HarnessKind::Claude,
            model: None,
            account,
            handover: false,
        }
    }

    #[test]
    fn the_choice_of_the_human_wins_over_a_session_that_was_starting() {
        let events = envelopes(vec![
            started("dev-1", None),
            ExecutionEvent::AccountSwitched(AccountSwitched {
                harness: HarnessKind::Claude,
                from: None,
                to: account("work"),
                cause: SwitchCause::Human,
            }),
            started("dev-2", None),
        ]);
        let used = AccountsInUse::of(&events);
        assert_eq!(
            used.get(HarnessKind::Claude).unwrap().account,
            account("work")
        );
        assert_eq!(used.get(HarnessKind::Codex), None);
        assert_eq!(session_account(&events, "dev-2"), None);
    }

    #[test]
    fn a_conversation_is_where_its_last_session_ran() {
        let events = envelopes(vec![
            started("dev-1", None),
            started("dev-1", account("work")),
            started("dev-2", None),
        ]);
        assert_eq!(session_account(&events, "dev-1"), account("work"));
        assert_eq!(session_account(&events, "dev-3"), None);
    }
}
