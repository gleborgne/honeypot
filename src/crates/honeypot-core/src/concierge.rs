//! The concierge (spec §17): its journal events and the pure rules of its schedule.
//!
//! The concierge journal (`<data>/concierge/events.jsonl`) has its own event type and
//! schema version. The schedule rules (is a digest due, when is the next one, how many
//! wake-ups today) are pure functions of their inputs, so they are tested without a clock.

use std::fmt;
use std::str::FromStr;

use jiff::civil::{Date, Time};
use jiff::tz::TimeZone;
use jiff::{Timestamp, ToSpan};
use serde::{Deserialize, Serialize};

use crate::event::{EventEnvelope, EventPayload};
use crate::{HarnessKind, TaskId};

/// Name of the concierge's agent definition (`agents/concierge.yaml` of the root folder).
pub const CONCIERGE_AGENT: &str = "concierge";

/// What woke the concierge up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeTrigger {
    /// The digest time of the day, the service running.
    Scheduled,
    /// The human asked for a digest.
    Manual,
    /// The first start of the service after the digest time, without a digest that day.
    CatchUp,
}

/// Why a wake-up did not happen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SkipReason {
    Disabled,
    Budget,
    Quota,
}

/// Why a wake-up failed. Its snake_case name is the API's `status_reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeFailure {
    /// Past `max_wake_minutes`: the session was killed.
    Timeout,
    /// The harness could not start, or ended with an error.
    HarnessError,
    /// The quota is exhausted and there is no fallback.
    Quota,
    /// The session ended without publishing a digest.
    NoDigest,
    /// The service stopped during the wake-up.
    Interrupted,
}

impl WakeFailure {
    pub fn code(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::HarnessError => "harness_error",
            Self::Quota => "quota",
            Self::NoDigest => "no_digest",
            Self::Interrupted => "interrupted",
        }
    }
}

/// What the concierge of a task was woken up for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WakeReason {
    /// The human wrote to the task.
    Message,
    /// An agent asked something.
    Question,
    /// An agent looked stuck.
    Stuck,
}

/// A small text the concierge writes from one message, without any tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmallJob {
    /// The note of a batch.
    Note,
    /// What happened since the last visit.
    Since,
    /// What changed between two versions of a document.
    Versions,
    /// A long text cut into points.
    Points,
    /// The text of a pull request.
    PullRequest,
}

impl SmallJob {
    /// As the journal writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Note => "note",
            Self::Since => "since",
            Self::Versions => "versions",
            Self::Points => "points",
            Self::PullRequest => "pull_request",
        }
    }
}

/// The tokens of one session, as its harness counts them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct WakeTokens {
    /// Everything it read, what came from a cache included.
    pub input: u64,
    pub output: u64,
    /// The part of `input` read from a cache. `None`: the harness does not say.
    #[serde(default)]
    pub cached: Option<u64>,
}

/// What several sessions used.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WakeSpending {
    pub sessions: u32,
    pub input: u64,
    pub output: u64,
    /// A part of `input`, for the sessions that say it.
    pub cached: u64,
    /// Sessions whose tokens nobody reported: the sums leave them out.
    pub unknown: u32,
}

impl WakeSpending {
    pub fn add(&mut self, tokens: Option<WakeTokens>) {
        self.sessions += 1;
        let Some(tokens) = tokens else {
            self.unknown += 1;
            return;
        };
        self.input += tokens.input;
        self.output += tokens.output;
        self.cached += tokens.cached.unwrap_or(0);
    }
}

/// Concierge journal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum ConciergeEvent {
    /// A wake-up started: one short agent session.
    WakeStarted {
        wake: String,
        trigger: WakeTrigger,
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
    },
    /// The digest of a wake-up was published (`post_note`).
    DigestPublished {
        wake: String,
        text: String,
        covers_since: Timestamp,
        published_at: Timestamp,
        /// The harness and model that wrote it (the fallback's after a quota switch).
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
    },
    /// A wake-up ended without a digest.
    WakeFailed { wake: String, reason: WakeFailure },
    /// A wake-up was due or asked for but did not start.
    WakeSkipped {
        trigger: WakeTrigger,
        reason: SkipReason,
    },
    /// The concierge of a task woke up. What it did is in the journals of the task; this line
    /// only counts for the daily budget of these wake-ups.
    TaskWake {
        wake: String,
        task: TaskId,
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
        /// Empty: written before they were kept.
        #[serde(default)]
        reasons: Vec<WakeReason>,
        /// Size of the message HoneyPot woke it up with, in characters.
        #[serde(default)]
        prompt_chars: Option<u64>,
    },
    /// A small job started. It counts in the same daily budget as [`Self::TaskWake`].
    SmallJob {
        wake: String,
        job: SmallJob,
        /// `None`: it is about several tasks.
        #[serde(default)]
        task: Option<TaskId>,
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
        /// Size of its message, in characters.
        #[serde(default)]
        prompt_chars: Option<u64>,
    },
    /// A session of a wake-up ended, whatever its outcome. A wake-up that went on with the
    /// fallback has two.
    WakeUsage {
        wake: String,
        /// `None`: the daily digest.
        #[serde(default)]
        task: Option<TaskId>,
        harness: HarnessKind,
        #[serde(default)]
        model: Option<String>,
        /// `None`: unknown, which is not zero.
        #[serde(default)]
        tokens: Option<WakeTokens>,
    },
}

impl EventPayload for ConciergeEvent {
    const SCHEMA_VERSION: u32 = 1;
}

/// The local time of the daily digest, `HH:MM` (24 h).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DigestTime(Time);

impl DigestTime {
    pub fn new(hour: i8, minute: i8) -> Option<Self> {
        Time::new(hour, minute, 0, 0).ok().map(Self)
    }

    pub fn time(self) -> Time {
        self.0
    }

    /// The digest time on `date`, in `tz`. A time skipped by a DST change moves forward
    /// (jiff's "compatible" rule); a repeated one takes its first occurrence.
    pub fn on(self, date: Date, tz: &TimeZone) -> Timestamp {
        date.to_datetime(self.0)
            .to_zoned_datetime(tz.clone())
            .map(|z| z.timestamp())
            // Out of range dates only: fall back to midnight UTC of that day.
            .unwrap_or_else(|_| Timestamp::UNIX_EPOCH)
    }
}

impl FromStr for DigestTime {
    type Err = ();

    /// Exactly `HH:MM`.
    fn from_str(s: &str) -> Result<Self, ()> {
        let (h, m) = s.split_once(':').ok_or(())?;
        if h.len() != 2 || m.len() != 2 {
            return Err(());
        }
        let hour: i8 = h.parse().map_err(|_| ())?;
        let minute: i8 = m.parse().map_err(|_| ())?;
        if !(0..24).contains(&hour) || !(0..60).contains(&minute) {
            return Err(());
        }
        Self::new(hour, minute).ok_or(())
    }
}

impl fmt::Display for DigestTime {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:02}:{:02}", self.0.hour(), self.0.minute())
    }
}

/// The local date of `ts` in `tz`.
pub fn local_date(ts: Timestamp, tz: &TimeZone) -> Date {
    ts.to_zoned_datetime(tz.clone()).date()
}

/// What the schedule rules read from the concierge journal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ScheduleState {
    /// Publication time of the last digest.
    pub last_digest: Option<Timestamp>,
    /// Start of the last scheduled or catch-up attempt that counts (a wake-up that started,
    /// or one skipped for the budget). Quota failures and skips do not count: the digest is
    /// tried again when the quota is back.
    pub last_attempt: Option<Timestamp>,
}

impl ScheduleState {
    /// Reads the journal.
    pub fn from_events(events: &[EventEnvelope<ConciergeEvent>]) -> Self {
        let mut state = Self::default();
        // Start time of each automatic wake-up, to forget it when it fails on the quota.
        let mut automatic: Vec<(&str, Timestamp)> = Vec::new();
        for envelope in events {
            match &envelope.event {
                ConciergeEvent::WakeStarted { wake, trigger, .. }
                    if *trigger != WakeTrigger::Manual =>
                {
                    automatic.push((wake, envelope.ts));
                    state.last_attempt = Some(envelope.ts);
                }
                ConciergeEvent::DigestPublished { published_at, .. } => {
                    state.last_digest = Some(*published_at);
                }
                ConciergeEvent::WakeFailed {
                    wake,
                    reason: WakeFailure::Quota,
                } => {
                    if let Some((_, started)) = automatic.iter().find(|(w, _)| w == wake)
                        && state.last_attempt == Some(*started)
                    {
                        state.last_attempt = None;
                    }
                }
                ConciergeEvent::WakeSkipped {
                    trigger,
                    reason: SkipReason::Budget,
                } if *trigger != WakeTrigger::Manual => state.last_attempt = Some(envelope.ts),
                _ => {}
            }
        }
        state
    }
}

/// Is a digest due at `now`? `started_at` is when the service started: a digest time
/// passed before it is a catch-up. One digest per local day: none is due once a digest was
/// published that day, or once an attempt was made since that day's digest time.
pub fn digest_due(
    now: Timestamp,
    tz: &TimeZone,
    time: DigestTime,
    started_at: Timestamp,
    state: ScheduleState,
) -> Option<WakeTrigger> {
    let today = local_date(now, tz);
    let slot = time.on(today, tz);
    if now < slot {
        return None;
    }
    if state
        .last_digest
        .is_some_and(|d| local_date(d, tz) == today)
    {
        return None;
    }
    if state.last_attempt.is_some_and(|a| a >= slot) {
        return None;
    }
    Some(if started_at <= slot {
        WakeTrigger::Scheduled
    } else {
        WakeTrigger::CatchUp
    })
}

/// When the next scheduled digest runs: today's digest time while today's is still to do
/// (possibly already past: it runs at once), else tomorrow's.
pub fn next_digest_at(
    now: Timestamp,
    tz: &TimeZone,
    time: DigestTime,
    state: ScheduleState,
) -> Timestamp {
    let today = local_date(now, tz);
    let slot = time.on(today, tz);
    let done_today = state
        .last_digest
        .is_some_and(|d| local_date(d, tz) == today)
        || state.last_attempt.is_some_and(|a| a >= slot);
    if done_today {
        let tomorrow = today.checked_add(1.day()).unwrap_or(today);
        time.on(tomorrow, tz)
    } else {
        slot
    }
}

/// Whether at least two tasks worked since `since`: the human sees a single one without a digest.
/// Each task gives its runs, as (start, last sign). A run started after `slot`, the digest time,
/// belongs to the next digest.
pub fn several_tasks_moved(
    tasks: impl IntoIterator<Item = Vec<(Timestamp, Timestamp)>>,
    since: Timestamp,
    slot: Timestamp,
) -> bool {
    let moved = |runs: &Vec<(Timestamp, Timestamp)>| {
        let mut runs = runs.iter();
        runs.any(|(start, last)| *start < slot && *last >= since)
    };
    tasks.into_iter().filter(moved).take(2).count() == 2
}

/// Digest wake-ups started on the local day of `now` (every trigger): their daily budget.
pub fn wakeups_on_day(
    events: &[EventEnvelope<ConciergeEvent>],
    now: Timestamp,
    tz: &TimeZone,
) -> u32 {
    let today = local_date(now, tz);
    let count = events
        .iter()
        .filter(|e| matches!(e.event, ConciergeEvent::WakeStarted { .. }))
        .filter(|e| local_date(e.ts, tz) == today)
        .count();
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// What the digest covers: since the previous digest, else the last 24 hours.
pub fn covers_since(last_digest: Option<Timestamp>, now: Timestamp) -> Timestamp {
    last_digest.unwrap_or_else(|| now.checked_sub(24.hours()).unwrap_or(now))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn paris() -> TimeZone {
        TimeZone::get("Europe/Paris").unwrap()
    }

    #[test]
    fn a_digest_is_worth_it_when_several_tasks_moved() {
        let [since, before, slot, after] =
            ["08:00", "20:00", "23:00", "23:30"].map(|t| at(&format!("2026-06-01T{t}")));
        let old = at("2026-05-30T10:00");
        let moved =
            |tasks: Vec<Vec<(Timestamp, Timestamp)>>| several_tasks_moved(tasks, since, slot);
        assert!(!moved(vec![]));
        // Two runs of one task are one task.
        assert!(!moved(vec![vec![(old, before), (before, before)]]));
        assert!(moved(vec![vec![(old, before)], vec![(before, after)]]));
        // Nothing new, or only after the digest time.
        assert!(!moved(vec![vec![(old, before)], vec![(old, old)]]));
        assert!(!moved(vec![vec![(old, before)], vec![(after, after)]]));
    }

    /// A local time in Paris.
    fn at(s: &str) -> Timestamp {
        let dt: jiff::civil::DateTime = s.parse().unwrap();
        dt.to_zoned_datetime(paris()).unwrap().timestamp()
    }

    fn nine() -> DigestTime {
        "09:00".parse().unwrap()
    }

    fn envelope(seq: u64, ts: Timestamp, event: ConciergeEvent) -> EventEnvelope<ConciergeEvent> {
        EventEnvelope {
            v: 1,
            seq,
            ts,
            event,
        }
    }

    fn started(wake: &str, trigger: WakeTrigger) -> ConciergeEvent {
        ConciergeEvent::WakeStarted {
            wake: wake.into(),
            trigger,
            harness: HarnessKind::Fake,
            model: None,
        }
    }

    #[test]
    fn digest_time_parses_hh_mm_only() {
        assert_eq!(nine().to_string(), "09:00");
        assert_eq!("23:59".parse::<DigestTime>().unwrap().to_string(), "23:59");
        for bad in ["9:00", "24:00", "12:60", "12-00", "", "ab:cd", "12:000"] {
            assert!(bad.parse::<DigestTime>().is_err(), "{bad}");
        }
    }

    #[test]
    fn nothing_is_due_before_the_time() {
        let started = at("2026-03-10T07:00");
        let due = digest_due(
            at("2026-03-10T08:59"),
            &paris(),
            nine(),
            started,
            ScheduleState::default(),
        );
        assert_eq!(due, None);
    }

    #[test]
    fn running_service_gets_a_scheduled_digest_once() {
        let started = at("2026-03-10T07:00");
        let now = at("2026-03-10T09:00:30");
        let state = ScheduleState::default();
        assert_eq!(
            digest_due(now, &paris(), nine(), started, state),
            Some(WakeTrigger::Scheduled)
        );
        // Once an attempt started, not again that day (even if it failed).
        let state = ScheduleState {
            last_attempt: Some(at("2026-03-10T09:00:31")),
            ..state
        };
        assert_eq!(
            digest_due(at("2026-03-10T15:00"), &paris(), nine(), started, state),
            None
        );
        // Due again the next day.
        assert_eq!(
            digest_due(at("2026-03-11T09:00"), &paris(), nine(), started, state),
            Some(WakeTrigger::Scheduled)
        );
    }

    #[test]
    fn a_start_after_the_time_catches_up_unless_a_digest_exists_today() {
        let started = at("2026-03-10T11:00");
        let now = at("2026-03-10T11:00:05");
        assert_eq!(
            digest_due(now, &paris(), nine(), started, ScheduleState::default()),
            Some(WakeTrigger::CatchUp)
        );
        // A manual digest at 8:00 already covers the day.
        let state = ScheduleState {
            last_digest: Some(at("2026-03-10T08:00")),
            last_attempt: None,
        };
        assert_eq!(digest_due(now, &paris(), nine(), started, state), None);
        // Yesterday's digest does not.
        let state = ScheduleState {
            last_digest: Some(at("2026-03-09T09:01")),
            last_attempt: Some(at("2026-03-09T09:00")),
        };
        assert_eq!(
            digest_due(now, &paris(), nine(), started, state),
            Some(WakeTrigger::CatchUp)
        );
    }

    #[test]
    fn dst_changes_keep_one_digest_per_local_day() {
        // Spring forward in Paris: 2026-03-29, 02:00 -> 03:00. A 02:30 digest runs at 03:30.
        let time: DigestTime = "02:30".parse().unwrap();
        let slot = time.on("2026-03-29".parse().unwrap(), &paris());
        assert_eq!(slot, at("2026-03-29T03:30"));
        let started = at("2026-03-28T12:00");
        assert_eq!(
            digest_due(
                at("2026-03-29T03:29"),
                &paris(),
                time,
                started,
                ScheduleState::default()
            ),
            None
        );
        assert_eq!(
            digest_due(
                at("2026-03-29T03:30"),
                &paris(),
                time,
                started,
                ScheduleState::default()
            ),
            Some(WakeTrigger::Scheduled)
        );
        // Fall back: 2026-10-25, 03:00 -> 02:00. 02:30 happens twice: one digest only.
        let first = time.on("2026-10-25".parse().unwrap(), &paris());
        let state = ScheduleState {
            last_digest: Some(first),
            last_attempt: Some(first),
        };
        let second_pass = first.checked_add(1.hour()).unwrap();
        assert_eq!(
            digest_due(second_pass, &paris(), time, started, state),
            None
        );
        // The day is 25 hours long; the next digest is the next local day.
        assert_eq!(
            next_digest_at(second_pass, &paris(), time, state),
            time.on("2026-10-26".parse().unwrap(), &paris())
        );
    }

    #[test]
    fn next_digest_is_today_until_done_then_tomorrow() {
        let state = ScheduleState::default();
        assert_eq!(
            next_digest_at(at("2026-03-10T07:00"), &paris(), nine(), state),
            at("2026-03-10T09:00")
        );
        let state = ScheduleState {
            last_digest: Some(at("2026-03-10T09:01")),
            last_attempt: Some(at("2026-03-10T09:00")),
        };
        assert_eq!(
            next_digest_at(at("2026-03-10T10:00"), &paris(), nine(), state),
            at("2026-03-11T09:00")
        );
    }

    #[test]
    fn schedule_state_reads_the_journal() {
        let events = vec![
            envelope(
                1,
                at("2026-03-10T09:00"),
                started("w1", WakeTrigger::Scheduled),
            ),
            envelope(
                2,
                at("2026-03-10T09:01"),
                ConciergeEvent::WakeFailed {
                    wake: "w1".into(),
                    reason: WakeFailure::Quota,
                },
            ),
        ];
        // A quota failure does not count: the digest is tried again.
        assert_eq!(ScheduleState::from_events(&events).last_attempt, None);

        let mut events = events;
        events.push(envelope(
            3,
            at("2026-03-10T10:00"),
            started("w2", WakeTrigger::Manual),
        ));
        events.push(envelope(
            4,
            at("2026-03-10T10:01"),
            ConciergeEvent::DigestPublished {
                wake: "w2".into(),
                text: "ok".into(),
                covers_since: at("2026-03-09T10:00"),
                published_at: at("2026-03-10T10:01"),
                harness: HarnessKind::Claude,
                model: None,
            },
        ));
        events.push(envelope(
            5,
            at("2026-03-10T11:00"),
            started("w3", WakeTrigger::CatchUp),
        ));
        events.push(envelope(
            6,
            at("2026-03-10T11:01"),
            ConciergeEvent::WakeFailed {
                wake: "w3".into(),
                reason: WakeFailure::Timeout,
            },
        ));
        let state = ScheduleState::from_events(&events);
        assert_eq!(state.last_digest, Some(at("2026-03-10T10:01")));
        assert_eq!(state.last_attempt, Some(at("2026-03-10T11:00")));
    }

    #[test]
    fn budget_counts_wakeups_of_the_local_day() {
        let events = vec![
            envelope(1, at("2026-03-09T23:59"), started("a", WakeTrigger::Manual)),
            envelope(2, at("2026-03-10T00:01"), started("b", WakeTrigger::Manual)),
            envelope(
                3,
                at("2026-03-10T00:02"),
                ConciergeEvent::WakeSkipped {
                    trigger: WakeTrigger::Manual,
                    reason: SkipReason::Budget,
                },
            ),
            envelope(
                4,
                at("2026-03-10T08:00"),
                started("c", WakeTrigger::Scheduled),
            ),
        ];
        assert_eq!(wakeups_on_day(&events, at("2026-03-10T12:00"), &paris()), 2);
        assert_eq!(wakeups_on_day(&events, at("2026-03-09T12:00"), &paris()), 1);
    }

    #[test]
    fn covers_since_defaults_to_a_day() {
        let now = at("2026-03-10T09:00");
        assert_eq!(covers_since(None, now), at("2026-03-09T09:00"));
        let last = at("2026-03-09T18:00");
        assert_eq!(covers_since(Some(last), now), last);
    }

    #[test]
    fn events_roundtrip() {
        let event = ConciergeEvent::WakeSkipped {
            trigger: WakeTrigger::CatchUp,
            reason: SkipReason::Quota,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"type": "wake_skipped", "trigger": "catch_up", "reason": "quota"})
        );
        assert_eq!(
            serde_json::from_value::<ConciergeEvent>(json).unwrap(),
            event
        );
    }
}
