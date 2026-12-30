//! When the message box under a conversation folds to one line: in a low window, while nobody
//! writes in it, so that the conversation keeps the height.

/// Below this window height, in logical pixels, an idle box folds. A 1920 x 1080 screen at 150 %
/// is under it; a 1440 x 920 window at 100 % is over it.
const SHORT_WINDOW: f32 = 720.;

/// What the message box is in at this moment.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Moment {
    /// Height of the window content, in logical pixels.
    pub window_height: f32,
    /// Something in it must stay in view: text, a picture, an open menu, an error to read. A
    /// message being sent counts too: its words stay in the box until the service has them.
    pub holds: bool,
    /// The field or one of the buttons of the box has the keyboard.
    pub focused: bool,
    /// A mouse button is down.
    pub pressed: bool,
}

/// Whether the box is one line now; `folded`: whether it was.
///
/// Pressing the mouse moves the keyboard before the click is over. The box then waits for the
/// button to come up: moved in between, what is under the pointer would miss its click.
pub fn folds(folded: bool, now: Moment) -> bool {
    let may = now.window_height < SHORT_WINDOW && !now.holds;
    may && if now.pressed { folded } else { !now.focused }
}

/// A release can move focus from the frame to its field even in a tall window.
/// In a short window, reevaluate the fold with the final focus after the click.
pub fn needs_settle(height: f32, frame_focused: bool) -> bool {
    frame_focused || height < SHORT_WINDOW
}

/// What stays in the field once `sent` left it: what was written after it, or everything when the
/// field holds something else by now.
pub fn after_sending<'a>(now: &'a str, sent: &str) -> &'a str {
    now.strip_prefix(sent).map_or(now, str::trim_start)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_was_sent_leaves_the_field() {
        assert_eq!(after_sending("Hello", "Hello"), "");
        assert_eq!(after_sending("Hello\n\nMore", "Hello"), "More");
        assert_eq!(after_sending("Other", "Hello"), "Other");
    }

    #[test]
    fn only_a_short_window_or_focus_transfer_needs_a_release_redraw() {
        for height in [600., 720., 920.] {
            assert!(needs_settle(height, true));
            assert_eq!(needs_settle(height, false), height == 600.);
        }
    }

    const IDLE: Moment = Moment {
        window_height: 600.,
        holds: false,
        focused: false,
        pressed: false,
    };

    #[test]
    fn an_idle_box_folds_in_a_low_window_only() {
        assert!(folds(false, IDLE));
        // 1440 x 920 and 1280 x 820, at 100 %.
        for window_height in [920., 820., SHORT_WINDOW] {
            let tall = Moment {
                window_height,
                ..IDLE
            };
            assert!(!folds(false, tall), "{window_height}");
            assert!(!folds(true, tall), "{window_height}: made taller");
        }
    }

    #[test]
    fn it_opens_with_the_keyboard_and_folds_without() {
        let focused = Moment {
            focused: true,
            ..IDLE
        };
        assert!(!folds(true, focused));
        assert!(!folds(false, focused));
        assert!(folds(false, IDLE));
    }

    #[test]
    fn it_never_folds_on_what_it_holds() {
        for (focused, pressed) in [(false, false), (true, false), (false, true), (true, true)] {
            let holds = Moment {
                holds: true,
                focused,
                pressed,
                ..IDLE
            };
            assert!(!folds(false, holds));
            assert!(!folds(true, holds), "a picture added to the folded line");
        }
    }

    #[test]
    fn nothing_moves_under_a_pressed_mouse() {
        for focused in [false, true] {
            let pressed = Moment {
                focused,
                pressed: true,
                ..IDLE
            };
            assert!(folds(true, pressed));
            assert!(!folds(false, pressed));
        }
    }
}
