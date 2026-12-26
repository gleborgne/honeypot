//! The service of this computer no longer answers: the app keeps the last state it knows, says
//! from when it is, and tries again by itself, less and less often.

use std::time::{Duration, Instant};

use honeypot_i18n::trf;
use jiff::Timestamp;

use crate::board::KnownState;

/// A stream that breaks and comes back at once is not worth a word.
const SILENT_FOR: Duration = Duration::from_secs(2);

/// The waits before each new try; the last one goes on.
const WAITS: [u64; 4] = [10, 20, 40, 60];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outage {
    since: Instant,
    known: KnownState,
    tries: usize,
    next: Instant,
}

impl Outage {
    /// `heard`: when the service last answered.
    pub fn new(heard: Timestamp, now: Instant) -> Self {
        Self {
            since: now,
            known: KnownState { at: heard },
            tries: 0,
            next: now + Duration::from_secs(WAITS[0]),
        }
    }

    /// What the screens show, once the silence is long enough to be one.
    pub fn known(&self, now: Instant) -> Option<KnownState> {
        (now.duration_since(self.since) >= SILENT_FOR).then_some(self.known)
    }

    /// It is time to try again. Counts the try.
    pub fn is_due(&mut self, now: Instant) -> bool {
        let due = now >= self.next;
        if due {
            self.try_now(now);
        }
        due
    }

    /// The human asked for a try: the next one waits again.
    pub fn try_now(&mut self, now: Instant) {
        self.tries += 1;
        let wait = WAITS[self.tries.min(WAITS.len() - 1)];
        self.next = now + Duration::from_secs(wait);
    }

    /// "New try in 8 s."
    pub fn next_try(&self, now: Instant) -> String {
        let left = self.next.saturating_duration_since(now);
        // Never "in 0 s": the last second counts.
        let seconds = left.as_secs() + u64::from(left.subsec_nanos() > 0);
        trf(
            "ui.board.cut.next_try",
            &[("n", seconds.max(1).to_string())],
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seconds(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn a_short_break_is_not_told() {
        let (heard, now) = (Timestamp::now(), Instant::now());
        let outage = Outage::new(heard, now);
        assert_eq!(outage.known(now), None);
        let known = outage.known(now + SILENT_FOR).unwrap();
        assert_eq!(known.at, heard);
    }

    #[test]
    fn it_tries_again_less_and_less_often() {
        let now = Instant::now();
        let mut outage = Outage::new(Timestamp::now(), now);
        assert!(!outage.is_due(now + seconds(9)));
        assert!(outage.is_due(now + seconds(10)));
        assert!(!outage.is_due(now + seconds(29)));
        assert!(outage.is_due(now + seconds(30)));
        for _ in 0..5 {
            outage.try_now(now);
        }
        assert!(!outage.is_due(now + seconds(59)));
        assert!(outage.is_due(now + seconds(60)));
    }

    #[test]
    fn the_human_sees_when_it_tries_again() {
        let _language = honeypot_i18n::use_locale_here("fr");
        let now = Instant::now();
        let outage = Outage::new(Timestamp::now(), now);
        assert_eq!(
            outage.next_try(now + seconds(2)),
            "Nouvel essai dans 8 s.".to_owned()
        );
        assert_eq!(
            outage.next_try(now + seconds(12)),
            "Nouvel essai dans 1 s.".to_owned()
        );
    }
}
