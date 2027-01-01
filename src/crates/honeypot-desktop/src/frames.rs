//! `--frames <file>`: how long the Board takes to draw while it scrolls, for a check
//! (`scripts/drive-hidden.ps1`, with `--screen board-list-120`…). It scrolls the page by itself, one
//! step for each frame, then writes the times to the file.
//!
//! "built": the elements are made. "drawn": they are also laid out and painted, up to what goes to
//! the graphics card. A build with optimizations gives the numbers that count.
//!
//! On another screen than the Board, the same page is drawn each time. The invisible desktop gives a
//! few frames a second only (about 3): the check ends after [`LONGEST`] with what it has.
//!
//! `--frames-seen <file>`: nothing is asked for. One line for each frame that the app draws by
//! itself, with its times and whether the page was made again or kept: what an opening costs. What
//! appears takes [`SLOWER`] times longer then, to have several frames of it.

use std::cell::RefCell;
use std::io::Write;
use std::time::{Duration, Instant};

use gpui_kit::*;

/// Frames left out at the start: the fonts and the icons are read then.
const WARM_UP: usize = 60;
const FRAMES: usize = 400;
const WARM_UP_TIME: Duration = Duration::from_secs(5);
const LONGEST: Duration = Duration::from_secs(25);
const SLOWER: u32 = 25;
/// How far each frame scrolls.
const STEP: f32 = 48.;

struct Run {
    file: String,
    down: bool,
    seen: usize,
    since: Instant,
    started: Instant,
    built: Vec<Duration>,
    drawn: Vec<Duration>,
    /// From the start of one frame to that of the next.
    between: Vec<Duration>,
}

thread_local! {
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
}

pub fn measure_into(file: String) {
    RUN.with_borrow_mut(|run| {
        *run = Some(Run {
            file,
            down: true,
            seen: 0,
            since: Instant::now(),
            started: Instant::now(),
            built: Vec::new(),
            drawn: Vec::new(),
            between: Vec::new(),
        });
    });
}

/// Each frame that the app draws by itself.
struct Seen {
    file: String,
    since: Instant,
    started: Instant,
    page: bool,
}

thread_local! {
    static SEEN: RefCell<Option<Seen>> = const { RefCell::new(None) };
}

pub fn note_into(file: String) {
    honeypot_ui::motion::slow_down(SLOWER);
    let now = Instant::now();
    SEEN.with_borrow_mut(|seen| {
        *seen = Some(Seen {
            file,
            since: now,
            started: now,
            page: false,
        });
    });
}

/// The page is made again.
pub fn page() {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            seen.page = true;
        }
    });
}

impl Seen {
    fn note(&mut self) {
        let took = self.started.elapsed().as_secs_f64() * 1000.;
        let at = (self.started - self.since).as_millis();
        let page = if self.page { "made" } else { "kept" };
        let line = format!("{at} ms: drawn {took:.2} ms, page {page}\n");
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.file);
        let _ = file.and_then(|mut file| file.write_all(line.as_bytes()));
    }
}

/// The shell begins to draw.
pub fn start() {
    SEEN.with_borrow_mut(|seen| {
        if let Some(seen) = seen {
            (seen.started, seen.page) = (Instant::now(), false);
        }
    });
    RUN.with_borrow_mut(|run| {
        let Some(run) = run else { return };
        let now = Instant::now();
        if run.is_warm() {
            run.between.push(now - run.started);
        }
        run.started = now;
    });
}

/// Painted last: the end of the frame, and what asks for the next one. `None`: nothing is measured.
pub fn end(scroll: &ScrollHandle) -> Option<impl IntoElement + use<>> {
    let run = RUN.with_borrow(|run| run.as_ref().map(|run| run.started.elapsed()));
    let built = run.or_else(|| SEEN.with_borrow(|seen| seen.as_ref().map(|_| Duration::ZERO)))?;
    let scroll = scroll.clone();
    let last = canvas(
        |_, _, _| {},
        move |_, (), window, _| {
            SEEN.with_borrow_mut(|seen| {
                if let Some(seen) = seen {
                    seen.note();
                }
            });
            if frame(built, &scroll) {
                window.on_next_frame(|window, _| window.refresh());
            }
        },
    )
    .absolute()
    .size_0();
    // After the menus, which are drawn over everything.
    Some(deferred(last).with_priority(usize::MAX))
}

/// `false`: it was the last one.
fn frame(built: Duration, scroll: &ScrollHandle) -> bool {
    RUN.with_borrow_mut(|slot| {
        let Some(run) = slot else { return false };
        run.seen += 1;
        if run.is_warm() {
            run.built.push(built);
            run.drawn.push(run.started.elapsed());
        }
        if run.drawn.len() >= FRAMES || run.since.elapsed() >= LONGEST {
            let told = run.told();
            let _ = std::fs::write(&run.file, told);
            *slot = None;
            return false;
        }
        let (end, mut offset) = (scroll.max_offset().y, scroll.offset());
        offset.y += px(if run.down { -STEP } else { STEP });
        if offset.y <= -end {
            (offset.y, run.down) = (-end, false);
        } else if offset.y >= px(0.) {
            (offset.y, run.down) = (px(0.), true);
        }
        scroll.set_offset(offset);
        true
    })
}

impl Run {
    fn is_warm(&self) -> bool {
        self.seen > WARM_UP || self.since.elapsed() >= WARM_UP_TIME
    }

    fn told(&mut self) -> String {
        let mut out = format!("{} frames\n", self.drawn.len());
        for (name, times) in [
            ("built", &mut self.built),
            ("drawn", &mut self.drawn),
            ("between two frames", &mut self.between),
        ] {
            times.sort();
            let at = |percent: usize| {
                let index = (times.len() * percent / 100).min(times.len().saturating_sub(1));
                times.get(index).map_or(0., |t| t.as_secs_f64() * 1000.)
            };
            out += &format!(
                "{name}: median {:.2} ms, 95% {:.2} ms, longest {:.2} ms\n",
                at(50),
                at(95),
                at(100)
            );
        }
        out
    }
}
