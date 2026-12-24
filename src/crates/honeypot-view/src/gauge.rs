//! What is left of the subscriptions (spec §14, "Subscription gauge"), in words: the windows of
//! an account, the items of the status bar, the warnings of the Board and of a launch.
//!
//! A level that is not known is written "unknown", and an old reading says its age.

use std::cmp::Reverse;

use honeypot_client::{AgentDetail, LaunchQuota, OrchestrationSummary, StepKind};
use honeypot_core::HarnessKind;
use honeypot_core::accounts::{AccountView, AccountsView, GaugeState, HarnessAccounts};
use honeypot_core::limits::{LimitReading, LimitWindow};
use honeypot_i18n::{tr, trf, trn};
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::style::AppIcon;
use crate::viewmodel::{format_age_seconds, relative_when, seconds_since};

/// Under this width of the window, the status bar leaves the names out.
const NAMES_FROM: f32 = 900.;

/// The names a warning gives before "+3".
const NAMES_SHOWN: usize = 3;

/// How full a window is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Unknown,
    Calm,
    /// From the share the person chose.
    High,
    /// Nothing is left.
    Full,
}

impl Level {
    fn of(used: Option<u8>, warn_from: u8) -> Self {
        match used {
            None => Self::Unknown,
            Some(100) => Self::Full,
            Some(used) if used >= warn_from => Self::High,
            Some(_) => Self::Calm,
        }
    }
}

/// Product names: not translated.
pub fn harness_name(harness: HarnessKind) -> String {
    match harness {
        HarnessKind::Claude => "Claude".into(),
        HarnessKind::Codex => "Codex".into(),
        HarnessKind::Antigravity => "Antigravity".into(),
        HarnessKind::Opencode => "OpenCode".into(),
        HarnessKind::Pi => "Pi".into(),
        HarnessKind::Acp => "ACP".into(),
        HarnessKind::Fake => harness.to_string(),
    }
}

pub fn harness_icon(harness: HarnessKind) -> AppIcon {
    match harness {
        HarnessKind::Claude => AppIcon::HarnessClaude,
        HarnessKind::Codex => AppIcon::HarnessCodex,
        HarnessKind::Antigravity => AppIcon::HarnessAntigravity,
        _ => AppIcon::Agent,
    }
}

/// The name of an account beside its harness.
pub fn account_name(account: &AccountView) -> String {
    match &account.name {
        Some(name) => name.clone(),
        None => tr("ui.gauge.main_account"),
    }
}

/// "Claude", or "Claude · work" for an account HoneyPot added.
pub fn full_name(harness: HarnessKind, account: &AccountView) -> String {
    match &account.name {
        Some(name) => format!("{} · {name}", harness_name(harness)),
        None => harness_name(harness),
    }
}

/// "5 h", "1 week", "1 week · Opus".
pub fn window_name(window: &LimitWindow) -> String {
    let lasts = window.minutes.map(|minutes| match minutes {
        m if m % 10_080 == 0 => trn("ui.gauge.weeks", m / 10_080),
        m if m % 1_440 == 0 => trn("ui.gauge.days", m / 1_440),
        m if m % 60 == 0 => trn("ui.gauge.hours", m / 60),
        m => trn("ui.gauge.minutes", m),
    });
    match (lasts, &window.scope) {
        (Some(lasts), Some(scope)) => format!("{lasts} · {scope}"),
        (Some(lasts), None) => lasts,
        (None, Some(scope)) => scope.clone(),
        (None, None) => tr("ui.gauge.window"),
    }
}

/// "73 %", or "unknown".
pub fn share_text(used: Option<u8>) -> String {
    used.map_or_else(|| tr("ui.gauge.unknown"), |n| trn("ui.gauge.percent", n))
}

/// One limit window of an account, as a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRow {
    pub name: String,
    pub used: Option<u8>,
    pub share: String,
    pub level: Level,
    /// "resets today 14:30"; empty when it is not known.
    pub reset: String,
    /// "read 2 h ago".
    pub read: String,
    pub old: bool,
}

fn row(reading: &LimitReading, warn_from: u8, now: Timestamp, tz: &TimeZone) -> WindowRow {
    let used = reading.used(now);
    let reset = reading.resets_at(now).map(|at| {
        let when = relative_when(at, now, tz);
        trf("ui.gauge.resets", &[("when", when)])
    });
    WindowRow {
        name: window_name(&reading.window),
        used,
        share: share_text(used),
        level: Level::of(used, warn_from),
        reset: reset.unwrap_or_default(),
        read: read_text(reading, now),
        old: reading.is_old(now),
    }
}

fn read_text(reading: &LimitReading, now: Timestamp) -> String {
    let age = format_age_seconds(seconds_since(reading.read_at, now));
    let key = if reading.is_old(now) {
        "ui.gauge.read_old"
    } else {
        "ui.gauge.read"
    };
    trf(key, &[("age", age)])
}

/// The windows of an account, in the order its harness gives them.
pub fn rows(account: &AccountView, warn_from: u8, now: Timestamp, tz: &TimeZone) -> Vec<WindowRow> {
    let windows = account.limits.windows.iter();
    windows.map(|w| row(w, warn_from, now, tz)).collect()
}

/// Why there is nothing, or nothing new, to show for an account.
pub fn note(account: &AccountView, now: Timestamp) -> Option<String> {
    let known = !account.limits.windows.is_empty();
    match account.gauge {
        // The agents know it before the gauge does.
        _ if account.paused && !account.limits.windows.iter().any(|w| w.is_reached(now)) => {
            Some(tr("ui.gauge.paused"))
        }
        GaugeState::Unread => Some(tr("ui.gauge.unread")),
        GaugeState::Unsupported => Some(tr("ui.gauge.unsupported")),
        GaugeState::Unavailable if known => Some(tr("ui.gauge.unavailable_kept")),
        GaugeState::Unavailable => Some(tr("ui.gauge.unavailable")),
        GaugeState::Read if !known => Some(tr("ui.gauge.no_limit")),
        GaugeState::Read => None,
    }
}

// ---------------------------------------------------------------- status bar

/// One harness in the status bar: the tightest window of the account its new agents use.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BarItem {
    pub harness: HarnessKind,
    pub icon: AppIcon,
    pub name: String,
    pub share: String,
    pub level: Level,
    /// The reading is old: a mark says it.
    pub old: bool,
    /// Said by a screen reader.
    pub label: String,
    /// On hover: every window of the account.
    pub tip: Vec<String>,
}

/// The harnesses that say something of their limits.
pub fn bar_items(view: &AccountsView, now: Timestamp, tz: &TimeZone) -> Vec<BarItem> {
    let says = view.harnesses.iter().filter(|h| {
        let mut accounts = h.accounts.iter();
        accounts.any(|a| !matches!(a.gauge, GaugeState::Unsupported) || a.paused)
    });
    says.filter_map(|h| bar_item(h, view.warn_from, now, tz))
        .collect()
}

fn bar_item(
    harness: &HarnessAccounts,
    warn_from: u8,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<BarItem> {
    let account = harness.default_account()?;
    let tightest = account.limits.tightest(now);
    let used = if account.is_empty(now) {
        Some(100)
    } else {
        tightest.and_then(|w| w.used(now))
    };
    let name = full_name(harness.harness, account);
    let share = share_text(used);
    let window = tightest.map(|w| window_name(&w.window));
    let label = match window {
        Some(window) => trf(
            "ui.gauge.bar.label",
            &[
                ("name", name.clone()),
                ("share", share.clone()),
                ("window", window),
            ],
        ),
        None => format!("{name} : {share}"),
    };
    let mut tip = vec![name.clone()];
    tip.extend(rows(account, warn_from, now, tz).into_iter().map(|row| {
        let mut said = vec![format!("{} : {}", row.name, row.share), row.reset];
        if row.old {
            said.push(row.read);
        }
        said.retain(|text| !text.is_empty());
        said.join(" · ")
    }));
    tip.extend(note(account, now));
    Some(BarItem {
        harness: harness.harness,
        icon: harness_icon(harness.harness),
        name,
        share,
        level: Level::of(used, warn_from),
        old: tightest.is_some_and(|w| w.is_old(now)),
        label,
        tip,
    })
}

/// Whether the status bar has room for the names beside the icons.
pub fn bar_shows_names(width: f32) -> bool {
    width >= NAMES_FROM
}

// ---------------------------------------------------------------- warnings

/// An account close to a limit, or at it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Warning {
    pub quota: String,
    pub icon: AppIcon,
    pub level: Level,
    pub text: String,
    /// The agents that work under this account, and the recipes that use them; may be empty.
    pub concerns: String,
    /// The windows it speaks of, to close it.
    pub periods: Vec<String>,
    /// When all of them have started again; `None` when one does not say.
    pub over_at: Option<Timestamp>,
}

/// The warnings the person has not closed, the tightest first.
pub fn board_warnings(
    view: &AccountsView,
    agents: &[AgentDetail],
    recipes: &[OrchestrationSummary],
    now: Timestamp,
    tz: &TimeZone,
) -> Vec<Warning> {
    let mut found: Vec<Warning> = Vec::new();
    for harness in &view.harnesses {
        for account in &harness.accounts {
            let windows = account.warnings(view.warn_from, now);
            let warned = warning(harness.harness, account, &windows, view.warn_from, now, tz);
            let Some(mut warned) = warned else { continue };
            if account.is_default {
                warned.concerns = concerned(harness.harness, agents, recipes);
            }
            found.push(warned);
        }
    }
    found.sort_by_key(|w| Reverse(w.level));
    found
}

/// What the accounts of a launch have left, when that is little. Closing a warning on the Board
/// does not hide it here: the launch is about to use that account.
pub fn launch_warnings(
    view: &AccountsView,
    quotas: &[LaunchQuota],
    now: Timestamp,
    tz: &TimeZone,
) -> Vec<Warning> {
    let mut found: Vec<Warning> = Vec::new();
    for used in quotas {
        let Some((harness, account)) = view.account(&used.quota) else {
            continue;
        };
        let windows = account.limits.from_share(view.warn_from, now);
        let warned = warning(harness.harness, account, &windows, view.warn_from, now, tz);
        let Some(mut warned) = warned else { continue };
        warned.concerns = agents_text(&used.agents);
        found.push(warned);
    }
    found.sort_by_key(|w| Reverse(w.level));
    found
}

fn warning(
    harness: HarnessKind,
    account: &AccountView,
    windows: &[&LimitReading],
    warn_from: u8,
    now: Timestamp,
    tz: &TimeZone,
) -> Option<Warning> {
    let first = windows.first()?;
    let used = first.used(now)?;
    let level = Level::of(Some(used), warn_from);
    let over_at = (windows.iter().map(|w| w.resets_at(now))).collect::<Option<Vec<_>>>();
    let over_at = over_at.and_then(|all| all.into_iter().max());
    let mut args = vec![
        ("name", full_name(harness, account)),
        ("share", share_text(Some(used))),
        ("window", window_name(&first.window)),
    ];
    let key = match (level, first.resets_at(now)) {
        (Level::Full, Some(at)) => {
            args.push(("when", relative_when(at, now, tz)));
            "ui.gauge.warning.full_until"
        }
        (Level::Full, None) => "ui.gauge.warning.full",
        (_, Some(at)) => {
            args.push(("when", relative_when(at, now, tz)));
            "ui.gauge.warning.high_until"
        }
        (_, None) => "ui.gauge.warning.high",
    };
    let mut text = trf(key, &args);
    if first.is_old(now) {
        text = format!("{text} ({})", read_text(first, now));
    }
    Some(Warning {
        quota: account.quota.clone(),
        icon: harness_icon(harness),
        level,
        text,
        concerns: String::new(),
        periods: windows.iter().map(|w| w.period()).collect(),
        over_at,
    })
}

/// "Agents: dev, reviewer. Recipes: delivery."
fn concerned(
    harness: HarnessKind,
    agents: &[AgentDetail],
    recipes: &[OrchestrationSummary],
) -> String {
    let kind = harness.to_string();
    let mine: Vec<String> = agents
        .iter()
        .filter(|a| a.harness == kind)
        .map(|a| a.name.clone())
        .collect();
    let uses = |recipe: &&OrchestrationSummary| {
        let mut steps = recipe.steps.iter();
        steps.any(|s| {
            matches!(s.kind, StepKind::Agent | StepKind::Supervised)
                && s.detail
                    .split([' ', ','])
                    .any(|word| mine.iter().any(|a| a == word))
        })
    };
    let recipes: Vec<String> = recipes.iter().filter(uses).map(|r| r.id.clone()).collect();
    let agents = agents_text(&mine);
    if recipes.is_empty() {
        return agents;
    }
    let recipes = trf("ui.gauge.warning.recipes", &[("names", names(&recipes))]);
    format!("{agents} {recipes}")
}

fn agents_text(agents: &[String]) -> String {
    if agents.is_empty() {
        return String::new();
    }
    trf("ui.gauge.warning.agents", &[("names", names(agents))])
}

fn names(all: &[String]) -> String {
    let shown = all.iter().take(NAMES_SHOWN).cloned().collect::<Vec<_>>();
    let more = all.len().saturating_sub(NAMES_SHOWN);
    let shown = shown.join(", ");
    if more == 0 {
        shown
    } else {
        format!("{shown} +{more}")
    }
}

/// The moment to plan a launch for once the limit is over, as the service reads it. A minute
/// later: the harness may be a little late.
pub fn after(over_at: Timestamp, tz: &TimeZone) -> String {
    let at = over_at + jiff::SignedDuration::from_secs(119);
    at.to_zoned_datetime(tz.clone())
        .strftime("%Y-%m-%d %H:%M")
        .to_string()
}

#[cfg(test)]
mod tests;
