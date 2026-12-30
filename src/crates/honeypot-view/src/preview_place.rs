//! Where a preview opens: under its card, else beside it, else above. It never covers the cards
//! that wait for the human, unless the window leaves no other place.

/// The buttons at the right end of a card, left free as long as the card is wide enough.
const BUTTONS: f32 = 130.;

/// What a card shows of its title and of its sentence, at least.
const START: f32 = 250.;

/// The preview does not touch its card.
const GAP: f32 = 6.;

/// Nor the edges of the window.
const EDGE: f32 = 8.;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    fn right(&self) -> f32 {
        self.x + self.w
    }

    fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// The surface they share.
    fn shared(&self, other: &Self) -> f32 {
        let w = self.right().min(other.right()) - self.x.max(other.x);
        let h = self.bottom().min(other.bottom()) - self.y.max(other.y);
        w.max(0.) * h.max(0.)
    }

    /// Pushed back inside `view`; what is larger keeps its top left corner in.
    fn inside(self, view: &Self) -> Self {
        let clamp =
            |at: f32, size: f32, from: f32, to: f32| at.min(to - size - EDGE).max(from + EDGE);
        Self {
            x: clamp(self.x, self.w, view.x, view.right()),
            y: clamp(self.y, self.h, view.y, view.bottom()),
            ..self
        }
    }
}

/// Where a preview stands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Place {
    pub x: f32,
    pub y: f32,
    /// It covers neither its card nor one that waits for the human.
    pub free: bool,
    /// It covers its own card, in part.
    pub on_card: bool,
}

/// The place of a preview of `size`; `None` when its card was scrolled away. `view`: what it may
/// cover of the window; `avoid`: the cards that wait for the human.
pub fn place(card: Rect, size: (f32, f32), view: Rect, avoid: &[Rect]) -> Option<Place> {
    if card.shared(&view) == 0. {
        return None;
    }
    let (w, h) = size;
    let at = |x, y| Rect { x, y, w, h };
    let places = [
        at(card.x, card.bottom() + GAP),
        at(card.right() + GAP, card.y),
        at(card.x - GAP - w, card.y),
        at(card.x, card.y - GAP - h),
    ]
    .map(|place| place.inside(&view));
    let yours = |place: &Rect| avoid.iter().map(|other| place.shared(other)).sum::<f32>();
    let free = |place: &&Rect| yours(place) + place.shared(&card) == 0.;
    // Without a free place it covers its own card, but neither the start of the title and of the
    // sentence nor the buttons at the end.
    let buttons = if card.w >= START + w + BUTTONS {
        BUTTONS
    } else {
        0.
    };
    let end = at(card.right() - w - buttons, card.bottom() + GAP).inside(&view);
    let least = || {
        let all = places.iter().fold(&end, |best, place| {
            let better = yours(place) < yours(best);
            if better { place } else { best }
        });
        *all
    };
    let found = places.iter().find(free);
    let best = found.copied().unwrap_or_else(least);
    Some(Place {
        x: best.x,
        y: best.y,
        free: found.is_some(),
        on_card: best.shared(&card) > 0.,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: Rect = Rect {
        x: 0.,
        y: 50.,
        w: 1440.,
        h: 850.,
    };
    const SIZE: (f32, f32) = (400., 330.);

    fn card(x: f32, y: f32) -> Rect {
        Rect {
            x,
            y,
            w: 684.,
            h: 170.,
        }
    }

    fn at(x: f32, y: f32) -> Option<Place> {
        Some(Place {
            x,
            y,
            free: true,
            on_card: false,
        })
    }

    #[test]
    fn it_opens_under_its_card() {
        assert_eq!(place(card(28., 380.), SIZE, VIEW, &[]), at(28., 556.));
    }

    #[test]
    fn without_room_below_it_opens_beside() {
        // Pushed up as far as needed.
        assert_eq!(place(card(28., 640.), SIZE, VIEW, &[]), at(718., 562.));
        // On the right of the page: on its left.
        assert_eq!(place(card(728., 640.), SIZE, VIEW, &[]), at(322., 562.));
    }

    #[test]
    fn a_card_as_wide_as_the_page_has_it_above() {
        let view = Rect { w: 1000., ..VIEW };
        let wide = Rect {
            w: 944.,
            ..card(28., 700.)
        };
        assert_eq!(place(wide, SIZE, view, &[]), at(28., 364.));
    }

    #[test]
    fn it_leaves_the_cards_that_wait_for_the_human_alone() {
        let view = Rect { w: 1000., ..VIEW };
        let wide = Rect {
            w: 944.,
            ..card(28., 520.)
        };
        let yours = Rect {
            x: 28.,
            y: 250.,
            w: 465.,
            h: 220.,
        };
        // Under is too low, above covers "your turn": the place that covers the least.
        let Place { x, y, free, .. } = place(wide, SIZE, view, &[yours]).unwrap();
        let preview = Rect {
            x,
            y,
            w: SIZE.0,
            h: SIZE.1,
        };
        assert_eq!((preview.shared(&yours), free), (0., false));
        // Its own card still shows its title and its buttons.
        assert_eq!(x, wide.right() - SIZE.0 - BUTTONS);
        assert!(preview.bottom() <= view.bottom());
    }

    #[test]
    fn larger_than_the_window_it_shows_its_top() {
        let view = Rect { h: 300., ..VIEW };
        let place = place(card(28., 100.), SIZE, view, &[]).unwrap();
        assert_eq!(place.y, view.y + EDGE);
    }

    #[test]
    fn a_card_scrolled_away_shows_none() {
        assert_eq!(place(card(28., 900.), SIZE, VIEW, &[]), None);
        assert_eq!(place(card(28., -130.), SIZE, VIEW, &[]), None);
    }
}
