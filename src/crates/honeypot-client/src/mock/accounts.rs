//! The accounts of the demo and what is left of them. The account of the machine for Claude Code
//! is out of credit as long as its quota is paused: the demo task that waits for it says the
//! same. A second account of Claude Code still has credit.

use std::collections::HashMap;

use honeypot_core::accounts::{AccountRef, AccountView, AccountsView, GaugeState, HarnessAccounts};
use honeypot_core::limits::{AccountLimits, LimitReading, LimitWindow};
use honeypot_core::projection::{AccountInUse, AccountsInUse};
use honeypot_core::{ChatId, ExecutionId, ExecutionStatus, HarnessKind};

use super::{MockClient, State, exec_id, mock_ago, task_of_exec};
use crate::accounts::{AccountRemoval, AccountUse, AccountUseKind, AccountsClient};
use crate::board::TaskAgent;
use crate::{ClientError, ClientResult, SignInFlow};

const HOUR: i64 = 3600;
const DAY: i64 = 24 * HOUR;

/// What the human did with the accounts of the demo.
pub(super) struct Demo {
    /// The closed warnings.
    seen: Vec<(String, String)>,
    /// In the order of an automatic switch.
    accounts: Vec<DemoAccount>,
    /// The harnesses that switch by themselves.
    auto_switch: Vec<HarnessKind>,
    pub(super) signed_out: Vec<String>,
    pub(super) sign_ins: HashMap<String, SignInFlow>,
    /// The run or the chat, and the account chosen for it.
    chosen: Vec<(String, String)>,
}

struct DemoAccount {
    harness: HarnessKind,
    account: Option<AccountRef>,
    is_default: bool,
}

impl DemoAccount {
    fn quota(&self) -> String {
        self.in_use(false).quota()
    }

    fn in_use(&self, switched: bool) -> AccountInUse {
        AccountInUse {
            harness: self.harness,
            account: self.account.clone(),
            switched,
        }
    }
}

impl Default for Demo {
    fn default() -> Self {
        let machine = |harness| DemoAccount {
            harness,
            account: None,
            is_default: true,
        };
        let pro = DemoAccount {
            harness: HarnessKind::Claude,
            account: Some(AccountRef {
                id: "pro".into(),
                name: "Pro".into(),
            }),
            is_default: false,
        };
        Self {
            seen: Vec::new(),
            accounts: vec![
                machine(HarnessKind::Claude),
                pro,
                machine(HarnessKind::Codex),
                machine(HarnessKind::Antigravity),
            ],
            auto_switch: Vec::new(),
            signed_out: Vec::new(),
            sign_ins: HashMap::new(),
            chosen: Vec::new(),
        }
    }
}

/// `(id, minutes, scope, used, seconds before the reset)`.
type Window = (
    &'static str,
    Option<u32>,
    Option<&'static str>,
    Option<u8>,
    i64,
);

fn windows(windows: &[Window], read_ago: i64) -> AccountLimits {
    let windows = windows.iter().map(|&(id, minutes, scope, used, reset)| {
        let window = LimitWindow {
            id: id.into(),
            minutes,
            scope: scope.map(str::to_owned),
            used,
            resets_at: Some(mock_ago(-reset)),
        };
        LimitReading {
            window,
            read_at: mock_ago(read_ago),
        }
    });
    AccountLimits {
        windows: windows.collect(),
    }
}

fn refused(code: &str) -> ClientError {
    ClientError::Api {
        code: code.into(),
        message: code.into(),
    }
}

/// The app names a harness as its files do.
fn kind_of(harness: &str) -> Option<HarnessKind> {
    [
        HarnessKind::Claude,
        HarnessKind::Codex,
        HarnessKind::Antigravity,
    ]
    .into_iter()
    .find(|kind| kind.to_string() == harness)
}

impl State {
    fn levels(&self, quota: &str) -> AccountLimits {
        let used = if self.claude_paused { 100 } else { 73 };
        match quota {
            "claude" => windows(
                &[
                    ("five_hour", Some(300), None, Some(used), 70 * 60),
                    ("seven_day", Some(10_080), None, Some(41), 4 * DAY),
                    (
                        "seven_day_opus",
                        Some(10_080),
                        Some("Opus"),
                        Some(58),
                        4 * DAY,
                    ),
                ],
                40,
            ),
            "claude/pro" => windows(
                &[
                    ("five_hour", Some(300), None, Some(28), 3 * HOUR),
                    ("seven_day", Some(10_080), None, Some(12), 5 * DAY),
                ],
                40,
            ),
            "codex" => windows(
                &[
                    ("primary", Some(300), None, Some(11), 3 * HOUR),
                    ("secondary", Some(10_080), None, Some(6), 6 * DAY),
                ],
                // An old reading.
                2 * HOUR,
            ),
            "antigravity" => windows(
                &[
                    ("gemini", Some(10_080), Some("Gemini"), Some(46), 2 * DAY),
                    ("claude", Some(10_080), Some("Claude"), None, 2 * DAY),
                ],
                90,
            ),
            _ => windows(&[("five_hour", Some(300), None, Some(0), 5 * HOUR)], 5),
        }
    }

    fn account_view(&self, account: &DemoAccount) -> AccountView {
        let quota = account.quota();
        let several = account.harness != HarnessKind::Antigravity;
        let signed_in = !self.accounts.signed_out.contains(&quota);
        AccountView {
            name: account.account.as_ref().map(|a| a.name.clone()),
            is_default: account.is_default,
            signed_in: several.then_some(signed_in),
            gauge: if signed_in {
                GaugeState::Read
            } else {
                GaugeState::Unread
            },
            limits: if signed_in {
                self.levels(&quota)
            } else {
                AccountLimits::default()
            },
            seen: (self.accounts.seen.iter())
                .filter(|(of, _)| *of == quota)
                .map(|(_, period)| period.clone())
                .collect(),
            paused: quota == "claude" && self.claude_paused,
            quota,
        }
    }

    pub(super) fn accounts_view(&self) -> AccountsView {
        let mut harnesses: Vec<HarnessAccounts> = Vec::new();
        for account in &self.accounts.accounts {
            let view = self.account_view(account);
            match harnesses.iter_mut().find(|h| h.harness == account.harness) {
                Some(harness) => harness.accounts.push(view),
                None => harnesses.push(HarnessAccounts {
                    harness: account.harness,
                    accounts: vec![view],
                    several: account.harness != HarnessKind::Antigravity,
                    auto_switch: self.accounts.auto_switch.contains(&account.harness),
                    external: None,
                }),
            }
        }
        AccountsView {
            harnesses,
            warn_from: crate::mock::settings::mock_settings()
                .settings
                .limits_warn_from,
            ..AccountsView::default()
        }
    }

    fn position(&self, quota: &str) -> ClientResult<usize> {
        let mut accounts = self.accounts.accounts.iter();
        accounts
            .position(|a| a.quota() == quota)
            .ok_or_else(|| refused("unknown_account"))
    }

    pub(super) fn known(&self, quota: &str) -> ClientResult<()> {
        self.position(quota).map(|_| ())
    }

    fn account_of(&self, work: &str, harness: HarnessKind) -> Option<AccountInUse> {
        let mut accounts = self.accounts.accounts.iter();
        let chosen = self.accounts.chosen.iter().find(|(of, quota)| {
            of == work
                && accounts
                    .clone()
                    .any(|a| a.harness == harness && a.quota() == *quota)
        });
        match chosen {
            Some((_, quota)) => accounts
                .find(|a| a.quota() == *quota)
                .map(|a| a.in_use(true)),
            // The work of the demo started before the human could change the default account.
            None => accounts
                .find(|a| a.harness == harness && a.account.is_none())
                .map(|a| a.in_use(false)),
        }
    }

    /// The account a run or a chat works under.
    pub(super) fn quota_of(&self, work: &str, harness: &str) -> String {
        kind_of(harness)
            .and_then(|kind| self.account_of(work, kind))
            .map_or_else(|| harness.to_owned(), |used| used.quota())
    }

    pub(super) fn accounts_in_use(&self, task: &str, agents: &[TaskAgent]) -> AccountsInUse {
        let mut harnesses: Vec<HarnessKind> = Vec::new();
        for agent in agents {
            let name = agent.harness.as_deref().unwrap_or_default();
            let kind = name.split(" · ").next().and_then(kind_of);
            harnesses.extend(kind.filter(|kind| !harnesses.contains(kind)));
        }
        let run = exec_id(task);
        harnesses
            .into_iter()
            .filter_map(|kind| self.account_of(run.as_str(), kind))
            .collect()
    }

    fn choose(&mut self, work: &str, to: &str) {
        let harness = to.split('/').next().unwrap_or_default().to_owned();
        self.accounts
            .chosen
            .retain(|(of, quota)| of != work || quota.split('/').next() != Some(&harness));
        self.accounts.chosen.push((work.to_owned(), to.to_owned()));
        self.changed();
    }
}

/// The name as the service keeps it.
fn checked_name(name: &str) -> ClientResult<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 32 {
        return Err(refused("invalid_account_name"));
    }
    Ok(name.to_owned())
}

impl MockClient {
    fn check_free(&self, harness: HarnessKind, name: &str, but: &str) -> ClientResult<()> {
        let s = self.lock();
        let taken = s.accounts.accounts.iter().any(|a| {
            let same = a.account.as_ref().is_some_and(|a| a.name == name);
            a.harness == harness && a.quota() != but && same
        });
        if taken {
            return Err(refused("account_name_taken"));
        }
        Ok(())
    }

    /// Changes the accounts, and tells what they are then.
    fn change(&self, change: impl FnOnce(&mut State)) -> ClientResult<AccountsView> {
        let mut s = self.lock();
        change(&mut s);
        s.changed();
        Ok(s.accounts_view())
    }
}

impl AccountsClient for MockClient {
    fn accounts(&self) -> ClientResult<AccountsView> {
        Ok(self.lock().accounts_view())
    }

    fn refresh_accounts(&self) -> ClientResult<AccountsView> {
        self.accounts()
    }

    fn close_limit_warnings(&self, quota: &str, periods: &[String]) -> ClientResult<AccountsView> {
        let closed = periods.iter().map(|p| (quota.to_owned(), p.clone()));
        self.change(|s| s.accounts.seen.extend(closed))
    }

    fn add_account(&self, harness: HarnessKind, name: &str) -> ClientResult<String> {
        if harness == HarnessKind::Antigravity {
            return Err(refused("accounts_unsupported"));
        }
        let name = checked_name(name)?;
        self.check_free(harness, &name, "")?;
        let mut s = self.lock();
        let account = DemoAccount {
            harness,
            account: Some(AccountRef {
                id: format!("demo-{}", s.next_id),
                name,
            }),
            is_default: false,
        };
        let quota = account.quota();
        s.next_id += 1;
        s.accounts.signed_out.push(quota.clone());
        let accounts = &mut s.accounts.accounts;
        let last = accounts.iter().rposition(|a| a.harness == harness);
        accounts.insert(last.map_or(accounts.len(), |ix| ix + 1), account);
        s.changed();
        Ok(quota)
    }

    fn rename_account(&self, quota: &str, name: &str) -> ClientResult<AccountsView> {
        let name = checked_name(name)?;
        let ix = self.lock().position(quota)?;
        let harness = self.lock().accounts.accounts[ix].harness;
        self.check_free(harness, &name, quota)?;
        self.change(|s| {
            if let Some(account) = &mut s.accounts.accounts[ix].account {
                account.name = name;
            }
        })
    }

    fn remove_account(&self, quota: &str) -> ClientResult<AccountRemoval> {
        let mut s = self.lock();
        let ix = s.position(quota)?;
        if s.accounts.accounts[ix].account.is_none() {
            return Err(refused("machine_account"));
        }
        let users: Vec<AccountUse> = s
            .accounts
            .chosen
            .iter()
            .filter(|(_, chosen)| chosen == quota)
            .map(|(work, _)| {
                let task = task_of_exec(&ExecutionId::from(work.clone()));
                let card = s.tasks.iter().find(|card| card.id == task);
                let chat = s.chats.iter().find(|c| c.summary.id.as_str() == work);
                AccountUse {
                    kind: if chat.is_some() {
                        AccountUseKind::Chat
                    } else {
                        AccountUseKind::Task
                    },
                    id: Some(chat.map_or(task.to_string(), |_| work.clone())),
                    title: card
                        .map(|card| card.title.clone())
                        .or(chat.map(|chat| chat.summary.title.clone())),
                }
            })
            .collect();
        if !users.is_empty() {
            return Ok(AccountRemoval::InUse(users));
        }
        let gone = s.accounts.accounts.remove(ix);
        if gone.is_default {
            let mut left = s.accounts.accounts.iter_mut();
            if let Some(first) = left.find(|a| a.harness == gone.harness) {
                first.is_default = true;
            }
        }
        s.changed();
        Ok(AccountRemoval::Removed)
    }

    fn set_default_account(&self, quota: &str) -> ClientResult<AccountsView> {
        let ix = self.lock().position(quota)?;
        self.change(|s| {
            let harness = s.accounts.accounts[ix].harness;
            for (n, account) in s.accounts.accounts.iter_mut().enumerate() {
                if account.harness == harness {
                    account.is_default = n == ix;
                }
            }
        })
    }

    fn move_account(&self, quota: &str, up: bool) -> ClientResult<AccountsView> {
        let ix = self.lock().position(quota)?;
        self.change(|s| {
            let accounts = &mut s.accounts.accounts;
            let to = if up { ix.checked_sub(1) } else { Some(ix + 1) };
            let same = |to: &usize| {
                accounts
                    .get(*to)
                    .is_some_and(|a| a.harness == accounts[ix].harness)
            };
            if let Some(to) = to.filter(same) {
                accounts.swap(ix, to);
            }
        })
    }

    fn sign_out_account(&self, quota: &str) -> ClientResult<AccountsView> {
        self.lock().known(quota)?;
        self.change(|s| {
            s.accounts.sign_ins.remove(quota);
            if !s.accounts.signed_out.iter().any(|q| q == quota) {
                s.accounts.signed_out.push(quota.to_owned());
            }
        })
    }

    fn set_auto_switch(&self, harness: HarnessKind, on: bool) -> ClientResult<AccountsView> {
        self.change(|s| {
            s.accounts.auto_switch.retain(|h| *h != harness);
            if on {
                s.accounts.auto_switch.push(harness);
            }
        })
    }

    /// The run that waited for the credit goes on.
    fn switch_run_account(&self, execution: &ExecutionId, to: &str) -> ClientResult<()> {
        let mut s = self.lock();
        s.known(to)?;
        let task = task_of_exec(execution);
        if let Ok(card) = s.task_mut(&task)
            && card.status == Some(ExecutionStatus::PausedQuota)
        {
            card.status = Some(ExecutionStatus::Running);
        }
        s.choose(execution.as_str(), to);
        Ok(())
    }

    fn switch_chat_account(&self, chat: &ChatId, to: &str) -> ClientResult<()> {
        let mut s = self.lock();
        s.known(to)?;
        s.choose(chat.as_str(), to);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BoardClient, ServiceClient};
    use honeypot_core::TaskId;

    fn names(client: &MockClient) -> Vec<Option<String>> {
        let view = client.accounts().unwrap();
        let accounts = view.harnesses[0].accounts.iter();
        accounts.map(|a| a.name.clone()).collect()
    }

    #[test]
    fn an_account_of_the_demo_is_added_ordered_and_removed() {
        let client = MockClient::new();
        let quota = client.add_account(HarnessKind::Claude, "Work").unwrap();
        assert!(client.add_account(HarnessKind::Claude, "Work").is_err());
        assert!(
            client
                .add_account(HarnessKind::Antigravity, "Work")
                .is_err()
        );
        let view = client.accounts().unwrap();
        assert_eq!(view.account(&quota).unwrap().1.signed_in, Some(false));
        client.move_account(&quota, true).unwrap();
        let named = |name: &str| Some(name.to_owned());
        assert_eq!(names(&client), [None, named("Work"), named("Pro")]);
        let view = client.set_default_account(&quota).unwrap();
        assert_eq!(view.harnesses[0].default_account().unwrap().quota, quota);
        client.remove_account(&quota).unwrap();
        assert_eq!(names(&client), [None, named("Pro")]);
        assert!(client.remove_account("claude").is_err());
        let view = client.accounts().unwrap();
        assert!(view.harnesses[0].accounts[0].is_default);
    }

    #[test]
    fn the_task_that_waits_for_credit_goes_on_under_the_other_account() {
        let client = MockClient::new();
        let task = TaskId::from("t-docs");
        let run = client.task_agents(&task).unwrap().remove(0);
        let used = run.accounts.get(HarnessKind::Claude).unwrap();
        assert_eq!((used.quota().as_str(), used.switched), ("claude", false));
        client
            .switch_run_account(&run.execution, "claude/pro")
            .unwrap();
        let run = client.task_agents(&task).unwrap().remove(0);
        let used = run.accounts.get(HarnessKind::Claude).unwrap();
        assert_eq!((used.quota().as_str(), used.switched), ("claude/pro", true));
        let AccountRemoval::InUse(uses) = client.remove_account("claude/pro").unwrap() else {
            panic!("an account in use was removed");
        };
        assert_eq!(uses[0].kind, AccountUseKind::Task);

        let chat = ChatId::from("chat-mobile");
        assert!(client.chat(&chat).unwrap().live.unwrap().out_of_credit);
        client.switch_chat_account(&chat, "claude/pro").unwrap();
        let detail = client.chat(&chat).unwrap();
        assert!(!detail.live.is_some_and(|live| live.out_of_credit));
        assert_eq!(detail.conversation.quota.as_deref(), Some("claude/pro"));
    }
}
