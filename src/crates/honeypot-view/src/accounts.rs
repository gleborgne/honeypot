//! Several accounts of one harness (spec §14, "Several accounts"), in words: what can be done
//! with each one, what to choose from when one has nothing left, and which one worked.

use honeypot_client::board::{BoardTask, RunAgents, TaskAgent};
use honeypot_client::{AccountUse, AccountUseKind, LiveSession, SignInState, SignInStatus};
use honeypot_core::accounts::{AccountRef, AccountView, AccountsView, HarnessAccounts};
use honeypot_core::projection::{TranscriptEntry, TranscriptItem, WaitReason};
use honeypot_core::{ExecutionId, ExecutionStatus, HarnessKind};
use honeypot_i18n::{tr, trf};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::gauge::{account_name, full_name, harness_name, share_text};
use crate::viewmodel::relative_when;

/// The longest name of an account, as the service checks it.
pub const NAME_LEN: usize = 32;

// ---------------------------------------------------------------- the settings

/// One account in the settings, and what can be done with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountRow {
    pub quota: String,
    pub name: String,
    pub is_default: bool,
    /// The sign-in of the computer: neither renamed nor removed.
    pub machine: bool,
    pub signed_in: Option<bool>,
    pub sign_in: bool,
    pub sign_out: bool,
    /// Places left over it and under it, in the order an automatic switch follows.
    pub up: bool,
    pub down: bool,
}

/// The accounts of a harness, in the order an automatic switch follows.
pub fn account_rows(harness: &HarnessAccounts) -> Vec<AccountRow> {
    let last = harness.accounts.len().saturating_sub(1);
    // With an API key, the accounts change nothing.
    let signs = harness.several && harness.external.is_none();
    let rows = harness.accounts.iter().enumerate();
    rows.map(|(ix, account)| AccountRow {
        quota: account.quota.clone(),
        name: account_name(account),
        is_default: account.is_default,
        machine: account.name.is_none(),
        signed_in: account.signed_in,
        sign_in: signs && account.signed_in != Some(true),
        sign_out: signs && account.signed_in == Some(true),
        up: ix > 0,
        down: ix < last,
    })
    .collect()
}

/// What a harness that cannot hold several accounts, or does not use them, has to say.
pub fn harness_note(harness: &HarnessAccounts) -> Option<String> {
    if harness.external.is_some() {
        return Some(tr("ui.accounts.external"));
    }
    (!harness.several).then(|| tr("ui.accounts.single"))
}

/// Why a name cannot be given; `None`: it can. The service checks it again.
pub fn name_problem(harness: &HarnessAccounts, name: &str, but: Option<&str>) -> Option<String> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > NAME_LEN || name.contains(char::is_control) {
        return Some(tr("api.error.invalid_account_name"));
    }
    let taken = harness.accounts.iter().any(|a| {
        Some(a.quota.as_str()) != but
            && (a.name.as_deref()).is_some_and(|n| n.to_lowercase() == name.to_lowercase())
    });
    taken.then(|| tr("api.error.account_name_taken"))
}

/// "Task: Fix the cache".
pub fn use_text(work: &AccountUse) -> String {
    let title = work.title.clone().or_else(|| work.id.clone());
    let key = match work.kind {
        AccountUseKind::Task => "ui.accounts.used_by.task",
        AccountUseKind::Chat => "ui.accounts.used_by.chat",
        AccountUseKind::Concierge => return tr("ui.accounts.used_by.concierge"),
    };
    trf(key, &[("title", title.unwrap_or_default())])
}

/// The account in a sentence about it: its own name only where there are several.
fn label(harness: &HarnessAccounts, account: &AccountView) -> String {
    let name = harness_name(harness.harness);
    if harness.accounts.len() > 1 {
        format!("{name} · {}", account_name(account))
    } else {
        name
    }
}

// ---------------------------------------------------------------- signing in

/// An account the sign-in bar may speak about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInAsk {
    pub quota: String,
    pub name: String,
    /// New work starts under it: it is worth a word before an agent waits. Only Claude's, the
    /// harness of the first steps, and only when an agent uses it: nobody misses a tool that no
    /// agent uses, and the others may stay signed out on purpose.
    pub usual: bool,
}

/// The accounts whose sign-in is worth a question to the service: each answer runs a command.
/// `claude_used`: an agent of the root folder runs on Claude.
pub fn sign_in_asks(view: &AccountsView, claude_used: bool) -> Vec<SignInAsk> {
    let mut asks = Vec::new();
    for harness in view.harnesses.iter().filter(|h| h.several) {
        let claude = harness.harness == HarnessKind::Claude;
        for account in &harness.accounts {
            let usual = claude && claude_used && account.is_default;
            if usual || account.signed_in == Some(false) {
                asks.push(SignInAsk {
                    quota: account.quota.clone(),
                    name: label(harness, account),
                    usual,
                });
            }
        }
    }
    asks
}

/// What the bar says: the sign-in that runs, else the account agents wait for, else the one that
/// went wrong, else the one of new work. `hidden`: closed by the person; an agent which waits
/// cannot be forgotten.
pub fn sign_in_bar(
    seen: Vec<(SignInAsk, SignInStatus)>,
    hidden: Option<&str>,
) -> Option<(SignInAsk, SignInStatus)> {
    let rank = |(ask, status): &(SignInAsk, SignInStatus)| {
        let state = status.flow.state;
        if state == SignInState::Running {
            return Some(0);
        }
        if status.signed_in != Some(false) || !status.can_sign_in {
            return None;
        }
        if status.waiting_agents > 0 {
            return Some(1);
        }
        let failed = matches!(state, SignInState::Failed | SignInState::TimedOut);
        (hidden != Some(ask.quota.as_str()) && (failed || ask.usual))
            .then_some(2 + u8::from(!failed))
    };
    let ranked = seen.into_iter().filter_map(|one| Some((rank(&one)?, one)));
    ranked.min_by_key(|(rank, _)| *rank).map(|(_, one)| one)
}

// ---------------------------------------------------------------- choosing

/// An account to work under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Choice {
    pub quota: String,
    pub name: String,
    /// What is left of it: "28 % used", "No credit until today 14:30", "Signed out".
    pub level: String,
    /// It has credit, or nobody knows, and it is signed in.
    pub ready: bool,
    /// Nothing can work under it before somebody signs in.
    pub signed_out: bool,
    pub current: bool,
}

fn choice(account: &AccountView, current: &str, now: Timestamp, tz: &TimeZone) -> Choice {
    let signed_out = account.signed_in == Some(false);
    let empty = account.is_empty(now);
    let level = if signed_out {
        tr("ui.accounts.signed_out")
    } else if empty {
        match back_at(account, now) {
            Some(at) => trf(
                "ui.accounts.empty_until",
                &[("when", relative_when(at, now, tz))],
            ),
            None => tr("ui.accounts.no_credit"),
        }
    } else {
        match account.limits.tightest(now).and_then(|w| w.used(now)) {
            Some(used) => trf("ui.accounts.used", &[("share", share_text(Some(used)))]),
            None => tr("ui.accounts.unknown_level"),
        }
    };
    Choice {
        quota: account.quota.clone(),
        name: account_name(account),
        level,
        ready: !signed_out && !empty,
        signed_out,
        current: account.quota == current,
    }
}

/// When the account has credit again: the last of its reached windows starts again.
fn back_at(account: &AccountView, now: Timestamp) -> Option<Timestamp> {
    let reached = account.limits.windows.iter();
    let reached = reached.filter(|w| w.window.scope.is_none() && w.is_reached(now));
    let resets: Option<Vec<Timestamp>> = reached.map(|w| w.resets_at(now)).collect();
    resets?.into_iter().max()
}

fn of_harness<'a>(view: &'a AccountsView, quota: &str) -> Option<&'a HarnessAccounts> {
    let kind = quota.split('/').next().unwrap_or_default();
    let mut harnesses = view.harnesses.iter();
    harnesses.find(|h| h.harness.to_string() == kind)
}

/// The accounts one can go on with instead of `current`, it included. Empty when there is
/// nothing to choose from: one account, or a key that counts for all of them.
pub fn choices(view: &AccountsView, current: &str, now: Timestamp, tz: &TimeZone) -> Vec<Choice> {
    let Some(harness) = of_harness(view, current) else {
        return Vec::new();
    };
    if harness.accounts.len() < 2 || harness.external.is_some() {
        return Vec::new();
    }
    let accounts = harness.accounts.iter();
    accounts.map(|a| choice(a, current, now, tz)).collect()
}

/// "Claude · Pro" for a quota; the harness alone for an account that is gone.
pub fn quota_name(view: &AccountsView, quota: &str) -> String {
    match (view.account(quota), of_harness(view, quota)) {
        (Some((harness, account)), _) => full_name(harness.harness, account),
        (None, Some(harness)) => harness_name(harness.harness),
        (None, None) => crate::thread::harness_title(quota),
    }
}

// ---------------------------------------------------------------- nothing left

/// Work that waits because its account has nothing left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfCredit {
    pub quota: String,
    /// "Claude has no credit left. It comes back today 14:30."
    pub title: String,
    /// What the person can do about it.
    pub help: String,
    /// The other accounts of the harness, the ones with credit first.
    pub others: Vec<Choice>,
}

fn out_of_credit(
    view: &AccountsView,
    quota: &str,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<OutOfCredit> {
    let (harness, account) = view.account(quota)?;
    let name = label(harness, account);
    let title = match back_at(account, now) {
        Some(at) => {
            let when = relative_when(at, now, tz);
            trf("ui.accounts.out.until", &[("name", name), ("when", when)])
        }
        None => trf("ui.accounts.out", &[("name", name)]),
    };
    let mut others = choices(view, quota, now, tz);
    others.retain(|c| !c.current);
    others.sort_by_key(|c| !c.ready);
    let help = if others.iter().any(|c| c.ready) {
        "ui.accounts.out.switch"
    } else if others.is_empty() {
        "ui.accounts.out.wait"
    } else {
        "ui.accounts.out.all"
    };
    Some(OutOfCredit {
        quota: quota.to_owned(),
        title,
        help: tr(help),
        others,
    })
}

/// The accounts of a run that have nothing left while its agents need them.
pub fn run_out_of_credit(
    view: &AccountsView,
    run: &RunAgents,
    now: Timestamp,
    tz: &TimeZone,
) -> Vec<OutOfCredit> {
    if !run.live {
        return Vec::new();
    }
    let live = run.agents.iter().filter(|a| a.status.is_live());
    let mut quotas: Vec<String> = Vec::new();
    for quota in live.filter_map(|agent| agent_quota(view, run, agent)) {
        if !quotas.contains(&quota) {
            quotas.push(quota);
        }
    }
    let empty = |quota: &String| view.account(quota).is_some_and(|(_, a)| a.is_empty(now));
    quotas.retain(empty);
    let found = quotas.iter();
    found
        .filter_map(|quota| out_of_credit(view, quota, now, tz))
        .collect()
}

/// Is this run of the task stopped until its account has credit? An agent that still works, or
/// waits for something else, is not.
pub fn stopped_by_credit(task: &BoardTask, run: &ExecutionId) -> bool {
    let mut agents = task.glance.agents.iter();
    task.latest_execution.as_ref() == Some(run)
        && (task.status == Some(ExecutionStatus::PausedQuota)
            || agents.any(|agent| agent.wait == Some(WaitReason::Quota)))
}

/// The same for one agent.
pub fn agent_out_of_credit(
    view: &AccountsView,
    run: &RunAgents,
    agent: &TaskAgent,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<OutOfCredit> {
    let quota = agent_quota(view, run, agent)?;
    let mut all = run_out_of_credit(view, run, now, tz);
    all.retain(|out| agent.status.is_live() && out.quota == quota);
    all.pop()
}

/// The account of an agent.
pub fn agent_quota(view: &AccountsView, run: &RunAgents, agent: &TaskAgent) -> Option<String> {
    let harness = agent.harness.as_deref()?;
    run_quota(view, run, harness.split(" · ").next()?)
}

/// The account a run works under with this harness, or would start under.
pub fn run_quota(view: &AccountsView, run: &RunAgents, harness: &str) -> Option<String> {
    let mut used = run.accounts.iter();
    if let Some(used) = used.find(|used| used.harness.to_string() == harness) {
        return Some(used.quota());
    }
    let account = of_harness(view, harness)?.default_account()?;
    Some(account.quota.clone())
}

/// The same for a chat, which knows it was refused.
pub fn chat_out_of_credit(
    view: &AccountsView,
    quota: Option<&str>,
    live: Option<&LiveSession>,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<OutOfCredit> {
    live.filter(|live| live.out_of_credit)?;
    out_of_credit(view, quota?, now, tz)
}

// ---------------------------------------------------------------- which one worked

/// "Claude · Pro", as a journal names an account.
pub fn worked_under(harness: HarnessKind, account: Option<&AccountRef>) -> String {
    let name = account.map_or_else(|| tr("ui.gauge.main_account"), |a| a.name.clone());
    format!("{} · {name}", harness_name(harness))
}

/// Follows the accounts of one conversation along its journal.
#[derive(Default)]
pub(crate) struct Changes(Option<Option<AccountRef>>);

impl Changes {
    /// What a new session says of its account; `None`: it is the one of before.
    pub(crate) fn note(&mut self, entry: &TranscriptEntry) -> Option<String> {
        let TranscriptItem::SessionStarted {
            harness,
            account,
            handover,
            ..
        } = &entry.item
        else {
            return None;
        };
        let id = |a: &Option<AccountRef>| a.as_ref().map(|a| a.id.clone());
        let before = self.0.replace(account.clone());
        let changed = before.is_some_and(|before| id(&before) != id(account));
        if !changed && !handover {
            return None;
        }
        let key = if *handover {
            "ui.talk.note.account_afresh"
        } else {
            "ui.talk.note.account"
        };
        let name = worked_under(*harness, account.as_ref());
        Some(trf(key, &[("name", name)]))
    }
}

#[cfg(test)]
mod tests;
