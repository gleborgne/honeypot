//! What takes the place of something else on screen: a page, a tab, a section that unfolds. The new
//! content is there at once, under a veil in the colour behind it that goes away.
//!
//! A zone knows what it showed at the last drawing. So nothing moves at the start of the app, when
//! the data is read again, when the same tab is pressed again, or with the page around it.
//!
//! The zones of a page give their veil to [`Veils`], painted beside that page: the page is kept as
//! it was drawn while they go. A zone of a dialog ([`turning`]) paints its own.

use std::cell::{Cell, RefCell};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

use crate::motion::{Beat, PAGE};
use crate::theme::{Color, c};

/// How much of a zone is hidden at the start. Not all of it: an empty page would flash between two
/// full ones.
const HIDDEN: f32 = 0.6;

/// Someone who goes through the tabs with the keyboard sees the first one appear, and the next
/// ones at once.
const IN_A_ROW: Duration = Duration::from_millis(250);

/// The end of the first drawing, which may be long: the veil does not skip its start.
type Start = Rc<Cell<Option<Instant>>>;

struct Veil {
    start: Start,
    bounds: Bounds<Pixels>,
    color: Hsla,
}

#[derive(Default)]
struct Going {
    veils: Vec<Veil>,
    /// Asks for the next step without drawing the page again.
    beat: Option<Entity<Beat>>,
}

/// The veils that go away over one page.
#[derive(Clone, Default)]
pub struct Veils(Rc<RefCell<Going>>);

impl Veils {
    /// The page is made again: its zones say again where they are.
    pub fn clear(&self) {
        self.0.borrow_mut().veils.clear();
    }

    /// The page under them can be kept as it was drawn.
    pub fn is_moving(&self) -> bool {
        !self.0.borrow().veils.is_empty()
    }

    /// `content` fades in when `shows` is not what this zone showed at the last drawing.
    pub fn turning(
        &self,
        id: impl Into<ElementId>,
        shows: impl Hash,
        color: Color,
        content: impl IntoElement,
    ) -> Zone {
        let content = Some(content.into_any_element());
        Zone::new(id.into(), &shows, color, content, Some(self.clone()))
    }

    /// `content` fades in when it was folded at the last drawing. Folded, it takes no room.
    pub fn unfolding(
        &self,
        id: impl Into<ElementId>,
        color: Color,
        content: Option<impl IntoElement>,
    ) -> Zone {
        let content = content.map(IntoElement::into_any_element);
        let shows = content.is_some();
        Zone::new(id.into(), &shows, color, content, Some(self.clone()))
    }

    /// To draw right after the page, in the same box.
    pub fn view(&self) -> impl IntoElement + use<> {
        let (before, after) = (self.clone(), self.clone());
        canvas(
            move |bounds, window, cx| before.prepaint(bounds.origin, window, cx),
            move |_, beat, window, cx| after.paint(beat, window, cx),
        )
        .absolute()
        .size_0()
    }

    fn prepaint(
        &self,
        origin: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if !self.is_moving() {
            return None;
        }
        let mut going = self.0.borrow_mut();
        let beat = going.beat.get_or_insert_with(|| cx.new(|_| Beat)).clone();
        drop(going);
        let mut beat = beat.into_any_element();
        beat.layout_as_root(size(px(0.), px(0.)).into(), window, cx);
        beat.prepaint_at(origin, window, cx);
        Some(beat)
    }

    fn paint(&self, beat: Option<AnyElement>, window: &mut Window, cx: &mut App) {
        let Some(mut beat) = beat else { return };
        beat.paint(window, cx);
        let now = cx.background_executor().now();
        let mut going = self.0.borrow_mut();
        going.veils.retain(|veil| {
            let started = veil.start.get().unwrap_or_else(|| {
                veil.start.set(Some(now));
                now
            });
            let left = 1. - PAGE.part(now - started);
            if left > 0. {
                window.paint_quad(fill(veil.bounds, veil.color.opacity(HIDDEN * left)));
            }
            left > 0.
        });
        // Once more after the last one: what was kept is drawn again.
        if let Some(beat) = going.beat.as_ref().map(Entity::entity_id) {
            window.on_next_frame(move |_, cx| cx.notify(beat));
        }
    }
}

/// The same as [`Veils::turning`] in a dialog, which is drawn at each step.
pub fn turning(
    id: impl Into<ElementId>,
    shows: impl Hash,
    color: Color,
    content: impl IntoElement,
) -> Zone {
    let content = Some(content.into_any_element());
    Zone::new(id.into(), &shows, color, content, None)
}

/// The same as [`Veils::unfolding`] in a dialog.
pub fn unfolding(
    id: impl Into<ElementId>,
    color: Color,
    content: Option<impl IntoElement>,
) -> Zone {
    let content = content.map(IntoElement::into_any_element);
    let shows = content.is_some();
    Zone::new(id.into(), &shows, color, content, None)
}

/// Takes the place and the size of its content: it can stand for it anywhere.
pub struct Zone {
    id: ElementId,
    shows: u64,
    color: Hsla,
    content: Option<AnyElement>,
    veils: Option<Veils>,
}

/// What a zone remembers as long as it is drawn.
struct Memory {
    shows: u64,
    turned: Option<Instant>,
    start: Option<Start>,
    own: Veils,
}

/// What a zone keeps between the phases of one drawing.
pub struct Laid {
    /// Where its veil goes, when it has one.
    veil: Option<(Veils, Start)>,
    own: Option<Veils>,
}

impl Zone {
    fn new(
        id: ElementId,
        shows: &impl Hash,
        color: Color,
        content: Option<AnyElement>,
        veils: Option<Veils>,
    ) -> Self {
        let mut hasher = DefaultHasher::new();
        shows.hash(&mut hasher);
        Self {
            id,
            shows: hasher.finish(),
            color: c(color),
            content,
            veils,
        }
    }
}

impl Element for Zone {
    type RequestLayoutState = Laid;
    type PrepaintState = Option<AnyElement>;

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
    ) -> (LayoutId, Laid) {
        let id = id.expect("it has an id");
        let now = cx.background_executor().now();
        let still = cx.reduce_motion() || self.content.is_none();
        let laid = window.with_element_state(id, |memory: Option<Memory>, _| {
            let mut memory = memory.unwrap_or_else(|| Memory {
                shows: self.shows,
                turned: None,
                start: None,
                own: Veils::default(),
            });
            if memory.shows != self.shows {
                memory.shows = self.shows;
                let in_a_row = (memory.turned).is_some_and(|turned| now - turned < IN_A_ROW);
                if !still && !in_a_row {
                    memory.start = Some(Rc::default());
                }
                memory.turned = Some(now);
            }
            let moves = |start: &Start| {
                let since = start.get().map(|since| now - since);
                since.is_none_or(|since| PAGE.part(since) < 1.)
            };
            if still || !memory.start.as_ref().is_some_and(moves) {
                memory.start = None;
            }
            let own = self.veils.is_none().then(|| memory.own.clone());
            let veils = self.veils.clone().unwrap_or_else(|| memory.own.clone());
            let veil = memory.start.clone().map(|start| (veils, start));
            (Laid { veil, own }, memory)
        });
        let layout = match &mut self.content {
            Some(content) => content.request_layout(window, cx),
            // Out of the flow: the gaps around it do not count it.
            None => {
                let nothing = Style {
                    position: Position::Absolute,
                    ..Style::default()
                };
                window.request_layout(nothing, [], cx)
            }
        };
        (layout, laid)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        laid: &mut Laid,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        if let Some(content) = &mut self.content {
            content.prepaint(window, cx);
        }
        if let Some(own) = &laid.own {
            own.clear();
        }
        if let Some((veils, start)) = laid.veil.take() {
            veils.0.borrow_mut().veils.push(Veil {
                start,
                // What scrolls out of its box is not veiled.
                bounds: bounds.intersect(&window.content_mask().bounds),
                color: self.color,
            });
        }
        let own = laid.own.as_ref()?;
        own.prepaint(bounds.origin, window, cx)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        laid: &mut Laid,
        beat: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(content) = &mut self.content {
            content.paint(window, cx);
        }
        if let Some(own) = &laid.own {
            own.paint(beat.take(), window, cx);
        }
    }
}
