//! Who the app is for Windows: its application id and the mark that says it is running.
//!
//! The installer (`installer/honeypot.iss`) uses the same names: the Start menu shortcut carries
//! [`APP_ID`], and an install or an uninstall waits while [`RUNNING_MUTEX`] exists.

/// The AppUserModelID: groups the windows under the pinned icon and signs the toasts.
#[cfg(any(windows, test))]
pub const APP_ID: &str = "HoneyPot.Desktop";

/// The named mutex held while the installed app runs.
#[cfg(any(windows, test))]
const RUNNING_MUTEX: &str = "HoneyPot.Desktop.Running";

/// Tells Windows who this process is. To call once, before the first window.
#[cfg(windows)]
pub fn declare() {
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;

    let id = wide(APP_ID);
    // SAFETY: `id` is a NUL-terminated UTF-16 string that outlives the call. A failure only
    // leaves the default id.
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(id.as_ptr());
    }
    // A debug build is not the installed app: it must not hold back an install.
    if cfg!(not(debug_assertions)) {
        let name = wide(RUNNING_MUTEX);
        // SAFETY: `name` is a NUL-terminated UTF-16 string that outlives the call; a null
        // security descriptor is allowed. The handle stays open on purpose: Windows closes it
        // when the process ends.
        unsafe {
            CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        }
    }
}

#[cfg(not(windows))]
pub fn declare() {}

/// The id to send toasts under, when Windows knows it: through the Start menu shortcut of the
/// installer. A toast sent under an unknown id is dropped silently.
#[cfg(windows)]
pub fn toast_id() -> Option<&'static str> {
    let shortcut = std::path::PathBuf::from(std::env::var_os("APPDATA")?)
        .join(r"Microsoft\Windows\Start Menu\Programs\HoneyPot.lnk");
    shortcut.is_file().then_some(APP_ID)
}

/// A text as the Windows functions take it.
#[cfg(windows)]
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_installer_uses_the_same_names() {
        let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../installer/honeypot.iss");
        let script = std::fs::read_to_string(script).unwrap();
        assert!(script.contains(&format!("AppMutex={RUNNING_MUTEX}")));
        assert!(script.contains(&format!("AppUserModelID: \"{APP_ID}\"")));
        assert!(script.contains(r#"Name: "{userprograms}\HoneyPot""#));
    }
}
