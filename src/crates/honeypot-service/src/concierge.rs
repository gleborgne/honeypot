//! The concierge (spec §17): the daily digest, in mode `inform`.
//!
//! - Its journal is `<data>/concierge/events.jsonl` ([`ConciergeEvent`]), its notebook
//!   `<data>/concierge/notebook.md`. Nothing is written to the root folder but its agent file.
//! - It is on when `agents/concierge.yaml` exists and validates, and the machine settings
//!   (`concierge.enabled`) allow it.
//! - A wake-up is one short agent session ([`honeypot_engine::Engine::run_concierge`]): it reads
//!   compact cards about the tasks through its MCP tools ([`Host`]) and publishes the digest
//!   with `post_note`. One wake-up at a time, within a daily budget.
//! - The digest is due once per local day at `digest_time`; a start after that time without a
//!   digest that day catches up ([`honeypot_core::concierge::digest_due`]).
//!
//! Clients follow it through `GET /concierge` and the `concierge_changed` frame.

use std::path::{Component, Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock, Weak};
use std::time::Duration;

use async_trait::async_trait;
use honeypot_config::model::AgentDef;
use honeypot_config::resolve::ResolvedAgent;
use honeypot_config::{Catalog, Severity};
use honeypot_core::concierge::{
    CONCIERGE_AGENT, ConciergeEvent, ScheduleState, SkipReason, WakeFailure, WakeTrigger,
    covers_since, digest_due, local_date, next_digest_at, wakeups_on_day,
};
use honeypot_core::projection::{ExecutionState, PendingKind, TaskRecord};
use honeypot_core::stall::{is_overdue, stall_alerts};
use honeypot_core::{
    EventEnvelope, ExecutionId, ExecutionStatus, HarnessKind, ProjectId, StateFamily, TaskId,
    ToolSelection,
};
use honeypot_engine::{ConciergeHost, ConciergeOutcome, ConciergeRun, ConciergeToolError};
use honeypot_store::{ConciergeSettings, DataLayout, EventLog, StoreError};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::Serialize;
use serde_json::{Value, json};

use crate::core::{Core, Frame, lock};
use crate::task_concierge;

/// Largest notebook the concierge may write.
pub const NOTEBOOK_MAX_BYTES: usize = 8 * 1024;
/// Largest digest.
pub const DIGEST_MAX_BYTES: usize = 4 * 1024;
/// Largest part of an artifact `read_artifact` returns.
const ARTIFACT_MAX_BYTES: usize = 8 * 1024;
/// Journal events `read_log_excerpt` returns by default, and at most.
const LOG_DEFAULT_EVENTS: u32 = 20;
const LOG_MAX_EVENTS: u32 = 50;
/// Longest text of one card field (notes, errors, prompts, log lines).
const EXCERPT_CHARS: usize = 300;
/// Most tasks in an overview, and most finished executions.
const OVERVIEW_MAX_TASKS: usize = 40;
const OVERVIEW_MAX_FINISHED: usize = 30;
/// Most executions in the card of one task, those its agents started included.
const EXECUTIONS_IN_DIGEST: usize = 15;
/// How often the schedule is checked (and the status, for the `concierge_changed` frame).
const CHECK_EVERY: Duration = Duration::from_secs(30);

// ---------------------------------------------------------------------------
// Runtime
// ---------------------------------------------------------------------------

struct ConciergeJournal {
    log: EventLog<ConciergeEvent>,
    events: Vec<EventEnvelope<ConciergeEvent>>,
}

/// The wake-up in progress.
#[derive(Debug, Clone)]
struct LiveWake {
    wake: String,
    covers_since: Timestamp,
    /// The agent running now (the fallback after a quota switch).
    harness: HarnessKind,
    model: Option<String>,
}

/// What the `concierge_changed` frame tracks: a frame is sent when it changes.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Fingerprint {
    status: &'static str,
    reason: Option<&'static str>,
    wakeups_today: u32,
    last_digest: Option<u64>,
}

/// The concierge's state in the service.
pub struct ConciergeRuntime {
    journal: Mutex<ConciergeJournal>,
    /// When the concierge of a task woke up (`crate::task_concierge`). Kept apart: the rules
    /// of the digest read every other event again and again.
    task_wakes: Mutex<Vec<Timestamp>>,
    live: Mutex<Option<LiveWake>>,
    tz: TimeZone,
    started_at: Timestamp,
    settings: RwLock<ConciergeSettings>,
    language: RwLock<Option<String>>,
    wakeup: tokio::sync::Notify,
    last_frame: Mutex<Option<Fingerprint>>,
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

    fn events(&self) -> Vec<EventEnvelope<ConciergeEvent>> {
        lock(&self.journal).events.clone()
    }

    fn append(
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

    fn live(&self) -> Option<LiveWake> {
        lock(&self.live).clone()
    }

    /// Wakes the schedule loop (settings or agent file changed).
    pub fn poke(&self) {
        self.wakeup.notify_one();
    }
}

/// Wake-ups started and never ended (no digest, no failure).
fn unfinished(events: &[EventEnvelope<ConciergeEvent>]) -> Vec<String> {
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

fn published(events: &[EventEnvelope<ConciergeEvent>], wake: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(&e.event, ConciergeEvent::DigestPublished { wake: w, .. } if w == wake))
}

// ---------------------------------------------------------------------------
// The agent file
// ---------------------------------------------------------------------------

/// What the root folder says about the concierge agent.
pub struct AgentFile {
    pub path: PathBuf,
    pub exists: bool,
    /// The definition, when it loaded.
    pub def: Option<AgentDef>,
    /// Its validation errors.
    pub errors: Vec<honeypot_config::Diagnostic>,
}

impl AgentFile {
    pub fn valid(&self) -> bool {
        self.def.is_some() && self.errors.is_empty()
    }
}

/// Where the concierge agent file is: the root-level agent named `concierge`, else
/// `agents/concierge.yaml`.
pub fn agent_file(core: &Core) -> AgentFile {
    let catalog = core.catalog();
    let (path, def) = match catalog.agents.get(CONCIERGE_AGENT) {
        Some(file) => (file.path.clone(), Some(file.value.clone())),
        None => (
            catalog
                .root
                .join("agents")
                .join(format!("{CONCIERGE_AGENT}.yaml")),
            None,
        ),
    };
    let errors: Vec<_> = catalog
        .diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error && d.path == path)
        .cloned()
        .collect();
    AgentFile {
        exists: path.is_file(),
        path,
        def,
        errors,
    }
}

/// The agent as its sessions run it: no built-in tool, no MCP server, no personal settings
/// (spec §17), whatever the file says.
fn concierge_agent(def: &AgentDef, fallback: Option<ResolvedAgent>) -> ResolvedAgent {
    ResolvedAgent {
        name: def.name.clone(),
        harness: def.harness,
        model: def.model.clone(),
        effort: def.effort,
        instructions: def.instructions.clone(),
        skills: Vec::new(),
        skill_dirs: Default::default(),
        tools: ToolSelection {
            allow: Some(Vec::new()),
            deny: None,
        },
        permissions: def.permissions.clone(),
        mcp_servers: Vec::new(),
        user_settings: false,
        fallback: fallback.map(Box::new),
    }
}

/// The resolved concierge and its fallback (a root-level agent, run the same way).
fn resolved(catalog: &Catalog, def: &AgentDef) -> ResolvedAgent {
    let fallback = def
        .fallback
        .as_deref()
        .and_then(|name| catalog.agents.get(name))
        .map(|f| concierge_agent(&f.value, None));
    concierge_agent(def, fallback)
}

/// Is the concierge on: a valid agent file and the settings allow it.
fn enabled(core: &Core, file: &AgentFile) -> bool {
    file.valid() && core.concierge.settings().enabled
}

/// The agent to run now: the concierge, or its fallback when the concierge's quota is
/// exhausted. `None` when both are out of quota.
fn usable(core: &Core, agent: ResolvedAgent) -> Option<ResolvedAgent> {
    if !core.engine.quota_paused(agent.harness) {
        return Some(agent);
    }
    agent
        .fallback
        .map(|f| *f)
        .filter(|f| !core.engine.quota_paused(f.harness))
}

/// The concierge or its fallback, whichever can run now.
pub(crate) fn agent_now(core: &Core) -> Option<ResolvedAgent> {
    let file = agent_file(core);
    let def = file.def.as_ref().filter(|_| enabled(core, &file))?;
    usable(core, resolved(&core.catalog(), def))
}

// ---------------------------------------------------------------------------
// Status
// ---------------------------------------------------------------------------

/// What `GET /concierge` shows of a digest.
#[derive(Debug, Clone, Serialize)]
pub struct DigestView {
    pub text: String,
    pub published_at: Timestamp,
    pub covers_since: Timestamp,
    pub harness: HarnessKind,
    pub model: Option<String>,
}

/// The status, its reason and what it is computed from.
struct Status {
    status: &'static str,
    reason: Option<&'static str>,
    wakeups_today: u32,
    last_digest: Option<(u64, DigestView)>,
    next_digest_at: Option<Timestamp>,
}

fn status(core: &Core, file: &AgentFile) -> Status {
    let runtime = &core.concierge;
    let settings = runtime.settings();
    let now = core.now();
    let events = runtime.events();
    let wakeups_today = wakeups_on_day(&events, now, &runtime.tz);
    let last_digest = events.iter().rev().find_map(|e| match &e.event {
        ConciergeEvent::DigestPublished {
            text,
            covers_since,
            published_at,
            harness,
            model,
            ..
        } => Some((
            e.seq,
            DigestView {
                text: text.clone(),
                published_at: *published_at,
                covers_since: *covers_since,
                harness: *harness,
                model: model.clone(),
            },
        )),
        _ => None,
    });
    let on = enabled(core, file);
    let next = on
        .then(|| settings.digest_time())
        .flatten()
        .map(|time| next_digest_at(now, &runtime.tz, time, ScheduleState::from_events(&events)));
    let (status, reason) = if !on {
        ("disabled", None)
    } else if runtime.live().is_some() {
        ("running", None)
    } else if wakeups_today >= settings.max_wakeups_per_day {
        ("budget_exhausted", None)
    } else if file
        .def
        .as_ref()
        .is_some_and(|def| usable(core, resolved(&core.catalog(), def)).is_none())
    {
        ("quota_paused", None)
    } else {
        let last_end = events.iter().rev().find_map(|e| match &e.event {
            ConciergeEvent::DigestPublished { .. } => Some(None),
            ConciergeEvent::WakeFailed { reason, .. } => Some(Some(*reason)),
            _ => None,
        });
        match last_end.flatten() {
            Some(reason) => ("failed", Some(reason.code())),
            None => ("idle", None),
        }
    };
    Status {
        status,
        reason,
        wakeups_today,
        last_digest,
        next_digest_at: next,
    }
}

/// `GET /concierge`.
pub fn view(core: &Core, locale: &str) -> Value {
    let file = agent_file(core);
    let st = status(core, &file);
    let agent = file.def.as_ref().map(|def| {
        json!({
            "harness": def.harness,
            "model": def.model,
            "effort": def.effort,
            "fallback": def.fallback,
        })
    });
    let agent_error = (file.exists && !file.valid()).then(|| {
        let messages: Vec<String> = file.errors.iter().map(|d| d.message_in(locale)).collect();
        messages.join("\n")
    });
    json!({
        "enabled": enabled(core, &file),
        "agent_exists": file.exists,
        "agent_path": file.path,
        "agent": agent,
        "agent_error": agent_error,
        "status": st.status,
        "status_reason": st.reason,
        "wakeups_today": st.wakeups_today,
        "max_wakeups_per_day": core.concierge.settings().max_wakeups_per_day,
        "task_wakeups_today": core.concierge.task_wakeups_today(core.now()),
        "max_task_wakeups_per_day": core.concierge.settings().max_task_wakeups_per_day,
        "next_digest_at": st.next_digest_at,
        "last_digest": st.last_digest.map(|(_, d)| d),
    })
}

/// Sends `concierge_changed` when the status, today's wake-ups or the last digest changed
/// since the last frame.
pub fn changed(core: &Core) {
    let st = status(core, &agent_file(core));
    let current = Fingerprint {
        status: st.status,
        reason: st.reason,
        wakeups_today: st.wakeups_today,
        last_digest: st.last_digest.map(|(seq, _)| seq),
    };
    let mut last = lock(&core.concierge.last_frame);
    if last.as_ref() != Some(&current) {
        *last = Some(current);
        drop(last);
        core.publish(Frame::ConciergeChanged);
    }
}

// ---------------------------------------------------------------------------
// Wake-ups
// ---------------------------------------------------------------------------

/// Why a wake-up did not start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WakeRefusal {
    Disabled,
    Busy,
    Budget,
    /// The quota of the concierge (and of its fallback) is exhausted.
    Quota,
}

/// Starts a wake-up in the background. An automatic one refused for the budget is
/// journaled (it is not tried again that day).
pub fn wake(core: &Arc<Core>, trigger: WakeTrigger) -> Result<String, WakeRefusal> {
    let runtime = &core.concierge;
    let file = agent_file(core);
    let Some(def) = file.def.as_ref().filter(|_| enabled(core, &file)) else {
        return Err(WakeRefusal::Disabled);
    };
    let settings = runtime.settings();
    let now = core.now();
    let mut live = lock(&runtime.live);
    if live.is_some() {
        return Err(WakeRefusal::Busy);
    }
    let events = runtime.events();
    if wakeups_on_day(&events, now, &runtime.tz) >= settings.max_wakeups_per_day {
        drop(live);
        if trigger != WakeTrigger::Manual {
            let skipped = ConciergeEvent::WakeSkipped {
                trigger,
                reason: SkipReason::Budget,
            };
            if let Err(e) = runtime.append(skipped, now) {
                tracing::warn!(error = %e, "cannot journal a skipped concierge wake-up");
            }
            changed(core);
        }
        return Err(WakeRefusal::Budget);
    }
    let Some(agent) = usable(core, resolved(&core.catalog(), def)) else {
        return Err(WakeRefusal::Quota);
    };
    let wake = uuid::Uuid::new_v4().to_string();
    let last_digest = ScheduleState::from_events(&events).last_digest;
    let since = covers_since(last_digest, now);
    let started = ConciergeEvent::WakeStarted {
        wake: wake.clone(),
        trigger,
        harness: agent.harness,
        model: agent.model.clone(),
    };
    if let Err(e) = runtime.append(started, now) {
        tracing::warn!(error = %e, "cannot journal a concierge wake-up");
        return Err(WakeRefusal::Busy);
    }
    *live = Some(LiveWake {
        wake: wake.clone(),
        covers_since: since,
        harness: agent.harness,
        model: agent.model.clone(),
    });
    drop(live);
    changed(core);

    let prompt = wake_prompt(trigger, now, since, &runtime.language());
    let max_duration = Duration::from_secs(u64::from(settings.max_wake_minutes) * 60);
    tokio::spawn(run_wake(
        Arc::clone(core),
        wake.clone(),
        agent,
        prompt,
        max_duration,
    ));
    Ok(wake)
}

pub(crate) fn language_name(locale: &str) -> &str {
    match locale {
        "fr" => "French",
        "en" => "English",
        other => other,
    }
}

/// The wake-up message (the instructions are the agent's system prompt).
fn wake_prompt(trigger: WakeTrigger, now: Timestamp, since: Timestamp, locale: &str) -> String {
    let why = match trigger {
        WakeTrigger::Scheduled => "the daily digest time",
        WakeTrigger::Manual => "the human asked for a digest",
        WakeTrigger::CatchUp => "the daily digest, late (HoneyPot was not running at its time)",
    };
    format!(
        "Wake-up: {why}.\nNow: {now}.\nThe digest covers what happened since {since}.\n\
         Write it in {} (locale `{locale}`).\n\
         Follow your instructions: `overview` first, your notebook, then publish the digest \
         with `post_note` (kind `digest`) and stop.\n",
        language_name(locale)
    )
}

/// Runs the session(s) of a wake-up and journals how it ended.
async fn run_wake(
    core: Arc<Core>,
    wake: String,
    mut agent: ResolvedAgent,
    prompt: String,
    max_duration: Duration,
) {
    let outcome = loop {
        let fallback = agent.fallback.take();
        if let Some(live) = lock(&core.concierge.live).as_mut() {
            live.harness = agent.harness;
            live.model = agent.model.clone();
        }
        let run = ConciergeRun {
            wake: wake.clone(),
            agent,
            prompt: prompt.clone(),
            max_duration,
            max_wait: None,
            task: None,
        };
        let outcome = core.engine.run_concierge(run).await;
        let done = published(&core.concierge.events(), &wake);
        match (outcome, fallback) {
            // Quota exhausted mid-way: the fallback takes over, if its quota is there.
            (ConciergeOutcome::Quota, Some(fb))
                if !done && !core.engine.quota_paused(fb.harness) =>
            {
                tracing::info!(%wake, harness = %fb.harness, "concierge quota exhausted: using its fallback");
                agent = *fb;
            }
            (outcome, _) => break outcome,
        }
    };
    let now = core.now();
    if !published(&core.concierge.events(), &wake) {
        let reason = match &outcome {
            ConciergeOutcome::Finished => WakeFailure::NoDigest,
            ConciergeOutcome::Timeout | ConciergeOutcome::Busy => WakeFailure::Timeout,
            ConciergeOutcome::Quota => WakeFailure::Quota,
            ConciergeOutcome::HarnessError(message) => {
                tracing::warn!(%wake, error = %message, "concierge wake-up failed");
                WakeFailure::HarnessError
            }
        };
        let failed = ConciergeEvent::WakeFailed {
            wake: wake.clone(),
            reason,
        };
        if let Err(e) = core.concierge.append(failed, now) {
            tracing::warn!(error = %e, "cannot journal a failed concierge wake-up");
        }
    }
    *lock(&core.concierge.live) = None;
    changed(&core);
}

/// Checks whether a scheduled or catch-up digest is due, and starts it.
fn check_due(core: &Arc<Core>) {
    let runtime = &core.concierge;
    let file = agent_file(core);
    let Some(def) = file.def.as_ref().filter(|_| enabled(core, &file)) else {
        return;
    };
    if runtime.live().is_some() {
        return;
    }
    let Some(time) = runtime.settings().digest_time() else {
        return;
    };
    let state = ScheduleState::from_events(&runtime.events());
    let Some(trigger) = digest_due(core.now(), &runtime.tz, time, runtime.started_at, state) else {
        return;
    };
    // Out of quota: nothing is journaled, the digest runs when the quota is back.
    if usable(core, resolved(&core.catalog(), def)).is_none() {
        return;
    }
    match wake(core, trigger) {
        Ok(wake) => tracing::info!(%wake, ?trigger, "concierge wake-up"),
        Err(refusal) => tracing::debug!(?refusal, ?trigger, "concierge wake-up not started"),
    }
}

/// The schedule loop: checks the digest time every [`CHECK_EVERY`] and when the settings or
/// the agent file change; sends `concierge_changed` when the status moves with time.
pub async fn run_schedule(core: Arc<Core>) {
    let mut stop = core.subscribe_shutdown();
    let mut tick = tokio::time::interval(CHECK_EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tokio::select! {
            _ = stop.changed() => break,
            _ = tick.tick() => {}
            () = core.concierge.wakeup.notified() => {}
        }
        check_due(&core);
        changed(&core);
    }
}

// ---------------------------------------------------------------------------
// Cards (what the concierge reads)
// ---------------------------------------------------------------------------

/// The first `max` characters of `text`, with `…` when cut.
pub(crate) fn excerpt(text: &str, max: usize) -> String {
    let text = text.trim();
    match text.char_indices().nth(max) {
        Some((ix, _)) => format!("{}…", &text[..ix]),
        None => text.to_owned(),
    }
}

/// The first `max` bytes of `text` (on a character boundary), and whether it was cut.
fn head_bytes(text: &str, max: usize) -> (&str, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

fn snake<T: Serialize>(value: &T) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default()
}

fn minutes_between(from: Timestamp, to: Timestamp) -> i64 {
    (to.as_second() - from.as_second()).max(0) / 60
}

fn family_rank(family: StateFamily) -> u8 {
    match family {
        StateFamily::YourTurn => 0,
        StateFamily::Problem => 1,
        StateFamily::Runs => 2,
        StateFamily::Waiting => 3,
        StateFamily::Done => 4,
    }
}

/// What stands for the project of a task that has none.
const NO_PROJECT: &str = "-";

fn project_key(record: &TaskRecord) -> &str {
    record.main_project().map_or(NO_PROJECT, |p| p.as_str())
}

/// The card of one task: where it stands, what waits, what is stuck.
fn task_card(core: &Core, task: &TaskId, now: Timestamp) -> Value {
    let board = core.board();
    let Some(record) = board.tasks.get(task) else {
        return Value::Null;
    };
    let project = project_key(record);
    let latest = record.latest_execution();
    let state = latest.and_then(|e| core.exec_state(e));
    let runs = latest.map_or_else(Vec::new, |e| record.runs_below(e));
    // The latest execution, then the live runs its agents started.
    let below = runs
        .iter()
        .filter_map(|run| Some((&run.execution, core.exec_state(&run.execution)?)));
    let active: Vec<(&ExecutionId, ExecutionState)> = latest
        .zip(state.clone())
        .into_iter()
        .chain(below.filter(|(_, st)| !st.is_finished()))
        .collect();
    let status = record.current_status(|e| core.exec_status(e));
    let family = if record.is_closed() {
        StateFamily::Done
    } else {
        StateFamily::of_execution(status)
    };
    let last_activity = active.iter().filter_map(|(_, st)| st.updated_at).max();
    let stall = core.stall_settings();
    let pending: Vec<Value> = active
        .iter()
        .flat_map(|(_, st)| st.pending.values())
        .map(|p| {
            let kind = match &p.kind {
                PendingKind::Human { kind, .. } => snake(kind),
                PendingKind::Permission { .. } => "permission".to_owned(),
            };
            json!({
                "kind": kind,
                "step": p.step,
                "waiting_minutes": minutes_between(p.requested_at, now),
                "overdue": stall.enabled && is_overdue(p.requested_at, now, stall.human_wait_hours),
            })
        })
        .collect();
    let mut alerts: Vec<Value> = Vec::new();
    if let Some(thresholds) = stall.thresholds() {
        for (id, st) in active.iter().filter(|(_, st)| !st.is_finished()) {
            for a in stall_alerts(id, st, now, &thresholds) {
                if board.alert_dismissed(id, &a.id) {
                    continue;
                }
                alerts.push(json!({
                    "rule": a.rule,
                    "step": a.step,
                    "agent": a.agent,
                    "since_minutes": minutes_between(a.since, now),
                    "details": a.details,
                }));
            }
        }
    }
    let (loop_turns, last_error) = state.as_ref().map_or((None, None), loop_and_error);
    json!({
        "project": project,
        "project_name": record.main_project().and_then(|p| core.project_name(p)),
        "task": task,
        "title": excerpt(&record.title, 120),
        "link": format!("task:{project}/{task}"),
        "family": family,
        "status": status,
        "execution": latest,
        "step": state.as_ref().map(crate::api::steps_brief),
        "progress": crate::api::task_progress(core, task, record),
        "documents": core.task(task).ok().map(|t| {
            let (count, items, _) = t.documents_summary();
            json!({ "count": count, "items": items })
        }),
        "minutes_since_activity": last_activity.map(|t| minutes_between(t, now)),
        "pending_decisions": pending,
        "stall_alerts": alerts,
        "loop_turns": loop_turns,
        "last_error": last_error,
        "summary_path": latest.and_then(|e| crate::api::summary_path(core, e)),
        "runs_of_agents": runs.len(),
    })
}

/// The turn of the loop running now, and the last error seen (repeated tool errors or the
/// reason of a failure).
fn loop_and_error(st: &ExecutionState) -> (Option<u32>, Option<String>) {
    let turns = st.step_runs.values().filter_map(|r| r.iteration).max();
    let error = st
        .step_runs
        .values()
        .flat_map(|r| r.errors.iter())
        .max_by_key(|e| e.first_seq)
        .map(|e| excerpt(&e.excerpt, EXCERPT_CHARS))
        .or_else(|| {
            (st.status() == ExecutionStatus::Failed)
                .then(|| {
                    st.status_reason
                        .as_deref()
                        .map(|r| excerpt(r, EXCERPT_CHARS))
                })
                .flatten()
        });
    (turns, error)
}

/// `overview`: the open tasks by urgency, what finished since `since`, the quotas.
fn overview(core: &Core, since: Timestamp) -> Value {
    let now = core.now();
    let mut open: Vec<(u8, usize, Timestamp, Value)> = Vec::new();
    let mut finished: Vec<(Timestamp, Value)> = Vec::new();
    let board = core.board();
    {
        for (task, record) in &board.tasks {
            let project = project_key(record);
            // The latest execution of the task, finished since the last digest.
            if let Some(exec) = record.latest_execution()
                && let Some(st) = core.exec_state(exec)
                && st.is_finished()
                && let Some(at) = st.updated_at.filter(|at| *at >= since)
            {
                finished.push((
                    at,
                    json!({
                        "project": project,
                        "task": task,
                        "title": excerpt(&record.title, 120),
                        "link": format!("task:{project}/{task}"),
                        "execution": exec,
                        "status": st.status(),
                        "minutes_ago": minutes_between(at, now),
                    }),
                ));
            }
            if record.is_closed() {
                continue;
            }
            let card = task_card(core, task, now);
            let family: StateFamily =
                serde_json::from_value(card["family"].clone()).unwrap_or(StateFamily::Waiting);
            if family == StateFamily::Done {
                continue;
            }
            let alerts = card["stall_alerts"].as_array().map_or(0, Vec::len)
                + card["pending_decisions"].as_array().map_or(0, Vec::len);
            open.push((
                family_rank(family),
                usize::MAX - alerts,
                record.updated_at,
                card,
            ));
        }
    }
    open.sort_by_key(|a| (a.0, a.1, a.2));
    finished.sort_by_key(|f| std::cmp::Reverse(f.0));
    let truncated = open.len() > OVERVIEW_MAX_TASKS || finished.len() > OVERVIEW_MAX_FINISHED;
    let quotas: Vec<Value> = core
        .engine
        .scheduler()
        .inspect(|s| s.quota_usage())
        .into_iter()
        .map(|u| {
            json!({
                "harness": u.quota.harness,
                "account": u.quota.account,
                "paused": u.paused,
                "running": u.running,
                "queued": u.queued,
            })
        })
        .collect();
    json!({
        "now": now,
        "since": since,
        "open_tasks": open.into_iter().take(OVERVIEW_MAX_TASKS).map(|o| o.3).collect::<Vec<_>>(),
        "finished_since": finished.into_iter().take(OVERVIEW_MAX_FINISHED).map(|f| f.1).collect::<Vec<_>>(),
        "quotas": quotas,
        "truncated": truncated,
    })
}

/// `task_digest`: the card of one task, with its description, its recent executions, its
/// artifacts and the runs its agents started.
fn task_digest(core: &Core, project: &str, task: &str) -> Result<Value, ConciergeToolError> {
    let task = TaskId::from(task);
    let board = if project == NO_PROJECT {
        core.board()
    } else {
        core.project_board(&ProjectId::from(project))
            .map_err(|_| ConciergeToolError::NotFound(format!("project {project}")))?
    };
    let record = board
        .tasks
        .get(&task)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("task {project}/{task}")))?;
    let now = core.now();
    let mut card = task_card(core, &task, now);
    let executions: Vec<Value> = record
        .executions
        .iter()
        .rev()
        .take(EXECUTIONS_IN_DIGEST)
        .map(|e| {
            let st = core.exec_state(&e.execution);
            json!({
                "execution": e.execution,
                "orchestration": e.orchestration,
                "status": st.as_ref().map(ExecutionState::status),
                "started_by": e.origin.as_ref().map(|o| json!({
                    "agent": o.agent,
                    "title": excerpt(&o.title, 120),
                })),
                "created_minutes_ago": minutes_between(e.created_at, now),
            })
        })
        .collect();
    let artifacts: Vec<String> = record
        .latest_execution()
        .and_then(|e| core.exec_state(e))
        .map(|st| {
            let mut names: Vec<String> = st.artifacts.iter().map(|a| a.name.clone()).collect();
            names.sort();
            names.dedup();
            names.truncate(30);
            names
        })
        .unwrap_or_default();
    if let Some(map) = card.as_object_mut() {
        map.insert(
            "description".into(),
            json!(excerpt(&record.description, 1000)),
        );
        map.insert(
            "success_criteria".into(),
            json!(
                record
                    .success_criteria
                    .iter()
                    .take(10)
                    .map(|c| excerpt(c, 200))
                    .collect::<Vec<_>>()
            ),
        );
        map.insert("executions".into(), json!(executions));
        map.insert("artifacts".into(), json!(artifacts));
    }
    Ok(card)
}

/// An execution the service knows.
fn exec_of(
    core: &Core,
    execution: &str,
) -> Result<(crate::core::ExecRef, ExecutionId), ConciergeToolError> {
    let id = ExecutionId::from(execution);
    let exec = core
        .exec_ref(&id)
        .ok_or_else(|| ConciergeToolError::NotFound(format!("execution {execution}")))?;
    Ok((exec, id))
}

/// A relative path with plain components only.
fn safe_relative(name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    (!name.is_empty() && path.components().all(|c| matches!(c, Component::Normal(_))))
        .then(|| path.to_path_buf())
}

fn read_artifact(core: &Core, execution: &str, name: &str) -> Result<Value, ConciergeToolError> {
    let (exec, id) = exec_of(core, execution)?;
    let relative = safe_relative(name)
        .ok_or_else(|| ConciergeToolError::Invalid(format!("bad artifact name {name}")))?;
    let path = exec.folder.run_artifacts(&id).join(relative);
    let bytes = std::fs::read(&path)
        .map_err(|_| ConciergeToolError::NotFound(format!("artifact {name} of {execution}")))?;
    let text = String::from_utf8_lossy(&bytes);
    let (head, truncated) = head_bytes(&text, ARTIFACT_MAX_BYTES);
    Ok(json!({
        "execution": execution,
        "name": name,
        "content": head,
        "truncated": truncated,
        "size": bytes.len(),
    }))
}

pub(crate) fn read_log_excerpt(
    core: &Core,
    execution: &str,
    last_n: Option<u32>,
) -> Result<Value, ConciergeToolError> {
    let (exec, id) = exec_of(core, execution)?;
    let n = last_n
        .unwrap_or(LOG_DEFAULT_EVENTS)
        .clamp(1, LOG_MAX_EVENTS) as usize;
    let path = exec.folder.run_events(&id);
    let text = std::fs::read_to_string(&path)
        .map_err(|_| ConciergeToolError::NotFound(format!("journal of {execution}")))?;
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    let start = lines.len().saturating_sub(n);
    let events: Vec<String> = lines[start..]
        .iter()
        .map(|line| {
            let value: Value = serde_json::from_str(line).unwrap_or(Value::Null);
            let event = &value["event"];
            let kind = event["type"].as_str().unwrap_or("?");
            let ts = value["ts"].as_str().unwrap_or("");
            let mut body = event.clone();
            if let Some(map) = body.as_object_mut() {
                map.remove("type");
            }
            excerpt(&format!("{ts} {kind} {body}"), EXCERPT_CHARS)
        })
        .collect();
    Ok(json!({
        "execution": execution,
        "events": events,
        "total": lines.len(),
    }))
}

fn notebook_read(core: &Core) -> Value {
    let text = std::fs::read_to_string(core.layout.concierge_notebook()).unwrap_or_default();
    json!({ "content": text })
}

pub(crate) fn write_notebook(path: &Path, content: &str) -> Result<Value, ConciergeToolError> {
    if content.len() > NOTEBOOK_MAX_BYTES {
        return Err(ConciergeToolError::Invalid(format!(
            "the notebook is limited to {NOTEBOOK_MAX_BYTES} bytes ({} given): keep it short",
            content.len()
        )));
    }
    let tmp = path.with_extension("md.tmp");
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&tmp, content)?;
        std::fs::rename(&tmp, path)
    };
    write().map_err(|e| ConciergeToolError::Failed(format!("cannot write the notebook: {e}")))?;
    Ok(json!({ "ok": true, "size": content.len() }))
}

fn post_note(core: &Core, wake: &str, kind: &str, text: &str) -> Result<Value, ConciergeToolError> {
    if kind != "digest" {
        return Err(ConciergeToolError::Invalid(format!(
            "unknown note kind {kind:?}: only \"digest\""
        )));
    }
    let text = text.trim();
    if text.is_empty() {
        return Err(ConciergeToolError::Invalid(
            "the digest is empty".to_owned(),
        ));
    }
    if text.len() > DIGEST_MAX_BYTES {
        return Err(ConciergeToolError::Invalid(format!(
            "the digest is limited to {DIGEST_MAX_BYTES} bytes ({} given): make it shorter",
            text.len()
        )));
    }
    let live = core
        .concierge
        .live()
        .filter(|l| l.wake == wake)
        .ok_or_else(|| ConciergeToolError::Invalid("this wake-up is over".to_owned()))?;
    let now = core.now();
    let event = ConciergeEvent::DigestPublished {
        wake: wake.to_owned(),
        text: text.to_owned(),
        covers_since: live.covers_since,
        published_at: now,
        harness: live.harness,
        model: live.model,
    };
    core.concierge
        .append(event, now)
        .map_err(|e| ConciergeToolError::Failed(e.to_string()))?;
    changed(core);
    Ok(json!({ "ok": true }))
}

// ---------------------------------------------------------------------------
// Tool host
// ---------------------------------------------------------------------------

struct Host {
    core: Weak<Core>,
}

/// Injects the concierge tools into the engine (at startup).
pub fn install(core: &Arc<Core>) {
    core.engine.set_concierge_host(Arc::new(Host {
        core: Arc::downgrade(core),
    }));
}

fn arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, ConciergeToolError> {
    args[name]
        .as_str()
        .ok_or_else(|| ConciergeToolError::Invalid(format!("{name} is required")))
}

#[async_trait]
impl ConciergeHost for Host {
    async fn tool(&self, wake: &str, name: &str, args: Value) -> Result<Value, ConciergeToolError> {
        let core = self
            .core
            .upgrade()
            .ok_or_else(|| ConciergeToolError::Failed("the service is stopping".to_owned()))?;
        let wake = wake.to_owned();
        let name = name.to_owned();
        tokio::task::spawn_blocking(move || {
            let core = core.as_ref();
            if task_concierge::is_wake(&wake) {
                return task_concierge::tool(core, &wake, &name, &args);
            }
            match name.as_str() {
                "overview" => {
                    let since = core
                        .concierge
                        .live()
                        .filter(|l| l.wake == wake)
                        .map_or_else(|| covers_since(None, core.now()), |l| l.covers_since);
                    Ok(overview(core, since))
                }
                "task_digest" => task_digest(core, arg(&args, "project")?, arg(&args, "task")?),
                "read_artifact" => {
                    read_artifact(core, arg(&args, "execution")?, arg(&args, "name")?)
                }
                "read_log_excerpt" => {
                    let last_n = args["last_n"]
                        .as_u64()
                        .map(|n| u32::try_from(n).unwrap_or(u32::MAX));
                    read_log_excerpt(core, arg(&args, "execution")?, last_n)
                }
                "notebook_read" => Ok(notebook_read(core)),
                "notebook_write" => {
                    write_notebook(&core.layout.concierge_notebook(), arg(&args, "content")?)
                }
                "post_note" => post_note(core, &wake, arg(&args, "kind")?, arg(&args, "text")?),
                other => Err(ConciergeToolError::NotFound(format!("tool {other}"))),
            }
        })
        .await
        .map_err(|e| ConciergeToolError::Failed(e.to_string()))?
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn excerpts_cut_on_characters() {
        assert_eq!(excerpt("  héllo  ", 10), "héllo");
        assert_eq!(excerpt("éééé", 2), "éé…");
        let (head, cut) = head_bytes("aéb", 2);
        assert_eq!((head, cut), ("a", true));
        assert_eq!(head_bytes("ab", 2), ("ab", false));
    }

    #[test]
    fn artifact_names_stay_inside_the_folder() {
        assert!(safe_relative("plan.md").is_some());
        assert!(safe_relative("sub/plan.md").is_some());
        assert!(safe_relative("../x").is_none());
        assert!(safe_relative("").is_none());
        assert!(safe_relative("/etc/passwd").is_none());
        assert!(safe_relative("a/./b").is_some_and(|p| p == Path::new("a/b")));
    }

    #[test]
    fn unfinished_wakes_are_found() {
        let env = |seq, event| EventEnvelope {
            v: 1,
            seq,
            ts: Timestamp::UNIX_EPOCH,
            event,
        };
        let started = |w: &str| ConciergeEvent::WakeStarted {
            wake: w.into(),
            trigger: WakeTrigger::Manual,
            harness: HarnessKind::Fake,
            model: None,
        };
        let events = vec![
            env(1, started("a")),
            env(
                2,
                ConciergeEvent::WakeFailed {
                    wake: "a".into(),
                    reason: WakeFailure::Timeout,
                },
            ),
            env(3, started("b")),
        ];
        assert_eq!(unfinished(&events), vec!["b".to_owned()]);
        assert!(!published(&events, "b"));
    }

    #[test]
    fn the_wake_prompt_names_the_language() {
        let p = wake_prompt(
            WakeTrigger::CatchUp,
            Timestamp::UNIX_EPOCH,
            Timestamp::UNIX_EPOCH,
            "fr",
        );
        assert!(p.contains("French"));
        assert!(p.contains("late"));
    }
}
