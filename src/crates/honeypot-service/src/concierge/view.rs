//! What clients see of the concierge: `GET /concierge` and its frame.

use crate::core::{Core, Frame, lock};
use honeypot_core::HarnessKind;
use honeypot_core::concierge::{
    ConciergeEvent, ScheduleState, covers_since, next_digest_at, wakeups_on_day,
};
use jiff::Timestamp;
use serde::Serialize;
use serde_json::{Value, json};

use super::automatic::worth_a_digest;
use super::{AgentFile, Fingerprint, agent_file, enabled, resolved, usable};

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
        .and_then(|time| {
            let state = ScheduleState::from_events(&events);
            let next = next_digest_at(now, &runtime.tz, time, state);
            let since = covers_since(state.last_digest, now);
            (!file.automatic || worth_a_digest(core, since, next)).then_some(next)
        });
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
    let (digest, tasks) = core.concierge.spent_today(core.now());
    json!({
        "enabled": enabled(core, &file),
        "agent_exists": file.exists,
        "automatic": file.automatic,
        "agent_path": file.path,
        "agent": agent,
        "agent_error": agent_error,
        "status": st.status,
        "status_reason": st.reason,
        "wakeups_today": st.wakeups_today,
        "max_wakeups_per_day": core.concierge.settings().max_wakeups_per_day,
        "task_wakeups_today": core.concierge.task_wakeups_today(core.now()),
        "max_task_wakeups_per_day": core.concierge.settings().max_task_wakeups_per_day,
        "spent_today": { "digest": digest, "tasks": tasks },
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
