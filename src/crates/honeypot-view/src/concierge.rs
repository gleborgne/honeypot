//! What the Board shows of the concierge (spec §17): when its panel is there, what the refresh
//! button can do, and the task links of the digest. Pure logic over the client's view; the
//! drawing is in `screens/board.rs`, the settings page in `screens/concierge.rs`.

use jiff::Timestamp;

use crate::thread::session::thousands;
use crate::viewmodel;
use honeypot_client::concierge::{ConciergeStatus, ConciergeView, Digest};
use honeypot_core::concierge::WakeSpending;
use honeypot_i18n::{tr, trf, trn};

/// What the "Faire le point" button can do now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refresh {
    Ready,
    /// A digest is being written: the button spins and does nothing.
    Running,
    /// The wake-ups of the day are used up.
    Exhausted {
        used: u32,
        max: u32,
    },
    /// The quota of the concierge's harness is used up.
    QuotaPaused,
}

/// The last wake-up failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Failure<'a> {
    pub reason: Option<&'a str>,
}

/// The panel at the top of the Board.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Panel<'a> {
    pub digest: Option<&'a Digest>,
    pub refresh: Refresh,
    /// The previous digest stays in `digest`: a failure is one more line, never a replacement.
    pub failure: Option<Failure<'a>>,
}

/// What the wake-ups of the day used, in one line. What nobody measured is said, never shown as
/// zero.
pub fn spending(spent: &WakeSpending) -> String {
    if spent.sessions == 0 {
        return tr("ui.concierge.settings.spent_nothing").to_string();
    }
    if spent.unknown == spent.sessions {
        return tr("ui.concierge.settings.spent_unknown").to_string();
    }
    let used = trf(
        "ui.concierge.settings.spent_value",
        &[
            ("input", thousands(spent.input)),
            ("output", thousands(spent.output)),
        ],
    );
    match spent.unknown {
        0 => used,
        n => {
            format!("{used} · {}", trn("ui.concierge.settings.spent_partly", n))
        }
    }
}

/// The panel to draw, or `None` when the Board keeps only its calculated summary line: no
/// concierge on this service, switched off, no agent to run it, or an agent file that does not read.
pub fn panel(view: &ConciergeView) -> Option<Panel<'_>> {
    let on = view.enabled
        && view.agent.is_some()
        && view.agent_error.is_none()
        && view.status != ConciergeStatus::Disabled;
    if !on {
        return None;
    }
    let spent = view.max_wakeups_per_day > 0 && view.wakeups_today >= view.max_wakeups_per_day;
    let refresh = match view.status {
        ConciergeStatus::Running => Refresh::Running,
        ConciergeStatus::QuotaPaused => Refresh::QuotaPaused,
        ConciergeStatus::BudgetExhausted => Refresh::Exhausted {
            used: view.wakeups_today,
            max: view.max_wakeups_per_day,
        },
        _ if spent => Refresh::Exhausted {
            used: view.wakeups_today,
            max: view.max_wakeups_per_day,
        },
        _ => Refresh::Ready,
    };
    Some(Panel {
        digest: view.last_digest.as_ref(),
        refresh,
        failure: (view.status == ConciergeStatus::Failed).then_some(Failure {
            reason: view.status_reason.as_deref(),
        }),
    })
}

/// The tooltip lines of the refresh button: its name, then why it cannot be used (if so).
pub fn refresh_tooltip(refresh: Refresh) -> Vec<String> {
    match refresh {
        Refresh::Ready => vec![tr("ui.concierge.refresh"), tr("ui.concierge.refresh_hint")],
        Refresh::Running => vec![tr("ui.concierge.refresh_running")],
        Refresh::Exhausted { used, max } => vec![
            tr("ui.concierge.refresh_exhausted"),
            trf(
                "ui.concierge.refresh_exhausted_hint",
                &[("used", used.to_string()), ("max", max.to_string())],
            ),
        ],
        Refresh::QuotaPaused => vec![
            tr("ui.concierge.refresh_quota"),
            tr("ui.concierge.refresh_quota_hint"),
        ],
    }
}

/// "publié il y a 2 h".
pub fn published_text(digest: &Digest, now: Timestamp) -> String {
    let minutes = honeypot_client::api::minutes_between(digest.published_at, now);
    trf(
        "ui.concierge.published",
        &[("age", viewmodel::format_age(minutes))],
    )
    .to_string()
}

/// The tooltip of the publication time: the exact day and time, and what the digest covers.
pub fn published_tooltip(digest: &Digest, now: Timestamp, tz: &jiff::tz::TimeZone) -> Vec<String> {
    let mut lines = vec![trf(
        "ui.concierge.published_exact",
        &[(
            "when",
            viewmodel::relative_when(digest.published_at, now, tz),
        )],
    )];
    if let Some(since) = digest.covers_since {
        lines.push(trf(
            "ui.concierge.covers",
            &[("when", viewmodel::relative_when(since, now, tz))],
        ));
    }
    lines
}

/// `claude · haiku`, the harness and model that wrote the digest (product names, not translated).
pub fn author_text(digest: &Digest) -> Option<String> {
    match (&digest.harness, &digest.model) {
        (Some(h), Some(m)) => Some(format!("{h} · {m}")),
        (Some(h), None) => Some(h.clone()),
        (None, Some(m)) => Some(m.clone()),
        (None, None) => None,
    }
}

/// The line shown when there is no digest yet.
pub fn none_text(view: &ConciergeView, now: Timestamp, tz: &jiff::tz::TimeZone) -> String {
    match view.next_digest_at {
        Some(next) => trf(
            "ui.concierge.none_next",
            &[("when", viewmodel::relative_when(next, now, tz))],
        )
        .to_string(),
        None => tr("ui.concierge.none"),
    }
}

/// The line of a failed wake-up: with its reason when the service gave one.
pub fn failure_text(failure: Failure<'_>) -> String {
    match failure.reason {
        Some(reason) => {
            // The service gives a code; a text we do not know is shown as it is.
            let reason = match reason {
                "timeout" => tr("ui.concierge.failure.timeout"),
                "harness_error" => tr("ui.concierge.failure.harness_error"),
                "quota" => tr("ui.concierge.failure.quota"),
                "no_digest" => tr("ui.concierge.failure.no_digest"),
                "interrupted" => tr("ui.concierge.failure.interrupted"),
                other => other.to_owned(),
            };
            trf("ui.concierge.failed", &[("reason", reason)]).to_string()
        }
        None => tr("ui.concierge.failed_plain"),
    }
}

/// The task of `task:<project>/<task>` (`-` for a task without a project). `None` for any other
/// link, or a malformed one.
pub fn parse_task_link(url: &str) -> Option<&str> {
    let rest = url.trim().strip_prefix("task:")?;
    let (project, task) = rest.split_once('/')?;
    let ok = |part: &str| !part.is_empty() && !part.contains(['/', ' ']);
    (ok(project) && ok(task)).then_some(task)
}

#[cfg(test)]
mod tests {
    use super::*;
    use honeypot_client::concierge::{MockCase, MockState};

    fn view(case: MockCase) -> ConciergeView {
        MockState::new(case, |s| {
            Timestamp::from_second(1_800_000_000 - s).expect("timestamp")
        })
        .view
    }

    #[test]
    fn the_panel_shows_only_for_a_working_concierge() {
        let digest = view(MockCase::Digest);
        let panel = panel(&digest).expect("panel");
        assert!(panel.digest.is_some() && panel.failure.is_none());
        assert_eq!(panel.refresh, Refresh::Ready);
        // Without a file, HoneyPot chose the agent.
        assert!(super::panel(&view(MockCase::Automatic)).is_some());
        // Nothing on the Board: no agent, a broken file, switched off.
        assert!(super::panel(&view(MockCase::NoAgent)).is_none());
        assert!(super::panel(&view(MockCase::BadAgent)).is_none());
        let mut off = view(MockCase::Digest);
        off.enabled = false;
        assert!(super::panel(&off).is_none());
        off.enabled = true;
        off.status = ConciergeStatus::Disabled;
        assert!(super::panel(&off).is_none());
    }

    #[test]
    fn the_refresh_button_follows_the_state() {
        let running = view(MockCase::Running);
        assert_eq!(panel(&running).unwrap().refresh, Refresh::Running);
        assert_ne!(Refresh::Running, Refresh::Ready);
        let spent = view(MockCase::Exhausted);
        assert_eq!(
            panel(&spent).unwrap().refresh,
            Refresh::Exhausted { used: 20, max: 20 }
        );
        // The count alone is enough, even if the status still says "idle".
        let mut idle = view(MockCase::Digest);
        idle.wakeups_today = idle.max_wakeups_per_day;
        assert_ne!(panel(&idle).unwrap().refresh, Refresh::Ready);
        let mut quota = view(MockCase::Digest);
        quota.status = ConciergeStatus::QuotaPaused;
        assert_eq!(panel(&quota).unwrap().refresh, Refresh::QuotaPaused);
        // Every state has a tooltip, the unusable ones say why.
        assert_eq!(refresh_tooltip(Refresh::Ready).len(), 2);
        assert_eq!(
            refresh_tooltip(Refresh::Exhausted { used: 1, max: 1 }).len(),
            2
        );
    }

    #[test]
    fn a_failure_keeps_the_previous_digest() {
        let failed = view(MockCase::Failed);
        let panel = panel(&failed).unwrap();
        assert!(panel.digest.is_some());
        let failure = panel.failure.expect("failure");
        assert_eq!(failure.reason, Some("délai de 5 min dépassé"));
        assert!(failure_text(failure).contains("délai de 5 min"));
        assert!(!failure_text(Failure { reason: None }).is_empty());
        let code = failure_text(Failure {
            reason: Some("harness_error"),
        });
        assert!(!code.contains("harness_error"), "{code}");
    }

    #[test]
    fn no_digest_yet_says_when_the_next_one_comes() {
        let tz = jiff::tz::TimeZone::UTC;
        let now = Timestamp::from_second(1_800_000_000).unwrap();
        let none = view(MockCase::NoDigest);
        assert!(panel(&none).unwrap().digest.is_none());
        assert!(none.next_digest_at.is_some());
        let mut without_next = none.clone();
        without_next.next_digest_at = None;
        assert_ne!(
            none_text(&none, now, &tz),
            none_text(&without_next, now, &tz)
        );
    }

    #[test]
    fn task_links_are_read_strictly() {
        assert_eq!(parse_task_link("task:api/t-dates"), Some("t-dates"));
        assert_eq!(parse_task_link(" task:honeypot/t1 "), Some("t1"));
        assert_eq!(parse_task_link("task:-/t2"), Some("t2"));
        for bad in [
            "https://example.com",
            "task:",
            "task:api",
            "task:/t1",
            "task:api/",
            "task:api/a/b",
            "task:api/a b",
            "Task:api/t1",
            "",
        ] {
            assert_eq!(parse_task_link(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn publication_texts_read_in_both_languages() {
        let digest = view(MockCase::Digest).last_digest.unwrap();
        let now = digest.published_at + jiff::SignedDuration::from_secs(3 * 3600);
        assert!(published_text(&digest, now).contains("3"));
        let lines = published_tooltip(&digest, now, &jiff::tz::TimeZone::UTC);
        assert_eq!(lines.len(), 2, "exact time, then what it covers");
        assert_eq!(author_text(&digest).as_deref(), Some("claude · haiku"));
    }

    #[test]
    fn what_nobody_measured_is_not_shown_as_zero() {
        let spent = |sessions, unknown| WakeSpending {
            sessions,
            input: 96_400,
            output: 5_300,
            cached: 0,
            unknown,
        };
        let nothing = spending(&WakeSpending::default());
        let unknown = spending(&spent(2, 2));
        assert_ne!(nothing, unknown);
        assert!(!unknown.contains('0'), "{unknown}");
        let all = spending(&spent(3, 0));
        assert!(all.contains("96") && all.contains("400"), "{all}");
        let partly = spending(&spent(3, 1));
        assert!(
            partly.starts_with(&all) && partly.len() > all.len(),
            "{partly}"
        );
    }
}
