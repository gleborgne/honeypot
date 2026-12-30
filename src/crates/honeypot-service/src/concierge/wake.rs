//! Wake-ups of the digest: refusals, prompt, run and daily schedule.

use crate::core::{Core, lock};
use honeypot_config::resolve::ResolvedAgent;
use honeypot_core::concierge::{
    ConciergeEvent, ScheduleState, SkipReason, WakeFailure, WakeTrigger, covers_since, digest_due,
    local_date, wakeups_on_day,
};
use honeypot_engine::{ConciergeOutcome, ConciergeRun, ConciergeWork};
use jiff::Timestamp;
use std::sync::Arc;
use std::time::Duration;

use super::automatic::worth_a_digest;
use super::journal::WakeSession;
use super::{CHECK_EVERY, LiveWake, agent_file, changed, enabled, published, resolved, usable};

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
pub(super) fn wake_prompt(
    trigger: WakeTrigger,
    now: Timestamp,
    since: Timestamp,
    locale: &str,
) -> String {
    let why = match trigger {
        WakeTrigger::Scheduled => "the daily digest time",
        WakeTrigger::Manual => "the user asked for a digest",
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
        let (harness, model) = (agent.harness, agent.model.clone());
        let run = ConciergeRun {
            wake: wake.clone(),
            agent,
            prompt: prompt.clone(),
            max_duration,
            max_wait: None,
            work: ConciergeWork::Digest,
        };
        let end = core.engine.run_concierge(run).await;
        let session = WakeSession {
            wake: &wake,
            task: None,
            harness,
            model,
        };
        core.concierge
            .session_ended(&session, end.session, core.now());
        let done = published(&core.concierge.events(), &wake);
        match (end.outcome, fallback) {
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
    // The human asked for nothing: one task alone needs no digest.
    let slot = time.on(local_date(core.now(), &runtime.tz), &runtime.tz);
    let since = covers_since(state.last_digest, core.now());
    if file.automatic && !worth_a_digest(core, since, slot) {
        return;
    }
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
