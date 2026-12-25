//! `--frames <file>`: how long the Board takes to draw while it scrolls, for a check
//! (`scripts/drive-hidden.ps1`, with `--screen board-list-120`…). It scrolls the page by itself, one
//! step for each frame, then writes the times to the file.
//!
//! "built": the elements are made. "drawn": they are also laid out and painted, up to what goes to
//! the graphics card. A build with optimizations gives the numbers that count.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use gpui_kit::*;

/// Frames left out at the start: the fonts and the icons are read then.
const WARM_UP: usize = 60;
const FRAMES: usize = 400;
/// How far each frame scrolls.
const STEP: f32 = 48.;

struct Run {
    file: String,
    down: bool,
    seen: usize,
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
            started: Instant::now(),
            built: Vec::new(),
            drawn: Vec::new(),
            between: Vec::new(),
        });
    });
}

/// The shell begins to draw.
pub fn start() {
    RUN.with_borrow_mut(|run| {
        let Some(run) = run else { return };
        let now = Instant::now();
        if run.seen > WARM_UP {
            run.between.push(now - run.started);
        }
        run.started = now;
    });
}

/// Painted last: the end of the frame, and what asks for the next one. `None`: nothing is measured.
pub fn end(scroll: &ScrollHandle) -> Option<impl IntoElement + use<>> {
    let built = RUN.with_borrow(|run| run.as_ref().map(|run| run.started.elapsed()))?;
    let scroll = scroll.clone();
    Some(
        canvas(
            |_, _, _| {},
            move |_, (), window, _| {
                if frame(built, &scroll) {
                    window.on_next_frame(|window, _| window.refresh());
                }
            },
        )
        .absolute()
        .size_0(),
    )
}

/// `false`: it was the last one.
fn frame(built: Duration, scroll: &ScrollHandle) -> bool {
    RUN.with_borrow_mut(|slot| {
        let Some(run) = slot else { return false };
        run.seen += 1;
        if run.seen > WARM_UP {
            run.built.push(built);
            run.drawn.push(run.started.elapsed());
        }
        if run.drawn.len() >= FRAMES {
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
    fn told(&mut self) -> String {
        let mut out = String::new();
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
