//! "Reduce motion", a setting of the system: some people are sick when things move. GPUI then
//! draws every animation as it ends, but does not read the setting by itself.
//!
//! Read when a window opens and each time one comes to the front: whoever changes the setting comes
//! back to the app after. Not read on Linux, where each desktop keeps it in its own place.

use gpui_kit::*;

/// Follows the setting as long as `window`, which shows `T`, is open.
pub fn follow<T: 'static>(window: &mut Window, cx: &mut Context<T>) {
    read(cx);
    cx.observe_window_activation(window, |_, window, cx| {
        if window.is_window_active() {
            read(cx);
        }
    })
    .detach();
}

fn read(cx: &mut App) {
    // A test says itself what it wants: it must not depend on the machine.
    if let Some(reduced) = is_asked().filter(|_| !cfg!(test)) {
        cx.set_reduce_motion(reduced);
    }
}

/// `None`: the system does not say.
#[cfg(windows)]
fn is_asked() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW,
    };

    let mut shown: i32 = 1;
    // SAFETY: this question writes one BOOL, where the pointer says.
    let told =
        unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut shown).cast(), 0) };
    (told != 0).then_some(shown == 0)
}

#[cfg(target_os = "macos")]
fn is_asked() -> Option<bool> {
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    Some(workspace.accessibilityDisplayShouldReduceMotion())
}

#[cfg(not(any(windows, target_os = "macos")))]
fn is_asked() -> Option<bool> {
    None
}
