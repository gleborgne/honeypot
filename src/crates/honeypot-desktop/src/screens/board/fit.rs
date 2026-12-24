//! The room at the top of the Board, measured as it is drawn: whether the digest can be open
//! without hiding the buttons of the first row of cards. The rule is in
//! `honeypot_view::board_top`.

use std::cell::Cell;
use std::rc::Rc;

use gpui_kit::*;

use crate::prefs;
use honeypot_client::concierge::ConciergeView;
use honeypot_view::board_layout::MOST_CARDS;
use honeypot_view::board_top::{FirstRow, digest_folded};

/// What the last drawing measured, in logical pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Measure {
    /// The height the page shows.
    room: f32,
    /// Where the buttons of each card of the first row end, from the start of the page.
    actions: [f32; MOST_CARDS],
    /// The text of the digest, and whether it was in the page or only measured.
    digest: f32,
    open: bool,
    /// Where the cards start, from the top of the window.
    work: f32,
}

/// Hands the measures of a drawing over to the next one.
#[derive(Clone, Default)]
pub struct Ruler {
    measure: Rc<Cell<Measure>>,
    scroll: ScrollHandle,
}

impl Ruler {
    /// Keeps a measure; when it changed, the page is drawn again with it.
    fn note(&self, window: &Window, change: impl FnOnce(&mut Measure)) {
        let before = self.measure.get();
        let mut now = before;
        change(&mut now);
        now.room = f32::from(self.scroll.bounds().size.height).round();
        if now != before {
            self.measure.set(now);
            window.request_animation_frame();
        }
    }

    /// The text of the digest. Folded, it is laid out unseen: its height decides whether it
    /// may open.
    pub fn digest(&self, text: impl IntoElement, folded: bool) -> Div {
        let ruler = self.clone();
        let text = div()
            .on_children_prepainted(move |parts, window, _| {
                let height = parts.first().map_or(0., |b| f32::from(b.size.height));
                ruler.note(window, |m| {
                    (m.digest, m.open) = (height.round(), !folded);
                });
            })
            .child(text);
        if folded {
            text.absolute().top_0().left_0().w_full().invisible()
        } else {
            text
        }
    }

    /// A card of the first row; `actions`: which of its children holds the buttons.
    pub(super) fn card(&self, card: Div, ix: usize, actions: usize) -> Div {
        let ruler = self.clone();
        card.on_children_prepainted(move |parts, window, _| {
            let Some(buttons) = parts.get(actions) else {
                return;
            };
            let start = ruler.scroll.bounds().top() + ruler.scroll.offset().y;
            let end = f32::from(buttons.bottom() - start).round();
            ruler.note(window, |m| {
                if let Some(place) = m.actions.get_mut(ix) {
                    *place = end;
                }
            });
        })
    }

    /// The page; `work`: which of its children is the first group of cards.
    pub(super) fn page(&self, page: Div, work: usize) -> Div {
        let ruler = self.clone();
        page.on_children_prepainted(move |parts, window, _| {
            let Some(cards) = parts.get(work) else {
                return;
            };
            let top = f32::from(cards.top()).round();
            ruler.note(window, |m| m.work = top);
        })
    }

    /// The pointer is over the cards.
    fn busy(&self, window: &Window) -> bool {
        let pointer = window.mouse_position();
        self.scroll.bounds().contains(&pointer) && f32::from(pointer.y) >= self.measure.get().work
    }
}

/// What the top of the Board shows of the concierge, and how.
#[derive(Default)]
pub struct Fit {
    pub(super) ruler: Ruler,
    /// Held back while the pointer is over the cards: a digest that comes in pushes them down.
    shown: Option<ConciergeView>,
    digest: Option<String>,
    folded: Option<bool>,
    /// The page was drawn at least once.
    drawn: bool,
}

/// The panel to draw.
pub(super) struct Shown {
    pub(super) view: Option<ConciergeView>,
    pub(super) folded: bool,
    /// Something waits for the pointer to leave the cards.
    pub(super) waiting: bool,
}

impl Fit {
    pub(super) fn new(scroll: ScrollHandle) -> Self {
        Self {
            ruler: Ruler {
                scroll,
                ..Ruler::default()
            },
            ..Self::default()
        }
    }

    /// `first`: how many cards of the first row wait for the human.
    pub(super) fn settle(
        &mut self,
        latest: Option<&ConciergeView>,
        first: usize,
        window: &Window,
    ) -> Shown {
        let busy = self.drawn && self.ruler.busy(window);
        self.drawn = true;
        let mut waiting = busy && self.shown.as_ref() != latest;
        if !busy {
            self.shown = latest.cloned();
        }
        let digest = self
            .shown
            .as_ref()
            .and_then(|view| view.last_digest.as_ref())
            .map(|digest| digest.published_at.to_string());
        if digest != self.digest {
            // A new digest: nothing is known of its height yet.
            self.folded = None;
        }
        let known = digest == self.digest && self.ruler.measure.get().room > 0.;
        self.digest = digest;
        let measure = self.ruler.measure.get();
        let in_page = if measure.open { measure.digest } else { 0. };
        let row = known.then(|| FirstRow {
            room: measure.room,
            actions_end: measure.actions[..first.min(MOST_CARDS)]
                .iter()
                .copied()
                .reduce(f32::max)
                .map(|end| end - in_page),
            digest: measure.digest,
        });
        let choice = self.digest.as_deref().and_then(prefs::digest_choice);
        let hold = busy || self.ruler.scroll.offset().y < px(0.);
        let folded = digest_folded(choice, self.folded, row, hold);
        waiting |= busy && folded != digest_folded(choice, self.folded, row, false);
        // Until the first measure nothing is decided.
        if row.is_some() || choice.is_some() {
            self.folded = Some(folded);
        }
        Shown {
            view: self.shown.clone(),
            folded,
            waiting,
        }
    }

    /// The pointer left the cards: what waited for it can show.
    pub(super) fn free(&self, window: &Window) -> bool {
        !self.ruler.busy(window)
    }
}
