//! The pairing window: one code, two minutes, one use, five wrong tries in all.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};

use honeypot_core::mobile::{MobileChannel, MobilePairing};
use jiff::{SignedDuration, Timestamp};
use subtle::ConstantTimeEq;

use crate::secret;

/// How long a code works.
pub const LIFETIME: SignedDuration = SignedDuration::from_secs(120);
/// Wrong codes a window survives, all phones together, minus one.
pub const TRIES: u32 = 5;
/// Refused tries in [`FAILURE_SPAN`] before the gateway stops looking.
const MAX_FAILURES: usize = 10;
const FAILURE_SPAN: SignedDuration = SignedDuration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    /// No window is open for this channel, or it just died.
    Closed,
    BadCode,
    TooMany,
}

#[derive(Default)]
pub struct Pairing(Mutex<State>);

#[derive(Default)]
struct State {
    window: Option<Window>,
    failures: VecDeque<Timestamp>,
}

struct Window {
    shown: MobilePairing,
    tries_left: u32,
}

impl Pairing {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Opens a window; the one already open dies.
    pub fn open(
        &self,
        channel: MobileChannel,
        url: String,
        now: Timestamp,
    ) -> Result<MobilePairing, secret::NoRandom> {
        let shown = MobilePairing {
            channel,
            code: secret::six_digits()?,
            url,
            expires_at: now + LIFETIME,
        };
        self.state().window = Some(Window {
            shown: shown.clone(),
            tries_left: TRIES,
        });
        Ok(shown)
    }

    pub fn close(&self) {
        self.state().window = None;
    }

    /// Closes the window of a channel that no longer works.
    pub fn close_channel(&self, channel: MobileChannel) {
        let mut state = self.state();
        if (state.window.as_ref()).is_some_and(|w| w.shown.channel == channel) {
            state.window = None;
        }
    }

    pub fn shown(&self, now: Timestamp) -> Option<MobilePairing> {
        let mut state = self.state();
        state.forget_expired(now);
        state.window.as_ref().map(|w| w.shown.clone())
    }

    /// Spends the window when `code` is right.
    pub fn try_code(
        &self,
        channel: MobileChannel,
        code: &str,
        now: Timestamp,
    ) -> Result<(), Wrong> {
        let mut state = self.state();
        state.forget_expired(now);
        if state.failures.len() >= MAX_FAILURES {
            return Err(Wrong::TooMany);
        }
        let Some(window) = (state.window.as_mut()).filter(|w| w.shown.channel == channel) else {
            state.failures.push_back(now);
            return Err(Wrong::Closed);
        };
        let typed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if bool::from(typed.as_bytes().ct_eq(window.shown.code.as_bytes())) {
            state.window = None;
            return Ok(());
        }
        window.tries_left -= 1;
        let dead = window.tries_left == 0;
        if dead {
            state.window = None;
        }
        state.failures.push_back(now);
        Err(if dead { Wrong::Closed } else { Wrong::BadCode })
    }
}

impl State {
    fn forget_expired(&mut self, now: Timestamp) {
        if (self.window.as_ref()).is_some_and(|w| w.shown.expires_at <= now) {
            self.window = None;
        }
        while (self.failures.front()).is_some_and(|at| now.duration_since(*at) > FAILURE_SPAN) {
            self.failures.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MobileChannel::{Lan, Tailscale};

    fn opened(channel: MobileChannel) -> (Pairing, String, Timestamp) {
        let now = Timestamp::UNIX_EPOCH + SignedDuration::from_hours(9);
        let pairing = Pairing::default();
        let shown = pairing.open(channel, "http://x".into(), now).expect("open");
        (pairing, shown.code, now)
    }

    fn wrong(code: &str) -> String {
        let first = if code.starts_with('0') { '1' } else { '0' };
        format!("{first}{}", &code[1..])
    }

    #[test]
    fn a_code_works_once_with_spaces() {
        let (pairing, code, now) = opened(Lan);
        let spaced = format!(" {} {}", &code[..3], &code[3..]);
        assert_eq!(pairing.try_code(Lan, &spaced, now), Ok(()));
        assert_eq!(pairing.try_code(Lan, &code, now), Err(Wrong::Closed));
        assert_eq!(pairing.shown(now), None);
    }

    #[test]
    fn two_minutes_later_it_is_dead() {
        let (pairing, code, now) = opened(Lan);
        assert!(
            pairing
                .shown(now + SignedDuration::from_secs(119))
                .is_some()
        );
        let late = now + LIFETIME;
        assert_eq!(pairing.try_code(Lan, &code, late), Err(Wrong::Closed));
    }

    #[test]
    fn five_wrong_codes_kill_it() {
        let (pairing, code, now) = opened(Lan);
        for _ in 0..4 {
            assert_eq!(
                pairing.try_code(Lan, &wrong(&code), now),
                Err(Wrong::BadCode)
            );
        }
        assert_eq!(
            pairing.try_code(Lan, &wrong(&code), now),
            Err(Wrong::Closed)
        );
        assert_eq!(pairing.try_code(Lan, &code, now), Err(Wrong::Closed));
    }

    #[test]
    fn the_other_channel_sees_no_window_and_burns_no_try() {
        let (pairing, code, now) = opened(Lan);
        for _ in 0..6 {
            assert_eq!(pairing.try_code(Tailscale, &code, now), Err(Wrong::Closed));
        }
        assert_eq!(pairing.try_code(Lan, &code, now), Ok(()));
    }

    #[test]
    fn a_new_window_does_not_give_more_guesses_a_minute() {
        let (pairing, code, now) = opened(Lan);
        for _ in 0..5 {
            let _ = pairing.try_code(Lan, &wrong(&code), now);
        }
        let again = pairing.open(Lan, String::new(), now).expect("open").code;
        for _ in 0..5 {
            let _ = pairing.try_code(Lan, &wrong(&again), now);
        }
        let last = pairing.open(Lan, String::new(), now).expect("open").code;
        assert_eq!(pairing.try_code(Lan, &last, now), Err(Wrong::TooMany));
        let later = now + SignedDuration::from_secs(61);
        assert_eq!(pairing.try_code(Lan, &last, later), Ok(()));
    }

    #[test]
    fn closing_a_channel_closes_its_window_only() {
        let (pairing, _, now) = opened(Lan);
        pairing.close_channel(Tailscale);
        assert!(pairing.shown(now).is_some());
        pairing.close_channel(Lan);
        assert!(pairing.shown(now).is_none());
    }
}
