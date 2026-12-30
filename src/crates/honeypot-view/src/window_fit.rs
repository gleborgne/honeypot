//! A window as high as what it shows, and never wider than it was made.
//!
//! The system does not always give the size it is asked for: on a second screen with another zoom,
//! a window without a frame gets a few pixels more each time. Asking again until the size is right
//! would then never end, so the difference is measured and taken off, a few times at most.

/// In pixels of the screen drawing: a width and a height.
pub type Size = (f32, f32);

/// Under this, two sizes are the same.
const CLOSE: f32 = 1.;
/// How many times a size the system got wrong is asked again.
const CORRECTIONS: u8 = 3;

#[derive(Debug, Clone, Copy)]
struct Asked {
    /// The height of what it shows.
    height: f32,
    /// The size of the window when it was asked: the same means nothing came of it yet.
    before: Size,
    corrections: u8,
}

/// What the window was asked, and what the system adds to it.
#[derive(Debug, Clone, Copy)]
pub struct WindowFit {
    width: f32,
    /// To add to a size so that the window gets it.
    offset: Size,
    asked: Option<Asked>,
}

fn close(a: Size, b: Size) -> bool {
    (a.0 - b.0).abs() <= CLOSE && (a.1 - b.1).abs() <= CLOSE
}

impl WindowFit {
    pub fn new(width: f32) -> Self {
        Self {
            width,
            offset: (0., 0.),
            asked: None,
        }
    }

    /// The size to ask for, when `now` is not right for content of this height.
    pub fn next(&mut self, now: Size, height: f32) -> Option<Size> {
        let goal = (self.width, height);
        if close(now, goal) {
            self.asked = None;
            return None;
        }
        let same = (self.asked).filter(|asked| (asked.height - height).abs() <= CLOSE);
        let corrections = match same {
            None => 0,
            Some(asked) if asked.before == now => return None,
            Some(asked) if asked.corrections == CORRECTIONS => return None,
            Some(asked) => {
                self.offset.0 += goal.0 - now.0;
                self.offset.1 += goal.1 - now.1;
                asked.corrections + 1
            }
        };
        self.asked = Some(Asked {
            height,
            before: now,
            corrections,
        });
        Some((goal.0 + self.offset.0, goal.1 + self.offset.1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws the window until it asks for nothing more. `given`: what the system makes of a size.
    fn settle(
        fit: &mut WindowFit,
        mut now: Size,
        height: f32,
        given: impl Fn(Size) -> Size,
    ) -> (Size, usize) {
        let mut asked = 0;
        // The window is drawn again even when nothing changed.
        for _ in 0..50 {
            if let Some(size) = fit.next(now, height) {
                asked += 1;
                now = given(size);
            }
        }
        (now, asked)
    }

    #[test]
    fn a_size_that_is_right_is_left_alone() {
        let mut fit = WindowFit::new(760.);
        assert_eq!(fit.next((760., 480.), 480.5), None);
    }

    #[test]
    fn a_system_that_obeys_is_asked_once() {
        let mut fit = WindowFit::new(760.);
        let (size, asked) = settle(&mut fit, (760., 480.), 501., |size| size);
        assert_eq!((size, asked), ((760., 501.), 1));
    }

    #[test]
    fn a_system_that_adds_pixels_does_not_make_it_grow() {
        let adds = |(w, h): Size| (w + 6., h + 3.);
        let mut fit = WindowFit::new(760.);
        let (size, asked) = settle(&mut fit, (505., 319.), 501., adds);
        assert_eq!((size, asked), ((760., 501.), 2));
        // What it adds is known: the next height is right the first time.
        let (size, asked) = settle(&mut fit, size, 620., adds);
        assert_eq!((size, asked), ((760., 620.), 1));
    }

    #[test]
    fn a_system_that_refuses_is_not_asked_for_ever() {
        let mut fit = WindowFit::new(760.);
        let (_, asked) = settle(&mut fit, (505., 319.), 501., |_| (600., 400.));
        assert!(asked <= 2, "asked {asked} times");
        let wild = |(w, h): Size| (w * 2., h * 2.);
        let (_, asked) = settle(&mut WindowFit::new(760.), (505., 319.), 501., wild);
        assert_eq!(asked, 1 + usize::from(CORRECTIONS));
    }

    #[test]
    fn a_size_not_given_yet_is_waited_for() {
        let mut fit = WindowFit::new(760.);
        assert!(fit.next((760., 480.), 501.).is_some());
        assert_eq!(fit.next((760., 480.), 501.), None);
    }
}
