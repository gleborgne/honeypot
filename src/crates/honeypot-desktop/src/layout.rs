//! Window-size rules shared by the screens: breakpoints, clamped rail widths, keyboard focus.
//!
//! Widths come from the window viewport (logical pixels), so a screen lays itself out the same
//! way whatever the monitor scale.

use gpui_kit::*;

/// The three window widths the screens design for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Breakpoint {
    /// Below 1400 px: a laptop screen. Side panels hide behind a toggle.
    Compact,
    /// 1400 to 1999 px.
    Regular,
    /// 2000 px and more: room for split views.
    Wide,
}

impl Breakpoint {
    pub fn of_width(width: f32) -> Self {
        if width < 1400. {
            Breakpoint::Compact
        } else if width < 2000. {
            Breakpoint::Regular
        } else {
            Breakpoint::Wide
        }
    }

    pub fn of(window: &Window) -> Self {
        Self::of_width(viewport_width(window))
    }
}

/// Width of the window content, in logical pixels.
pub fn viewport_width(window: &Window) -> f32 {
    f32::from(window.viewport_size().width)
}

/// Height of the window content, in logical pixels.
pub fn viewport_height(window: &Window) -> f32 {
    f32::from(window.viewport_size().height)
}

/// CSS-like `clamp(min, pct% of viewport, max)`.
pub fn clamp_width(viewport: f32, min: f32, pct: f32, max: f32) -> f32 {
    (viewport * pct / 100.).clamp(min, max)
}

/// Width of a list rail on the left of a screen (task list): clamp(260, 20%, 380).
pub fn list_rail(window: &Window) -> Pixels {
    px(clamp_width(viewport_width(window), 260., 20., 380.))
}

/// Width of a detail panel on the right of a screen: clamp(260, 22%, 400).
pub fn side_panel(window: &Window) -> Pixels {
    px(clamp_width(viewport_width(window), 260., 22., 400.))
}

/// True while a dialog or a menu of the shell sits over the screen.
pub fn overlay_open(shell: &crate::app::Shell) -> bool {
    shell.project_menu
        || shell.launch.is_some()
        || shell.remove_project.is_some()
        || shell.close_task.is_some()
        || shell.lightbox.is_some()
}

/// Gives the keyboard focus to a screen container, so its single-letter shortcuts work.
/// Only when nothing has the focus, or when it sits on the container of another screen
/// (`others`, left behind by a route change): never steals it from a text field.
pub fn claim_focus(
    handle: &FocusHandle,
    others: &[&FocusHandle],
    overlay_open: bool,
    window: &mut Window,
    cx: &mut App,
) {
    if overlay_open {
        return;
    }
    let free = match window.focused(cx) {
        None => true,
        Some(focused) => others.iter().any(|o| **o == focused),
    };
    if free {
        window.focus(handle, cx);
    }
}

/// A key of a single-letter shortcut: only when the container itself has the focus (never
/// while typing in a field) and without modifiers.
pub fn plain_key<'a>(
    event: &'a KeyDownEvent,
    handle: &FocusHandle,
    window: &Window,
) -> Option<&'a str> {
    let m = &event.keystroke.modifiers;
    if !handle.is_focused(window) || m.control || m.alt || m.platform || m.function {
        return None;
    }
    Some(event.keystroke.key.as_str())
}

#[cfg(test)]
mod tests {
    use super::{Breakpoint, clamp_width};

    #[test]
    fn breakpoints() {
        assert_eq!(Breakpoint::of_width(1280.), Breakpoint::Compact);
        assert_eq!(Breakpoint::of_width(1400.), Breakpoint::Regular);
        assert_eq!(Breakpoint::of_width(1999.), Breakpoint::Regular);
        assert_eq!(Breakpoint::of_width(2560.), Breakpoint::Wide);
    }

    #[test]
    fn clamp() {
        assert_eq!(clamp_width(1000., 260., 20., 380.), 260.);
        assert_eq!(clamp_width(1600., 260., 20., 380.), 320.);
        assert_eq!(clamp_width(2560., 260., 20., 380.), 380.);
    }
}
