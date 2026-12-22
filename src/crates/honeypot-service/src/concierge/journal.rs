//! The runtime of the concierge: its journal, its live wake-up, its settings.

use crate::core::lock;
use honeypot_core::concierge::{ConciergeEvent, WakeFailure, local_date};
use honeypot_core::{EventEnvelope, HarnessKind};
use honeypot_store::{ConciergeSettings, DataLayout, EventLog, StoreError};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use std::sync::{Mutex, RwLock};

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
        let (of_tasks, mut events): (Vec<_>, Vec<_>) = events
            .into_iter()
            .partition(|e| matches!(e.event, ConciergeEvent::TaskWake { .. }));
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
            task_wakes: Mutex::new(of_tasks.iter().map(|e| e.ts).collect()),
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

    /// Journals a wake-up of the concierge of a task.
    pub fn append_task_wake(
        &self,
        event: ConciergeEvent,
        now: Timestamp,
    ) -> Result<(), StoreError> {
        lock(&self.journal).log.append_at(event, now)?;
        lock(&self.task_wakes).push(now);
        Ok(())
    }

    /// How many times the concierge of a task woke up today, all tasks together.
    pub fn task_wakeups_today(&self, now: Timestamp) -> u32 {
        let today = local_date(now, &self.tz);
        let mut wakes = lock(&self.task_wakes);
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

/// Wake-ups started and never ended (no digest, no failure).
pub(super) fn unfinished(events: &[EventEnvelope<ConciergeEvent>]) -> Vec<String> {
    let mut open: Vec<String> = Vec::new();
    for e in events {
        match &e.event {
            ConciergeEvent::WakeStarted { wake, .. } => open.push(wake.clone()),
            ConciergeEvent::DigestPublished { wake, .. }
            | ConciergeEvent::WakeFailed { wake, .. } => open.retain(|w| w != wake),
            ConciergeEvent::WakeSkipped { .. } | ConciergeEvent::TaskWake { .. } => {}
        }
    }
    open
}

pub(super) fn published(events: &[EventEnvelope<ConciergeEvent>], wake: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(&e.event, ConciergeEvent::DigestPublished { wake: w, .. } if w == wake))
}
