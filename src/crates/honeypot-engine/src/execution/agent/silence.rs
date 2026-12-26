//! An agent that works without saying where it is: HoneyPot asks during the work, not at the end.
//! The rules said once at the start are not enough, agents forget them.

use std::time::Duration;

use honeypot_core::projection::tells_progress;
use tokio::time::Instant;

use crate::execution::ctx::Due;

/// Actions without news before the first reminder.
const ACTIONS: u32 = 15;
/// Time without news before the first reminder…
const QUIET: Duration = Duration::from_secs(5 * 60);
/// …when it did at least that much: a single long command is no silence.
const FEW_ACTIONS: u32 = 4;
/// Each reminder without an answer makes the next one wait twice as long, this many times.
const MAX_DOUBLINGS: u32 = 3;

/// Tools that wait for somebody else: that time is not the silence of the agent.
const WAITS: [&str; 3] = ["ask_human", "wait_agent", "request_permission"];

/// What an agent did since it last said where it is.
#[derive(Debug)]
pub(super) struct Silence {
    actions: u32,
    since: Instant,
    /// Its last news, or the last reminder.
    sign: Instant,
    /// Reminders since the last news.
    asked: u32,
    /// The call that waits for somebody.
    waiting: Option<String>,
}

impl Silence {
    pub fn new(now: Instant) -> Self {
        Self {
            actions: 0,
            since: now,
            sign: now,
            asked: 0,
            waiting: None,
        }
    }

    /// The agent said where it is.
    pub fn broken(&mut self, now: Instant) {
        *self = Self::new(now);
    }

    pub fn called(&mut self, tool: &str, call: &str, now: Instant) {
        if tells_progress(tool) {
            return self.broken(now);
        }
        self.actions += 1;
        if WAITS.iter().any(|wait| tool.ends_with(wait)) {
            self.waiting = Some(call.to_owned());
        }
    }

    /// A call of it waits for somebody else.
    pub fn is_waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// A call has its result: the agent reads what it is sent now before it goes on.
    pub fn answered(&mut self, call: &str, now: Instant) -> Option<Due> {
        if self.waiting.take_if(|waiting| waiting == call).is_some() {
            self.since = now;
        }
        let patience = 1 << self.asked.min(MAX_DOUBLINGS);
        let quiet = now.duration_since(self.since);
        let due = self.actions >= ACTIONS * patience
            || (self.actions >= FEW_ACTIONS * patience && quiet >= QUIET * patience);
        due.then_some(Due {
            actions: self.actions,
            minutes: quiet.as_secs() / 60,
        })
    }

    /// It was reminded: the next time counts from here.
    pub fn asked(&mut self, now: Instant) {
        self.asked += 1;
        self.actions = 0;
        self.since = now;
        self.sign = now;
    }

    /// When it last gave news, or was reminded.
    pub fn last_sign(&self) -> Instant {
        self.sign
    }

    /// Its calls since then.
    pub fn actions(&self) -> u32 {
        self.actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn work(silence: &mut Silence, actions: u32, now: Instant) -> Option<Due> {
        let mut due = None;
        for _ in 0..actions {
            silence.called("Read", "r", now);
            due = silence.answered("r", now);
        }
        due
    }

    #[test]
    fn many_actions_without_news_are_a_silence_and_news_end_it() {
        let now = Instant::now();
        let mut silence = Silence::new(now);
        assert_eq!(work(&mut silence, ACTIONS - 1, now), None);
        silence.called("mcp__honeypot__update_item", "u", now);
        assert_eq!(silence.answered("u", now), None);
        assert_eq!(work(&mut silence, ACTIONS - 1, now), None);
        assert_eq!(work(&mut silence, 1, now).unwrap().actions, ACTIONS);
    }

    #[test]
    fn a_few_actions_over_a_long_time_are_one_too() {
        let start = Instant::now();
        let mut silence = Silence::new(start);
        let later = start + QUIET;
        assert_eq!(work(&mut silence, FEW_ACTIONS - 1, later), None);
        assert_eq!(work(&mut silence, 1, later).unwrap().minutes, 5);
    }

    #[test]
    fn an_unanswered_reminder_waits_longer_each_time() {
        let now = Instant::now();
        let mut silence = Silence::new(now);
        silence.asked(now);
        assert_eq!(work(&mut silence, ACTIONS * 2 - 1, now), None);
        assert!(work(&mut silence, 1, now).is_some());
        silence.broken(now);
        assert!(work(&mut silence, ACTIONS, now).is_some(), "as at first");
    }

    #[test]
    fn waiting_for_somebody_is_no_silence() {
        let start = Instant::now();
        let mut silence = Silence::new(start);
        work(&mut silence, FEW_ACTIONS, start);
        silence.called("mcp__honeypot__ask_human", "q", start);
        let later = start + QUIET * 4;
        assert_eq!(silence.answered("q", later), None);
    }
}
