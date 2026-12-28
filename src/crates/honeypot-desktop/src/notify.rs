//! Operating-system notifications (spec §13): a toast when something needs the human (a new
//! inbox item) and when an execution ends.
//!
//! The module has three parts:
//!
//! - [`Tracker`]: pure logic. It diffs the inbox and the task cards between two polls and says
//!   which [`Toast`]s to show (dedupe, the switches of the machine settings, texts).
//!   Unit-tested, no I/O.
//! - [`Notifier`]: the one-method seam over the OS. [`OsNotifier`] is the real one.
//! - [`spawn`]: a background thread that feeds the tracker from a [`ServiceClient`]. It lives
//!   as long as the process, not as long as the window: the tray keeps the app running with
//!   no window open, and that is exactly when a toast is most useful.
//!
//! Detection works on the data the client cache already fetches (inbox list and kanban cards),
//! not on raw WebSocket frames: a frame does not say whether the item is new, and a reconnect
//! replays nothing. The first successful read of each list only records what already exists,
//! so nothing is notified for items that were there when the app started.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::mpsc::RecvTimeoutError;
use std::time::{Duration, Instant};

use honeypot_core::{ExecutionStatus, ProjectId, RequestId, TaskId};
use jiff::Timestamp;

use honeypot_client::{Decision, DecisionBody, NotificationSettings, ServiceClient, TaskCard};
use honeypot_view::viewmodel;

/// Longest detail text in a toast body (Windows truncates anyway; keep it readable).
const DETAIL_MAX_CHARS: usize = 120;
/// How often the lists are read even without a service event (the cache refetches by TTL).
const POLL_EVERY: Duration = Duration::from_secs(3);
/// How often the switches are read again from the machine settings.
const PREFS_EVERY: Duration = Duration::from_secs(10);

/// A notification, already translated.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Toast {
    pub title: String,
    pub body: String,
}

/// The OS side. Tests use a recording fake so no toast pops up.
pub trait Notifier: Send + 'static {
    fn show(&self, toast: &Toast) -> Result<(), String>;
}

/// The switches of the machine settings (approval, question, review, finished, stalled). While
/// the settings are not known yet, all are on (`Default`).
pub type NotifyPrefs = NotificationSettings;

/// Whether the switches let an inbox item through.
fn wants(prefs: &NotifyPrefs, body: &DecisionBody) -> bool {
    match body {
        DecisionBody::Permission { .. } => prefs.approval,
        DecisionBody::Question { .. } | DecisionBody::StepFailure { .. } => prefs.question,
        DecisionBody::PlanReview { .. }
        | DecisionBody::DiffReview { .. }
        | DecisionBody::TaskProposal { .. } => prefs.review,
        DecisionBody::StuckAlert { .. } => prefs.stalled,
    }
}

/// Remembers what was already seen between two polls. See the module docs.
#[derive(Debug, Default)]
pub struct Tracker {
    inbox: Option<HashSet<RequestId>>,
    /// The items already overdue at the last poll: each gets ONE reminder, when it enters.
    overdue: HashSet<RequestId>,
    /// Latest execution status per task; `None` once the first read recorded the baseline.
    tasks: Option<HashMap<TaskId, Option<ExecutionStatus>>>,
}

impl Tracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Toasts for the inbox items that appeared since the last call. The first call only
    /// records the baseline. An item the concierge still looks at counts as not there yet: it
    /// is notified when the concierge leaves it to the human. So does a review while an agent
    /// works again: it is notified (again) when that agent has finished.
    pub fn observe_inbox(
        &mut self,
        lang: &str,
        items: &[Decision],
        prefs: &NotifyPrefs,
        now: Timestamp,
    ) -> Vec<Toast> {
        let items: Vec<&Decision> = items
            .iter()
            .filter(|d| {
                !d.agent_at_work
                    && (d.concierge_until.is_none_or(|until| until <= now)
                        || self.inbox.as_ref().is_some_and(|seen| seen.contains(&d.id)))
            })
            .collect();
        let current: HashSet<RequestId> = items.iter().map(|d| d.id.clone()).collect();
        let now_overdue: HashSet<RequestId> = items
            .iter()
            .filter(|d| d.overdue)
            .map(|d| d.id.clone())
            .collect();
        // Answered items leave the sets, so they never grow without bound.
        let was_overdue = std::mem::replace(&mut self.overdue, now_overdue);
        let Some(previous) = self.inbox.replace(current) else {
            return Vec::new();
        };
        let mut toasts: Vec<Toast> = items
            .iter()
            .filter(|d| !previous.contains(&d.id) && wants(prefs, &d.body))
            .map(|d| decision_toast(lang, d))
            .collect();
        // The reminder of a long human wait: once, for an item that was already there (a new
        // item got its own toast), when it becomes overdue.
        if prefs.stalled {
            toasts.extend(
                items
                    .iter()
                    .filter(|d| {
                        d.overdue && previous.contains(&d.id) && !was_overdue.contains(&d.id)
                    })
                    .map(|d| overdue_toast(lang, d)),
            );
        }
        toasts
    }

    /// Toasts for the executions that ended (succeeded or failed) since the last call. The
    /// first call only records the baseline.
    pub fn observe_tasks(
        &mut self,
        lang: &str,
        cards: &[TaskCard],
        prefs: &NotifyPrefs,
    ) -> Vec<Toast> {
        let current: HashMap<TaskId, Option<ExecutionStatus>> =
            cards.iter().map(|c| (c.id.clone(), c.status)).collect();
        let Some(previous) = self.tasks.replace(current) else {
            return Vec::new();
        };
        cards
            .iter()
            .filter(|card| {
                let was_running = matches!(previous.get(&card.id), Some(Some(s)) if !ended(*s));
                let ends_now = matches!(
                    card.status,
                    Some(ExecutionStatus::Succeeded | ExecutionStatus::Failed)
                );
                was_running && ends_now && prefs.finished
            })
            .map(|card| finished_toast(lang, card))
            .collect()
    }
}

/// An execution that will not move on its own.
fn ended(status: ExecutionStatus) -> bool {
    matches!(
        status,
        ExecutionStatus::Succeeded
            | ExecutionStatus::Failed
            | ExecutionStatus::Cancelled
            | ExecutionStatus::Interrupted
    )
}

fn tr(lang: &str, key: &str, args: &[(&str, String)]) -> String {
    honeypot_i18n::translate_in(lang, key, args)
}

fn title(lang: &str, key: &str) -> String {
    format!("HoneyPot — {}", tr(lang, key, &[]))
}

fn body(lang: &str, project: &ProjectId, task: &str, detail: &str) -> String {
    let base = tr(
        lang,
        "ui.notify.body",
        &[("project", project.to_string()), ("task", task.to_owned())],
    );
    let detail = shorten(detail);
    if detail.is_empty() {
        base
    } else {
        tr(
            lang,
            "ui.notify.detail",
            &[("body", base), ("detail", detail)],
        )
    }
}

/// One line, at most [`DETAIL_MAX_CHARS`] characters.
fn shorten(text: &str) -> String {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= DETAIL_MAX_CHARS {
        return flat;
    }
    let cut: String = flat.chars().take(DETAIL_MAX_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

/// What the decision is about, as a toast title key and a detail line.
fn decision_summary(lang: &str, d: &Decision) -> (&'static str, String) {
    let (key, detail) = match &d.body {
        DecisionBody::Permission { command, .. } => ("ui.notify.permission", command.as_str()),
        DecisionBody::Question { text, .. } => ("ui.notify.question", text.as_str()),
        DecisionBody::PlanReview { title, .. } => ("ui.notify.plan_review", title.as_str()),
        DecisionBody::DiffReview { summary, .. } => ("ui.notify.review", summary.as_str()),
        DecisionBody::StepFailure { error, .. } => ("ui.notify.step_failure", error.as_str()),
        DecisionBody::TaskProposal { title, .. } => ("ui.notify.proposal", title.as_str()),
        DecisionBody::StuckAlert { rule, details, .. } => {
            let sentence = viewmodel::stall_sentence_with(&|k, a| tr(lang, k, a), *rule, details);
            return ("ui.notify.stalled", sentence);
        }
    };
    (key, detail.to_owned())
}

fn decision_toast(lang: &str, d: &Decision) -> Toast {
    let (key, detail) = decision_summary(lang, d);
    Toast {
        title: title(lang, key),
        body: body(lang, &d.project, &d.task_title, &detail),
    }
}

/// The one reminder of a decision that waits for too long.
fn overdue_toast(lang: &str, d: &Decision) -> Toast {
    let (_, detail) = decision_summary(lang, d);
    Toast {
        title: title(lang, "ui.notify.overdue"),
        body: body(lang, &d.project, &d.task_title, &detail),
    }
}

fn finished_toast(lang: &str, card: &TaskCard) -> Toast {
    let key = if card.status == Some(ExecutionStatus::Failed) {
        "ui.notify.failed"
    } else {
        "ui.notify.finished"
    };
    Toast {
        title: title(lang, key),
        body: body(lang, &card.project, &card.title, ""),
    }
}

// ---------------------------------------------------------------- the OS

/// Real toasts through `notify-rust`: WinRT toasts on Windows, Notification Center on macOS,
/// the freedesktop D-Bus service on Linux.
///
/// Windows: a toast needs an AppUserModelID. An unpackaged exe has none registered, and a toast
/// sent under an unknown id is dropped silently. The installer registers one ([`identity::toast_id`]).
/// Without it, `notify-rust` uses the id of Windows PowerShell, which is always registered: the
/// toast shows and works, but its source line reads "Windows PowerShell".
///
/// [`identity::toast_id`]: crate::identity::toast_id
pub struct OsNotifier;

impl Notifier for OsNotifier {
    fn show(&self, toast: &Toast) -> Result<(), String> {
        let mut notification = notify_rust::Notification::new();
        notification.summary(&toast.title).body(&toast.body);
        #[cfg(windows)]
        if let Some(id) = crate::identity::toast_id() {
            notification.app_id(id);
        }
        #[cfg(target_os = "linux")]
        notification.appname("HoneyPot").icon("honeypot");
        notification
            .show()
            .map(|_| ())
            .map_err(|error| error.to_string())
    }
}

// ---------------------------------------------------------------- the feed

/// The switches of the machine settings, or all on while they are not available.
fn read_prefs(client: &dyn ServiceClient) -> NotifyPrefs {
    client
        .global_settings()
        .map(|g| g.settings.notifications)
        .unwrap_or_default()
}

/// One round: read the lists, show the toasts. A failed read (service down, cache still
/// loading) is skipped; the next round tries again.
pub fn poll_once(
    client: &dyn ServiceClient,
    tracker: &mut Tracker,
    prefs: &NotifyPrefs,
    notifier: &dyn Notifier,
) {
    let lang = honeypot_i18n::current_locale();
    let mut toasts = Vec::new();
    if let Ok(items) = client.inbox() {
        toasts.extend(tracker.observe_inbox(&lang, &items, prefs, Timestamp::now()));
    }
    if let Ok(cards) = client.kanban() {
        toasts.extend(tracker.observe_tasks(&lang, &cards, prefs));
    }
    for toast in &toasts {
        if let Err(error) = notifier.show(toast) {
            eprintln!("honeypot-desktop: cannot show a notification: {error}");
        }
    }
}

/// Starts the notification thread of a machine. It ends when nobody else holds its `client`.
/// `here`: the service of this computer, which keeps what the person wants to be told.
pub fn spawn(
    client: &Arc<dyn ServiceClient>,
    here: &Arc<dyn ServiceClient>,
    notifier: impl Notifier,
) {
    let events = client.subscribe();
    let (client, here) = (Arc::downgrade(client), Arc::downgrade(here));
    let started = std::thread::Builder::new()
        .name("honeypot-notify".into())
        .spawn(move || {
            let mut tracker = Tracker::new();
            let mut prefs: Option<(Instant, NotifyPrefs)> = None;
            loop {
                let (Some(client), Some(here)) = (client.upgrade(), here.upgrade()) else {
                    return;
                };
                let current = match prefs {
                    Some((read, current)) if read.elapsed() < PREFS_EVERY => current,
                    _ => {
                        let current = read_prefs(here.as_ref());
                        prefs = Some((Instant::now(), current));
                        current
                    }
                };
                poll_once(client.as_ref(), &mut tracker, &current, &notifier);
                drop((client, here));
                match events.recv_timeout(POLL_EVERY) {
                    Ok(_) => while events.try_recv().is_ok() {},
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            }
        });
    if let Err(error) = started {
        eprintln!("honeypot-desktop: cannot start the notification thread: {error}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    fn decision(id: &str, project: &str, body: DecisionBody) -> Decision {
        Decision {
            id: id.into(),
            execution: "e1".into(),
            task: "t1".into(),
            task_title: "Add login".into(),
            project: project.into(),
            project_name: String::new(),
            step: "s1".into(),
            minutes_ago: 0,
            asked_at: None,
            body,
            overdue: false,
            concierge_until: None,
            agent_at_work: false,
        }
    }

    fn permission(id: &str) -> Decision {
        decision(
            id,
            "demo",
            DecisionBody::Permission {
                agent: "dev".into(),
                command: "Bash: cargo test".into(),
                reason: String::new(),
                tool: "Bash".into(),
                input: serde_json::json!({"command": "cargo test"}),
            },
        )
    }

    fn card(task: &str, status: Option<ExecutionStatus>) -> TaskCard {
        TaskCard {
            id: task.into(),
            project: "demo".into(),
            project_name: String::new(),
            title: "Add login".into(),
            orchestration: "flow".into(),
            status,
            steps_total: 0,
            steps_done: 0,
            human_step: None,
            current_step: None,
            minutes: None,
            badges: Vec::new(),
            ticket: None,
            depends_on: Vec::new(),
            depends_on_title: None,
            activity: Default::default(),
        }
    }

    fn all_on() -> NotifyPrefs {
        NotifyPrefs::default()
    }

    #[test]
    fn items_present_at_start_are_not_notified_but_new_ones_are_once() {
        let mut tracker = Tracker::new();
        let first =
            tracker.observe_inbox("en", &[permission("r1")], &all_on(), Timestamp::UNIX_EPOCH);
        assert!(first.is_empty());
        let both = [permission("r1"), permission("r2")];
        let toasts = tracker.observe_inbox("en", &both, &all_on(), Timestamp::UNIX_EPOCH);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — Permission requested");
        assert_eq!(toasts[0].body, "demo · Add login — Bash: cargo test");
        // Same list again (a refresh, a reconnect): nothing.
        assert!(
            tracker
                .observe_inbox("en", &both, &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
    }

    #[test]
    fn an_empty_first_read_is_a_baseline_too() {
        let mut tracker = Tracker::new();
        assert!(
            tracker
                .observe_inbox("en", &[], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
        assert_eq!(
            tracker
                .observe_inbox("en", &[permission("r1")], &all_on(), Timestamp::UNIX_EPOCH)
                .len(),
            1
        );
    }

    #[test]
    fn every_inbox_kind_has_its_own_title() {
        let kinds = [
            (
                DecisionBody::Question {
                    text: "Which   db?".into(),
                    options: Vec::new(),
                },
                "HoneyPot — Question from an agent",
                "demo · Add login — Which db?",
            ),
            (
                DecisionBody::DiffReview {
                    summary: String::new(),
                    files: 2,
                    last_step: false,
                    unchanged: false,
                    verdict: None,
                },
                "HoneyPot — Review requested",
                "demo · Add login",
            ),
            (
                DecisionBody::PlanReview {
                    plan_file: "plan.md".into(),
                    author: "a".into(),
                    title: "The plan".into(),
                    steps: Vec::new(),
                    criteria: Vec::new(),
                },
                "HoneyPot — Plan review requested",
                "demo · Add login — The plan",
            ),
            (
                DecisionBody::StepFailure {
                    agent: None,
                    error: "boom".into(),
                },
                "HoneyPot — A step needs a decision",
                "demo · Add login — boom",
            ),
        ];
        for (body, title, text) in kinds {
            let toast = decision_toast("en", &decision("r", "demo", body));
            assert_eq!(toast.title, title);
            assert_eq!(toast.body, text);
        }
    }

    #[test]
    fn the_switches_filter_by_kind() {
        let mut tracker = Tracker::new();
        tracker.observe_inbox("en", &[], &all_on(), Timestamp::UNIX_EPOCH);
        let question = |id: &str| {
            decision(
                id,
                "demo",
                DecisionBody::Question {
                    text: "?".into(),
                    options: Vec::new(),
                },
            )
        };
        let items = [permission("r1"), question("r2")];
        let no_questions = NotifyPrefs {
            question: false,
            ..all_on()
        };
        let toasts = tracker.observe_inbox("en", &items, &no_questions, Timestamp::UNIX_EPOCH);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — Permission requested");
        let no_approvals = NotifyPrefs {
            approval: false,
            ..all_on()
        };
        let later = [permission("r3"), question("r4")];
        let toasts = tracker.observe_inbox("en", &later, &no_approvals, Timestamp::UNIX_EPOCH);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — Question from an agent");
        // A muted item is still remembered: it does not toast later when the switch flips.
        assert!(
            tracker
                .observe_inbox("en", &later, &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
    }

    #[test]
    fn french_texts_come_from_the_catalog() {
        let toast = decision_toast("fr", &permission("r1"));
        assert_eq!(toast.title, "HoneyPot — Permission demandée");
    }

    #[test]
    fn long_details_are_cut_on_one_line() {
        let long = "word ".repeat(100);
        let short = shorten(&long);
        assert_eq!(short.chars().count(), DETAIL_MAX_CHARS);
        assert!(short.ends_with('…') && !short.contains('\n'));
    }

    #[test]
    fn a_running_execution_that_ends_notifies_once() {
        let mut tracker = Tracker::new();
        let running = [card("t1", Some(ExecutionStatus::Running))];
        assert!(tracker.observe_tasks("en", &running, &all_on()).is_empty());
        let done = [card("t1", Some(ExecutionStatus::Succeeded))];
        let toasts = tracker.observe_tasks("en", &done, &all_on());
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — Run finished");
        assert_eq!(toasts[0].body, "demo · Add login");
        assert!(tracker.observe_tasks("en", &done, &all_on()).is_empty());
    }

    #[test]
    fn failures_notify_but_cancellations_and_old_endings_do_not() {
        let mut tracker = Tracker::new();
        // Already ended at start-up: baseline, no toast.
        let start = [
            card("t1", Some(ExecutionStatus::Failed)),
            card("t2", Some(ExecutionStatus::Running)),
            card("t3", Some(ExecutionStatus::WaitingReview)),
        ];
        assert!(tracker.observe_tasks("en", &start, &all_on()).is_empty());
        let later = [
            card("t1", Some(ExecutionStatus::Failed)),
            card("t2", Some(ExecutionStatus::Failed)),
            card("t3", Some(ExecutionStatus::Cancelled)),
        ];
        let toasts = tracker.observe_tasks("en", &later, &all_on());
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — Run failed");
    }

    #[test]
    fn the_finished_switch_turns_the_toast_off() {
        let mut tracker = Tracker::new();
        tracker.observe_tasks(
            "en",
            &[card("t1", Some(ExecutionStatus::Running))],
            &all_on(),
        );
        let done = [card("t1", Some(ExecutionStatus::Succeeded))];
        let off = NotifyPrefs {
            finished: false,
            ..all_on()
        };
        assert!(tracker.observe_tasks("en", &done, &off).is_empty());
    }

    fn alert(id: &str) -> Decision {
        decision(
            id,
            "demo",
            DecisionBody::StuckAlert {
                rule: honeypot_client::StallRule::RepeatedError,
                agent: Some("dev".into()),
                details: honeypot_client::StallDetails {
                    count: Some(4),
                    error: Some("test x failed".into()),
                    ..Default::default()
                },
            },
        )
    }

    #[test]
    fn a_new_alert_notifies_once_with_its_reason_and_follows_the_stalled_switch() {
        let mut tracker = Tracker::new();
        // Alerts present at start-up are the baseline.
        assert!(
            tracker
                .observe_inbox("en", &[alert("a0")], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
        let list = [alert("a0"), alert("a1")];
        let toasts = tracker.observe_inbox("en", &list, &all_on(), Timestamp::UNIX_EPOCH);
        assert_eq!(toasts.len(), 1);
        assert_eq!(toasts[0].title, "HoneyPot — A task looks stuck");
        assert_eq!(
            toasts[0].body,
            "demo · Add login — Same error 4 times: test x failed"
        );
        assert!(
            tracker
                .observe_inbox("en", &list, &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
        // Switched off: no toast.
        let off = NotifyPrefs {
            stalled: false,
            ..all_on()
        };
        let more = [alert("a0"), alert("a1"), alert("a2")];
        assert!(
            tracker
                .observe_inbox("en", &more, &off, Timestamp::UNIX_EPOCH)
                .is_empty()
        );
    }

    #[test]
    fn an_item_that_becomes_overdue_gets_one_reminder() {
        let late = |overdue: bool| {
            let mut d = permission("r1");
            d.overdue = overdue;
            d
        };
        let mut tracker = Tracker::new();
        tracker.observe_inbox("en", &[late(false)], &all_on(), Timestamp::UNIX_EPOCH);
        let toasts = tracker.observe_inbox("en", &[late(true)], &all_on(), Timestamp::UNIX_EPOCH);
        assert_eq!(toasts.len(), 1);
        assert_eq!(
            toasts[0].title,
            "HoneyPot — A decision has been waiting for a long time"
        );
        assert!(toasts[0].body.contains("cargo test"));
        // Still overdue at the next polls: nothing more.
        assert!(
            tracker
                .observe_inbox("en", &[late(true)], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
        assert!(
            tracker
                .observe_inbox("en", &[late(true)], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
    }

    #[test]
    fn overdue_items_at_start_up_or_with_the_switch_off_stay_quiet() {
        let mut late = permission("r1");
        late.overdue = true;
        let mut tracker = Tracker::new();
        assert!(
            tracker
                .observe_inbox("en", &[late.clone()], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );
        assert!(
            tracker
                .observe_inbox("en", &[late.clone()], &all_on(), Timestamp::UNIX_EPOCH)
                .is_empty()
        );

        let off = NotifyPrefs {
            stalled: false,
            ..all_on()
        };
        let mut tracker = Tracker::new();
        tracker.observe_inbox("en", &[permission("r1")], &off, Timestamp::UNIX_EPOCH);
        assert!(
            tracker
                .observe_inbox("en", &[late], &off, Timestamp::UNIX_EPOCH)
                .is_empty()
        );
    }

    #[test]
    fn a_question_the_concierge_reads_is_notified_when_it_leaves_it_to_the_human() {
        let at = |s: i64| Timestamp::from_second(s).unwrap();
        let mut held = permission("r1");
        held.concierge_until = Some(at(100));
        let mut tracker = Tracker::new();
        let items = [held];
        // Held at start, then still held: nothing, and it is not part of the baseline.
        assert!(
            tracker
                .observe_inbox("en", &items, &all_on(), at(10))
                .is_empty()
        );
        assert!(
            tracker
                .observe_inbox("en", &items, &all_on(), at(50))
                .is_empty()
        );
        // The concierge did not answer in time: one toast, once.
        assert_eq!(
            tracker
                .observe_inbox("en", &items, &all_on(), at(100))
                .len(),
            1
        );
        assert!(
            tracker
                .observe_inbox("en", &items, &all_on(), at(101))
                .is_empty()
        );
        // Answered by the concierge in the meantime: never a toast.
        let mut tracker = Tracker::new();
        tracker.observe_inbox("en", &items, &all_on(), at(10));
        assert!(
            tracker
                .observe_inbox("en", &[], &all_on(), at(200))
                .is_empty()
        );
    }

    #[test]
    fn a_review_is_notified_again_when_the_agent_has_finished_working_on_it() {
        let ready = permission("r1");
        let mut held = ready.clone();
        held.agent_at_work = true;
        let mut tracker = Tracker::new();
        let mut toasts = |item: &Decision| {
            let items = std::slice::from_ref(item);
            let now = Timestamp::UNIX_EPOCH;
            tracker.observe_inbox("en", items, &all_on(), now).len()
        };
        let counts = [&ready, &held, &held, &ready, &ready].map(&mut toasts);
        assert_eq!(counts, [0, 0, 0, 1, 0]);
    }

    struct Recorder(Arc<Mutex<Vec<Toast>>>);

    impl Notifier for Recorder {
        fn show(&self, toast: &Toast) -> Result<(), String> {
            self.0.lock().unwrap().push(toast.clone());
            Ok(())
        }
    }

    /// The whole loop against the mock client: nothing at start-up, so no toast is shown.
    #[test]
    fn poll_once_stays_quiet_on_the_first_read() {
        let client = honeypot_client::mock::MockClient::new();
        let shown = Arc::new(Mutex::new(Vec::new()));
        let notifier = Recorder(shown.clone());
        let mut tracker = Tracker::new();
        let prefs = read_prefs(&client);
        poll_once(&client, &mut tracker, &prefs, &notifier);
        poll_once(&client, &mut tracker, &prefs, &notifier);
        assert!(shown.lock().unwrap().is_empty());
    }
}
