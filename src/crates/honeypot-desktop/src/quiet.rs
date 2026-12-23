//! Quiet mode (`--quiet`): the app is run by a check (`scripts/drive-hidden.ps1`), not by a person.
//!
//! The check runs on a hidden desktop, but a tray icon, a toast, or a program the app starts would
//! still show on the screen of the person at the machine. In this mode there is no tray icon and no
//! toast, no other program is opened, and closing the window ends the app.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(false);

pub fn turn_on() {
    ON.store(true, Ordering::Relaxed);
}

pub fn is_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// Whether to skip opening `target` outside the app. Says so on the error output, where a check
/// can see that the button worked.
pub fn skips_opening(target: &str) -> bool {
    if is_on() {
        eprintln!("honeypot-desktop: quiet, not opened: {target}");
    }
    is_on()
}
