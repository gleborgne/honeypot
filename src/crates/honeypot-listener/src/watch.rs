//! Whether the open microphone still gives sound, and what to do when it does not.
//!
//! A microphone goes away in the middle of a sentence more often than one thinks: Windows picks
//! another default one, a headset connects, a USB hub restarts. Some say so, others go quiet. In
//! both cases it is opened again, and the dictation goes on.

use std::time::{Duration, Instant};

use honeypot_dictation::Problem;

use crate::Failure;

/// An open microphone gives sound all the time, a silent room included. Without any for this
/// long, it is dead. A Bluetooth one takes a second or two to start.
const MUTE: Duration = Duration::from_secs(3);
/// Between two openings, when the last one failed.
const RETRY: Duration = Duration::from_millis(500);
/// Without a sound for this long, the person is told.
const GIVE_UP: Duration = Duration::from_secs(15);
/// The computer may have slept meanwhile: the time alone is not enough to give up.
const TRIES: u32 = 3;

/// What to do now.
#[derive(Debug, PartialEq, Eq)]
pub enum Next {
    Wait,
    Reopen,
    GiveUp(Failure),
}

/// Follows a microphone from its opening.
pub struct Watch {
    heard: Instant,
    opened: Instant,
    /// Openings since the last sound.
    tries: u32,
    /// Why the microphone is closed.
    lost: Option<Failure>,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self {
            heard: now,
            opened: now,
            tries: 0,
            lost: None,
        }
    }

    pub fn heard(&mut self, now: Instant) {
        self.heard = now;
        self.tries = 0;
    }

    pub fn lost(&mut self, failure: Failure) {
        self.lost = Some(failure);
    }

    /// It is about to be opened again.
    pub fn reopening(&mut self, now: Instant) {
        self.opened = now;
        self.tries += 1;
        self.lost = None;
    }

    pub fn next(&self, now: Instant) -> Next {
        if self.tries >= TRIES && now - self.heard >= GIVE_UP {
            let mute = || Failure::new(Problem::Microphone, "no sound");
            return Next::GiveUp(self.lost.clone().unwrap_or_else(mute));
        }
        let wait = if self.lost.is_some() { RETRY } else { MUTE };
        if now - self.heard.max(self.opened) >= wait {
            Next::Reopen
        } else {
            Next::Wait
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gone() -> Failure {
        Failure::new(Problem::NoMicrophone, "gone")
    }

    /// Lives `seconds` from `from`, a tenth at a time; every opening fails when `fails`.
    fn live(watch: &mut Watch, from: Instant, seconds: u64, fails: bool) -> (u32, Option<Failure>) {
        let mut openings = 0;
        for tenth in 0..seconds * 10 {
            let now = from + Duration::from_millis(tenth * 100);
            match watch.next(now) {
                Next::Wait => {}
                Next::Reopen => {
                    openings += 1;
                    watch.reopening(now);
                    if fails {
                        watch.lost(gone());
                    }
                }
                Next::GiveUp(failure) => return (openings, Some(failure)),
            }
        }
        (openings, None)
    }

    #[test]
    fn a_microphone_that_gives_sound_is_left_alone() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        for second in 0..60 {
            let now = start + Duration::from_secs(second);
            watch.heard(now);
            assert_eq!(watch.next(now + Duration::from_secs(1)), Next::Wait);
        }
    }

    #[test]
    fn a_lost_microphone_is_opened_again_soon() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        watch.heard(start);
        watch.lost(gone());
        assert_eq!(watch.next(start + RETRY), Next::Reopen);
        watch.reopening(start + RETRY);
        watch.heard(start + RETRY);
        assert_eq!(watch.next(start + RETRY * 2), Next::Wait);
    }

    #[test]
    fn a_microphone_gone_quiet_without_a_word_is_opened_again() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        assert_eq!(live(&mut watch, start, 4, false), (1, None));
    }

    #[test]
    fn one_that_never_comes_back_is_told_with_its_reason() {
        let start = Instant::now();
        let mut watch = Watch::new(start);
        watch.lost(gone());
        let (openings, failure) = live(&mut watch, start, 60, true);
        assert!(openings >= TRIES);
        assert_eq!(failure, Some(gone()));

        let mut watch = Watch::new(start);
        let (_, failure) = live(&mut watch, start, 60, false);
        assert_eq!(failure.unwrap().problem, Problem::Microphone);
    }

    #[test]
    fn after_a_sleep_of_the_computer_it_is_tried_again_first() {
        let start = Instant::now();
        let watch = Watch::new(start);
        assert_eq!(watch.next(start + Duration::from_secs(3600)), Next::Reopen);
    }
}
