//! The runtime of the concierge: its journal, its live wake-up, its settings.

use crate::core::lock;
use honeypot_core::concierge::{ConciergeEvent, WakeFailure, WakeSpending, WakeTokens, local_date};
use honeypot_core::{EventEnvelope, HarnessKind, TaskId};
use honeypot_engine::SessionUse;
use honeypot_store::{ConciergeSettings, DataLayout, EventLog, StoreError};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::sync::{Mutex, RwLock};

/// Ids of the small jobs start with it.
pub const JOB_PREFIX: &str = "job-";

struct ConciergeJournal {
    log: EventLog<ConciergeEvent>,
    events: Vec<EventEnvelope<ConciergeEvent>>,
}

/// The wake-up in progress.
#[derive(Debug, Clone)]
pub(super) struct LiveWake {
    pub(super) wake: String,
    pub(super) covers_since: Timestamp,
    /// The agent running now (the fallback after a quota switch).
    pub(super) harness: HarnessKind,
    pub(super) model: Option<String>,
}

/// What one session used, for the sums of the day.
struct Spent {
    at: Timestamp,
    of_task: bool,
    tokens: Option<WakeTokens>,
}

/// One session of a wake-up, for the journal.
pub struct WakeSession<'a> {
    pub wake: &'a str,
    /// `None`: the daily digest.
    pub task: Option<&'a TaskId>,
    pub harness: HarnessKind,
    pub model: Option<String>,
}

/// What the `concierge_changed` frame tracks: a frame is sent when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Fingerprint {
    pub(super) status: &'static str,
    pub(super) reason: Option<&'static str>,
    pub(super) wakeups_today: u32,
    pub(super) last_digest: Option<u64>,
}

/// The concierge's state in the service.
pub struct ConciergeRuntime {
    journal: Mutex<ConciergeJournal>,
    /// When the concierge of a task woke up (`crate::task_concierge`). Kept apart: the rules
    /// of the digest read every other event again and again.
    task_wakes: Mutex<Vec<Timestamp>>,
    /// What the sessions of the last days used, digest and tasks.
    spent: Mutex<Vec<Spent>>,
    pub(super) live: Mutex<Option<LiveWake>>,
    pub(super) tz: TimeZone,
    pub(super) started_at: Timestamp,
    settings: RwLock<ConciergeSettings>,
    language: RwLock<Option<String>>,
    pub(super) wakeup: tokio::sync::Notify,
    pub(super) last_frame: Mutex<Option<Fingerprint>>,
}

impl ConciergeRuntime {
    /// Opens the journal. A wake-up the previous run left unfinished is marked failed
    /// (`interrupted`), and the leftover session folders are removed.
    pub fn open(layout: &DataLayout, now: Timestamp, tz: TimeZone) -> Result<Self, StoreError> {
        let (mut log, events) = EventLog::<ConciergeEvent>::open(layout.concierge_events())?;
        let mut task_wakes = Vec::new();
        let mut spent = Vec::new();
        let mut events = events;
        events.retain(|e| match &e.event {
            ConciergeEvent::TaskWake { .. } | ConciergeEvent::SmallJob { .. } => {
                task_wakes.push(e.ts);
                false
            }
            ConciergeEvent::WakeUsage {
                wake, task, tokens, ..
            } => {
                spent.push(Spent {
                    at: e.ts,
                    of_task: of_task(wake, task.as_ref()),
                    tokens: *tokens,
                });
                false
            }
            _ => true,
        });
        for wake in unfinished(&events) {
            events.push(log.append_at(
                ConciergeEvent::WakeFailed {
                    wake,
                    reason: WakeFailure::Interrupted,
                },
                now,
            )?);
        }
        let sessions = layout.concierge_sessions();
        if sessions.exists()
            && let Err(e) = std::fs::remove_dir_all(&sessions)
        {
            tracing::warn!(path = %sessions.display(), error = %e, "cannot remove old concierge sessions");
        }
        Ok(Self {
            journal: Mutex::new(ConciergeJournal { log, events }),
            task_wakes: Mutex::new(task_wakes),
            spent: Mutex::new(spent),
            live: Mutex::new(None),
            tz,
            started_at: now,
            settings: RwLock::new(ConciergeSettings::default()),
            language: RwLock::new(None),
            wakeup: tokio::sync::Notify::new(),
            last_frame: Mutex::new(None),
        })
    }

    pub fn settings(&self) -> ConciergeSettings {
        self.settings
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    /// New machine settings: they apply at once (the schedule is checked again).
    pub fn set_settings(&self, settings: ConciergeSettings, language: Option<String>) {
        *self
            .settings
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = settings;
        *self
            .language
            .write()
            .unwrap_or_else(|poisoned| poisoned.into_inner()) = language;
        self.wakeup.notify_one();
    }

    /// The language of the digest: the one of the settings, else the system's.
    pub fn language(&self) -> String {
        self.language
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .as_deref()
            .and_then(honeypot_i18n::normalize_locale)
            .unwrap_or_else(honeypot_i18n::detect_locale)
    }

    pub(super) fn events(&self) -> Vec<EventEnvelope<ConciergeEvent>> {
        lock(&self.journal).events.clone()
    }

    pub(super) fn append(
        &self,
        event: ConciergeEvent,
        now: Timestamp,
    ) -> Result<EventEnvelope<ConciergeEvent>, StoreError> {
        let mut journal = lock(&self.journal);
        let envelope = journal.log.append_at(event, now)?;
        journal.events.push(envelope.clone());
        Ok(envelope)
    }

    /// Takes one of the wake-ups that tasks may have today, all tasks together. Counted at once:
    /// two tasks at the same moment do not share the last one. `false`: none is left.
    pub fn reserve_task_wake(&self, now: Timestamp) -> bool {
        let max = self.settings().max_task_wakeups_per_day;
        let mut wakes = lock(&self.task_wakes);
        if self.count_today(&mut wakes, now) >= max {
            return false;
        }
        wakes.push(now);
        true
    }

    /// Gives back a wake-up taken at `at` that did not start.
    pub fn give_back_task_wake(&self, at: Timestamp) {
        let mut wakes = lock(&self.task_wakes);
        if let Some(ix) = wakes.iter().rposition(|t| *t == at) {
            wakes.remove(ix);
        }
    }

    /// Journals a wake-up of the concierge of a task, already reserved.
    pub fn append_task_wake(
        &self,
        event: ConciergeEvent,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        lock(&self.journal).log.append_at(event, now)?;
        Ok(())
    }

    /// Journals what a session used. Nothing when none ran.
    pub fn session_ended(&self, of: &WakeSession<'_>, used: Option<SessionUse>, now: Timestamp) {
        let Some(used) = used else {
            return;
        };
        let tokens = used.tokens.map(|t| WakeTokens {
            input: t.input_tokens,
            output: t.output_tokens,
            cached: t.cached_input_tokens,
        });
        let event = ConciergeEvent::WakeUsage {
            wake: of.wake.to_owned(),
            task: of.task.cloned(),
            harness: of.harness,
            model: of.model.clone(),
            tokens,
        };
        if let Err(e) = lock(&self.journal).log.append_at(event, now) {
            tracing::warn!(wake = of.wake, error = %e, "cannot journal what the concierge used");
        }
        lock(&self.spent).push(Spent {
            at: now,
            of_task: of_task(of.wake, of.task),
            tokens,
        });
    }

    /// What the sessions used today: those of the digest, those of the tasks.
    pub fn spent_today(&self, now: Timestamp) -> (WakeSpending, WakeSpending) {
        let today = local_date(now, &self.tz);
        let mut spent = lock(&self.spent);
        spent.retain(|s| local_date(s.at, &self.tz) >= today);
        let (mut digest, mut tasks) = (WakeSpending::default(), WakeSpending::default());
        for s in spent.iter() {
            let sum = if s.of_task { &mut tasks } else { &mut digest };
            sum.add(s.tokens);
        }
        (digest, tasks)
    }

    /// How many times the concierge of a task woke up today, all tasks together.
    pub fn task_wakeups_today(&self, now: Timestamp) -> u32 {
        self.count_today(&mut lock(&self.task_wakes), now)
    }

    fn count_today(&self, wakes: &mut Vec<Timestamp>, now: Timestamp) -> u32 {
        let today = local_date(now, &self.tz);
        wakes.retain(|at| local_date(*at, &self.tz) >= today);
        u32::try_from(wakes.len()).unwrap_or(u32::MAX)
    }

    pub(super) fn live(&self) -> Option<LiveWake> {
        lock(&self.live).clone()
    }

    /// Wakes the schedule loop (settings or agent file changed).
    pub fn poke(&self) {
        self.wakeup.notify_one();
    }
}

/// Whether a session counts with those of the tasks. A small job always does, even about
/// several tasks.
fn of_task(wake: &str, task: Option<&TaskId>) -> bool {
    task.is_some() || wake.starts_with(JOB_PREFIX)
}

/// Wake-ups started and never ended (no digest, no failure).
pub(super) fn unfinished(events: &[EventEnvelope<ConciergeEvent>]) -> Vec<String> {
    let mut open: Vec<String> = Vec::new();
    for e in events {
        match &e.event {
            ConciergeEvent::WakeStarted { wake, .. } => open.push(wake.clone()),
            ConciergeEvent::DigestPublished { wake, .. }
            | ConciergeEvent::WakeFailed { wake, .. } => open.retain(|w| w != wake),
            ConciergeEvent::WakeSkipped { .. }
            | ConciergeEvent::TaskWake { .. }
            | ConciergeEvent::SmallJob { .. }
            | ConciergeEvent::WakeUsage { .. } => {}
        }
    }
    open
}

pub(super) fn published(events: &[EventEnvelope<ConciergeEvent>], wake: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(&e.event, ConciergeEvent::DigestPublished { wake: w, .. } if w == wake))
}
