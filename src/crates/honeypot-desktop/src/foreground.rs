//! The program the human is in when the note window opens: its screen, and the keyboard given
//! back to it once the window closes. A check (`--quiet`) takes the keyboard from nobody.

use gpui_kit::*;

use crate::quiet;

/// What was in front before our window.
#[derive(Default)]
pub struct Front {
    #[cfg(windows)]
    window: isize,
    #[cfg(target_os = "macos")]
    program: Option<objc2::rc::Retained<objc2_app_kit::NSRunningApplication>>,
}

#[cfg(windows)]
mod system {
    use gpui_kit::{DisplayId, Window};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, IsWindow, SetForegroundWindow,
    };

    use super::Front;

    fn handle(window: &Window) -> Option<HWND> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        match handle.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub fn remember() -> Front {
        // SAFETY: asks which window has the keyboard, takes no pointer.
        let window = unsafe { GetForegroundWindow() } as isize;
        Front { window }
    }

    /// The screen of the window in front.
    pub fn display(front: &Front) -> Option<DisplayId> {
        if front.window == 0 {
            return None;
        }
        // SAFETY: an unknown handle gives the nearest screen.
        let monitor = unsafe { MonitorFromWindow(front.window as HWND, MONITOR_DEFAULTTONEAREST) };
        (!monitor.is_null()).then(|| DisplayId::new(monitor as u64))
    }

    /// Windows allows it: the human has just pressed the keys of this program.
    pub fn take(window: &Window) {
        if let Some(ours) = handle(window) {
            // SAFETY: the handle of a window that exists.
            unsafe { SetForegroundWindow(ours) };
        }
    }

    /// Only while our window still has the keyboard: the human may have gone elsewhere.
    pub fn give_back(front: &Front, window: &Window) {
        let Some(ours) = handle(window) else {
            return;
        };
        let previous = front.window as HWND;
        // SAFETY: both calls accept a handle whose window is gone.
        unsafe {
            if GetForegroundWindow() == ours && previous != ours && IsWindow(previous) != 0 {
                SetForegroundWindow(previous);
            }
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use gpui_kit::{DisplayId, Window};
    use objc2_app_kit::{NSApplicationActivationOptions, NSWorkspace};

    use super::Front;

    pub fn remember() -> Front {
        Front {
            program: NSWorkspace::sharedWorkspace().frontmostApplication(),
        }
    }

    /// The main screen of GPUI: the screen is not asked of the other program.
    pub fn display(_: &Front) -> Option<DisplayId> {
        None
    }

    /// `cx.activate` does it.
    pub fn take(_: &Window) {}

    pub fn give_back(front: &Front, window: &Window) {
        if let (true, Some(program)) = (window.is_window_active(), &front.program) {
            program.activateWithOptions(NSApplicationActivationOptions(0));
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod system {
    use gpui_kit::{DisplayId, Window};

    use super::Front;

    pub fn remember() -> Front {
        Front::default()
    }

    pub fn display(_: &Front) -> Option<DisplayId> {
        None
    }

    pub fn take(_: &Window) {}

    pub fn give_back(_: &Front, _: &Window) {}
}

pub fn remember() -> Front {
    system::remember()
}

pub fn display(front: &Front) -> Option<DisplayId> {
    system::display(front)
}

/// Brings our window to the human, who has just pressed its keys.
pub fn take(window: &Window, cx: &mut App) {
    if quiet::is_on() {
        return;
    }
    cx.activate(true);
    system::take(window);
}

/// Before our window closes: the keyboard goes back where it was.
pub fn give_back(front: &Front, window: &Window) {
    if !quiet::is_on() {
        system::give_back(front, window);
    }
}
