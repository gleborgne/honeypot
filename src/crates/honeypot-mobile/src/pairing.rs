//! The pairing window: one code, two minutes, one use, five wrong tries in all.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use honeypot_core::mobile::{MobileChannel, MobilePairing};
use jiff::Timestamp;
use subtle::ConstantTimeEq;

use honeypot_store::secret;

/// How long a code works.
pub const LIFETIME: Duration = Duration::from_secs(120);
/// Wrong codes a window survives, all phones together, minus one.
pub const TRIES: u32 = 5;
/// Wrong codes on one channel in [`FAILURE_SPAN`] before the gateway stops looking.
const MAX_FAILURES: usize = 10;
const FAILURE_SPAN: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wrong {
    /// No window is open for this channel, or it just died.
    Closed,
    BadCode,
    TooMany,
}

/// The time, twice. What was measured on `ticks` cannot be made longer by setting the clock back;
/// `wall` is what the person reads, and what still moves while some systems sleep.
#[derive(Debug, Clone, Copy)]
pub struct Now {
    pub wall: Timestamp,
    pub ticks: Instant,
}

impl Now {
    pub fn read() -> Self {
        Self {
            wall: Timestamp::now(),
            ticks: Instant::now(),
        }
    }
}

#[derive(Default)]
pub struct Pairing(Mutex<State>);

#[derive(Default)]
struct State {
    window: Option<Window>,
    /// The guesses against an open window. A channel cannot use up those of the other one.
    lan_failures: VecDeque<Instant>,
    tailscale_failures: VecDeque<Instant>,
}

struct Window {
    shown: MobilePairing,
    opened: Instant,
    tries_left: u32,
}

impl Window {
    fn is_over(&self, now: Now) -> bool {
        now.ticks.saturating_duration_since(self.opened) >= LIFETIME
            || self.shown.expires_at <= now.wall
    }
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
        now: Now,
    ) -> Result<MobilePairing, secret::NoRandom> {
        let shown = MobilePairing {
            channel,
            code: secret::six_digits()?,
            url,
            expires_at: now.wall + LIFETIME,
        };
        self.state().window = Some(Window {
            shown: shown.clone(),
            opened: now.ticks,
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

    pub fn shown(&self, now: Now) -> Option<MobilePairing> {
        let mut state = self.state();
        state.forget_expired(now);
        state.window.as_ref().map(|w| w.shown.clone())
    }

    /// Spends the window when `code` is right. A code sent while no window is open guesses
    /// nothing: it is refused and counts for nothing, so that nobody can lock the next window.
    pub fn try_code(&self, channel: MobileChannel, code: &str, now: Now) -> Result<(), Wrong> {
        let mut guard = self.state();
        guard.forget_expired(now);
        let state = &mut *guard;
        let failures = match channel {
            MobileChannel::Lan => &mut state.lan_failures,
            MobileChannel::Tailscale => &mut state.tailscale_failures,
        };
        let Some(window) = (state.window.as_mut()).filter(|w| w.shown.channel == channel) else {
            return Err(Wrong::Closed);
        };
        if failures.len() >= MAX_FAILURES {
            return Err(Wrong::TooMany);
        }
        let typed: String = code.chars().filter(|c| !c.is_whitespace()).collect();
        if bool::from(typed.as_bytes().ct_eq(window.shown.code.as_bytes())) {
            state.window = None;
            return Ok(());
        }
        failures.push_back(now.ticks);
        window.tries_left -= 1;
        if window.tries_left == 0 {
            state.window = None;
            return Err(Wrong::Closed);
        }
        Err(Wrong::BadCode)
    }
}

impl State {
    fn forget_expired(&mut self, now: Now) {
        if (self.window.as_ref()).is_some_and(|w| w.is_over(now)) {
            self.window = None;
        }
        for failures in [&mut self.lan_failures, &mut self.tailscale_failures] {
            let old = |at: &Instant| now.ticks.saturating_duration_since(*at) > FAILURE_SPAN;
            while failures.front().is_some_and(old) {
                failures.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use MobileChannel::{Lan, Tailscale};

    fn opened(channel: MobileChannel) -> (Pairing, String, Now) {
        let now = Now::read();
        let pairing = Pairing::default();
        let shown = pairing.open(channel, "http://x".into(), now).expect("open");
        (pairing, shown.code, now)
    }

    fn after(now: Now, seconds: u64) -> Now {
        let span = Duration::from_secs(seconds);
        Now {
            wall: now.wall + span,
            ticks: now.ticks + span,
        }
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
        assert!(pairing.shown(after(now, 119)).is_some());
        let late = after(now, 120);
        assert_eq!(pairing.try_code(Lan, &code, late), Err(Wrong::Closed));
    }

    #[test]
    fn setting_the_clock_does_not_give_a_code_more_time() {
        let (pairing, code, now) = opened(Lan);
        let set_back = Now {
            wall: now.wall - Duration::from_secs(3600),
            ..after(now, 120)
        };
        assert_eq!(pairing.try_code(Lan, &code, set_back), Err(Wrong::Closed));
        // A machine that slept, on a system whose ticks slept too.
        let (pairing, code, now) = opened(Lan);
        let slept = Now {
            ticks: now.ticks,
            ..after(now, 120)
        };
        assert_eq!(pairing.try_code(Lan, &code, slept), Err(Wrong::Closed));
    }

    #[test]
    fn setting_the_clock_does_not_give_more_guesses() {
        let (pairing, _, now) = opened(Lan);
        for _ in 0..2 {
            let code = pairing.open(Lan, String::new(), now).expect("open").code;
            for _ in 0..5 {
                let _ = pairing.try_code(Lan, &wrong(&code), now);
            }
        }
        let forward = Now {
            wall: now.wall + Duration::from_secs(3600),
            ticks: now.ticks,
        };
        let code = (pairing.open(Lan, String::new(), forward))
            .expect("open")
            .code;
        assert_eq!(pairing.try_code(Lan, &code, forward), Err(Wrong::TooMany));
    }

    #[test]
    fn five_wrong_codes_kill_it() {
        let (pairing, code, now) = opened(Lan);
        let bad = wrong(&code);
        for _ in 0..4 {
            assert_eq!(pairing.try_code(Lan, &bad, now), Err(Wrong::BadCode));
        }
        assert_eq!(pairing.try_code(Lan, &bad, now), Err(Wrong::Closed));
        assert_eq!(pairing.try_code(Lan, &code, now), Err(Wrong::Closed));
    }

    #[test]
    fn codes_sent_while_nothing_is_open_do_not_lock_the_next_window() {
        let pairing = Pairing::default();
        let now = Now::read();
        for _ in 0..50 {
            assert_eq!(pairing.try_code(Lan, "123456", now), Err(Wrong::Closed));
        }
        let code = pairing.open(Lan, String::new(), now).expect("open").code;
        // The other channel sees no window: it burns no try of this one.
        for _ in 0..50 {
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
        assert_eq!(pairing.try_code(Lan, &last, after(now, 61)), Ok(()));
        // The guesses on the local network cost nothing to the other channel.
        let away = pairing
            .open(Tailscale, String::new(), now)
            .expect("open")
            .code;
        assert_eq!(pairing.try_code(Tailscale, &away, now), Ok(()));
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
