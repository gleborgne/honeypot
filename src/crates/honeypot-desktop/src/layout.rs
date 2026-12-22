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
        || shell.cockpit.life.confirm.is_some()
}

/// Gives the keyboard focus to a screen root with its own shortcuts (DESIGN.md "Focus and
/// keyboard"), through `Shell::claim_focus`. Also takes it back from the root of another
/// screen, left focused by a route change. Never while a dialog is open, never from a field.
pub fn claim_focus(
    shell: &crate::app::Shell,
    handle: &FocusHandle,
    window: &mut Window,
    cx: &mut App,
) {
    if overlay_open(shell) {
        return;
    }
    let screens = [
        &shell.cockpit.focus,
        &shell.thread.focus,
        &shell.review.focus,
    ];
    let stale = window
        .focused(cx)
        .is_some_and(|focused| &focused != handle && screens.iter().any(|s| **s == focused));
    if stale {
        window.focus(handle, cx);
    } else {
        shell.claim_focus(handle, window, cx);
    }
}

/// Call it in the `on_scroll` around a list that sits in a page that scrolls too. GPUI
/// gives the wheel to every scroll area under the pointer: while the list still moves the page
/// must not, and once the list is at its end the page takes over.
pub fn hold_page_scroll(list: &UniformListScrollHandle, cx: &mut App) {
    let list = list.0.borrow();
    let (offset, max) = (list.base_handle.offset().y, list.base_handle.max_offset().y);
    if scrolls_inside(offset.into(), max.into()) {
        cx.stop_propagation();
    }
}

/// `offset` is what the wheel just asked for (0 at the top, `-max` at the end), before it is
/// brought back inside the list.
fn scrolls_inside(offset: f32, max: f32) -> bool {
    max > 0. && (-max..=0.).contains(&offset)
}

#[cfg(test)]
mod tests {
    use super::{Breakpoint, clamp_width, scrolls_inside};

    #[test]
    fn a_list_keeps_the_wheel_until_its_end() {
        assert!(scrolls_inside(-40., 100.));
        assert!(!scrolls_inside(-140., 100.), "past the end: the page moves");
        assert!(!scrolls_inside(40., 100.), "past the top: the page moves");
        assert!(!scrolls_inside(0., 0.), "a short list never holds the page");
    }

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
