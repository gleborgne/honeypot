//! Which panels stand beside the conversation of the Discussion page. The conversation comes
//! first: a panel stays in view only when enough room is left to read and to write.

/// The list of the chats, on the left.
pub const LIST_WIDTH: f32 = 270.;
/// The folder, the changed files and the permissions, on the right.
pub const DETAILS_WIDTH: f32 = 290.;

/// The room the conversation keeps before the panel on the right may stand beside it.
const WITH_DETAILS: f32 = 640.;
/// The same before the list may: a chat is changed more often than its folder is looked at.
const WITH_LIST: f32 = 500.;

/// Below this window width the navigation of the Configuration section is narrower.
const LARGE_WINDOW: f32 = 1400.;

/// The width of the navigation of the Configuration section, in a window this wide.
pub fn config_nav_width(window: f32) -> f32 {
    if window < LARGE_WINDOW { 168. } else { 208. }
}

/// What stands beside the conversation. What does not is one button away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChatLayout {
    /// The list of the chats is in view; if not, it is a picker.
    pub list: bool,
    /// The panel on the right is in view; if not, it is a drawer.
    pub details: bool,
}

impl ChatLayout {
    /// For a window this wide, in logical pixels.
    pub fn of_window(window: f32) -> Self {
        Self::of_room(window - config_nav_width(window))
    }

    /// `room`: what is left once the navigation is drawn. The panel on the right goes first.
    fn of_room(room: f32) -> Self {
        Self {
            list: room - LIST_WIDTH >= WITH_LIST,
            details: room - LIST_WIDTH - DETAILS_WIDTH >= WITH_DETAILS,
        }
    }

    /// The width left to the conversation.
    pub fn conversation(self, window: f32) -> f32 {
        let list = if self.list { LIST_WIDTH } else { 0. };
        let details = if self.details { DETAILS_WIDTH } else { 0. };
        window - config_nav_width(window) - list - details
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn panels(window: f32) -> (bool, bool) {
        let layout = ChatLayout::of_window(window);
        (layout.list, layout.details)
    }

    #[test]
    fn the_right_panel_goes_first_then_the_list() {
        assert_eq!(panels(1920.), (true, true));
        assert_eq!(panels(1200.), (true, false));
        assert_eq!(panels(850.), (false, false));
    }

    #[test]
    fn a_screen_at_150_percent_still_shows_the_conversation() {
        // 1920, 1440 and 1280 screen pixels, once divided by 1.5.
        assert_eq!(panels(1280.), (true, false));
        assert_eq!(panels(960.), (true, false));
        assert_eq!(panels(853.), (false, false));
    }

    #[test]
    fn the_conversation_is_never_squeezed_by_a_panel() {
        for window in (640..2600).map(|width| width as f32) {
            let layout = ChatLayout::of_window(window);
            let left = layout.conversation(window);
            assert!(!layout.details || left >= WITH_DETAILS, "{window}: {left}");
            assert!(!layout.list || left >= WITH_LIST, "{window}: {left}");
            assert!(left >= 470., "{window}: {left}");
            assert!(
                layout.list || !layout.details,
                "{window}: the list goes last"
            );
        }
    }
}
