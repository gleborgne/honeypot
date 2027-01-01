//! How things appear: a dialog, a menu, a message, a page. Short and sober, and only when they
//! open: what closes goes at once.
//!
//! The animation of GPUI asks the view it is in to draw again. Here that view is the whole window,
//! so each step of a dialog would make the page behind it again. [`Appear`] has a small view of its
//! own to ask for the next step: what is kept (`Entity::cached`) around it stays as it is.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use gpui_kit::*;

/// How long something takes to appear, and from how far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub time: Duration,
    /// How far it starts from its place. Positive: it goes up.
    pub rise: f32,
}

pub const DIALOG: Motion = Motion {
    time: Duration::from_millis(160),
    rise: 8.,
};
/// A menu under its button comes down from it.
pub const MENU: Motion = Motion {
    time: Duration::from_millis(110),
    rise: -4.,
};
/// A menu over its button, and what the app says at the bottom of the screen.
pub const MENU_UP: Motion = Motion {
    time: Duration::from_millis(110),
    rise: 4.,
};
/// What the pointer shows when it rests comes down from it. Nobody pressed anything: a bit longer
/// than a menu, or nobody would see it.
pub const TIP: Motion = Motion {
    time: Duration::from_millis(160),
    rise: -6.,
};
pub const PAGE: Motion = Motion {
    time: Duration::from_millis(120),
    rise: 0.,
};

/// How many times slower everything appears.
static SLOWER: AtomicU32 = AtomicU32::new(1);

/// For a check: the invisible desktop gives about 3 frames a second, and an opening would be over
/// before the second one.
pub fn slow_down(times: u32) {
    SLOWER.store(times.max(1), Ordering::Relaxed);
}

impl Motion {
    fn lasts(self) -> Duration {
        self.time * SLOWER.load(Ordering::Relaxed)
    }

    fn still(self) -> Self {
        Self { rise: 0., ..self }
    }

    /// From 0 to 1, fast at the start and slow at the end.
    pub(crate) fn part(self, elapsed: Duration) -> f32 {
        let left = 1. - (elapsed.as_secs_f32() / self.lasts().as_secs_f32()).clamp(0., 1.);
        1. - left.powi(3)
    }
}

/// Asks for the next step of one animation. It shows nothing.
pub(crate) struct Beat;

impl Render for Beat {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// The window where a tooltip appears, and when to stop believing it: the pointer may have left.
#[derive(Default)]
struct TipMoves(Option<(WindowId, Instant)>);

impl Global for TipMoves {}

/// How long the last step of a tooltip may be late.
const LATE: Duration = Duration::from_millis(100);

/// Whether a tooltip appears in this window: the page under it can be kept meanwhile.
pub fn tip_is_moving(window: &Window, cx: &App) -> bool {
    let of = window.window_handle().window_id();
    let moves = cx.try_global::<TipMoves>().and_then(|moves| moves.0);
    moves.is_some_and(|(id, until)| id == of && cx.background_executor().now() < until)
}

/// Where an animation is, as long as its element is on screen.
struct Course {
    beat: Entity<Beat>,
    /// The end of its first drawing, which may be long: the animation does not skip its start.
    started: Rc<Cell<Option<Instant>>>,
    done: bool,
}

/// `content` appears: see [`appear`].
pub struct Appear {
    id: ElementId,
    motion: Motion,
    /// GPUI draws it over everything, out of the page.
    is_tip: bool,
    build: Option<Box<dyn FnOnce(f32) -> AnyElement>>,
}

/// `content` appears when it was not on screen at the last drawing. From the first drawing on, it
/// has its size, its place in the keyboard and its clicks.
pub fn appear<E: Styled + IntoElement + 'static>(
    id: impl Into<ElementId>,
    motion: Motion,
    content: E,
) -> Appear {
    build(id, motion, move |part| {
        content.opacity(part).into_any_element()
    })
}

/// The content of a tooltip of GPUI, in the view that `.tooltip(..)` makes.
pub fn tip<E: Styled + IntoElement + 'static>(content: E) -> Appear {
    Appear {
        is_tip: true,
        ..appear("tip", TIP, content)
    }
}

/// The same when only its place changes: what is around already appears.
pub(crate) fn rise(id: impl Into<ElementId>, motion: Motion, content: AnyElement) -> Appear {
    build(id, motion, move |_| content)
}

/// The same when only its opacity changes, given to `content`.
pub(crate) fn fade(
    id: impl Into<ElementId>,
    motion: Motion,
    content: impl FnOnce(f32) -> AnyElement + 'static,
) -> Appear {
    build(id, motion.still(), content)
}

fn build(
    id: impl Into<ElementId>,
    motion: Motion,
    content: impl FnOnce(f32) -> AnyElement + 'static,
) -> Appear {
    Appear {
        id: id.into(),
        motion,
        is_tip: false,
        build: Some(Box::new(content)),
    }
}

/// What [`Appear`] keeps between the phases of one drawing.
pub struct Drawn {
    content: AnyElement,
    beat: AnyElement,
    down: Pixels,
    /// Still to start, with the view to call.
    next: Option<(EntityId, Rc<Cell<Option<Instant>>>)>,
}

impl Element for Appear {
    type RequestLayoutState = Drawn;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Drawn) {
        let id = id.expect("it has an id");
        let build = self.build.take().expect("laid out once");
        window.with_element_state(id, |course: Option<Course>, window| {
            let mut course = course.unwrap_or_else(|| Course {
                beat: cx.new(|_| Beat),
                started: Rc::default(),
                done: false,
            });
            let now = cx.background_executor().now();
            let elapsed = (course.started.get()).map_or(Duration::ZERO, |since| now - since);
            course.done |= cx.reduce_motion() || elapsed >= self.motion.lasts();
            let part = if course.done {
                1.
            } else {
                self.motion.part(elapsed)
            };
            let mut content = build(part);
            let layout = content.request_layout(window, cx);
            let drawn = Drawn {
                content,
                beat: course.beat.clone().into_any_element(),
                down: px(self.motion.rise * (1. - part)),
                next: (!course.done).then(|| (course.beat.entity_id(), course.started.clone())),
            };
            ((layout, drawn), course)
        })
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        drawn: &mut Drawn,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_element_offset(point(px(0.), drawn.down), |window| {
            drawn.content.prepaint(window, cx);
        });
        if drawn.next.is_some() {
            drawn
                .beat
                .layout_as_root(size(px(0.), px(0.)).into(), window, cx);
            drawn.beat.prepaint_at(bounds.origin, window, cx);
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        drawn: &mut Drawn,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        drawn.content.paint(window, cx);
        if let Some((beat, started)) = drawn.next.take() {
            drawn.beat.paint(window, cx);
            if started.get().is_none() {
                started.set(Some(cx.background_executor().now()));
            }
            if let (true, Some(since)) = (self.is_tip, started.get()) {
                let until = since + self.motion.lasts() + LATE;
                cx.set_global(TipMoves(Some((window.window_handle().window_id(), until))));
            }
            window.on_next_frame(move |_, cx| cx.notify(beat));
        } else if self.is_tip && tip_is_moving(window, cx) {
            cx.set_global(TipMoves(None));
        }
    }
}

#[cfg(test)]
mod tests;
