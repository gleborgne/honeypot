//! Starting with the session of the person: the app opens without a window (`--background`), its
//! icon next to the clock.
//!
//! With the session and not with the computer: the agents work with the accounts, the programs and
//! the files of the person, which exist only once they are signed in.
//!
//! The system holds the choice, not a file of ours: what the person changes in the Task Manager of
//! Windows, or in the settings of a Linux desktop, shows here too.

use std::io;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

/// The argument that starts the app without its window.
pub const BACKGROUND: &str = "--background";

/// The choice of a run that must leave the computer as it is (demo, check).
static IN_MEMORY: Mutex<Option<bool>> = Mutex::new(None);

fn in_memory() -> MutexGuard<'static, Option<bool>> {
    IN_MEMORY.lock().unwrap_or_else(|e| e.into_inner())
}

/// From now on the choice lasts for the run only, and nothing is written.
pub fn keep_in_memory() {
    *in_memory() = Some(false);
}

/// Whether the choice makes sense here. A development build must not start with the session: it
/// would take the place of the installed app.
pub fn is_offered() -> bool {
    in_memory().is_some()
        || (cfg!(any(windows, target_os = "linux")) && cfg!(not(debug_assertions)))
}

pub fn is_on() -> bool {
    if let Some(on) = *in_memory() {
        return on;
    }
    std::env::current_exe().is_ok_and(|exe| system::is_on(&exe))
}

pub fn set(on: bool) -> io::Result<()> {
    if let Some(kept) = in_memory().as_mut() {
        *kept = on;
        return Ok(());
    }
    system::set(&std::env::current_exe()?, on)
}

/// The list of the programs Windows starts with the session of this user.
#[cfg(windows)]
mod system {
    use super::*;
    use crate::identity::wide;
    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::*;

    /// The value the uninstaller removes (`installer/honeypot.iss`).
    pub const VALUE: &str = "HoneyPot";
    pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    /// Where the Task Manager notes what the person switched off there.
    pub const APPROVED: &str =
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    pub fn is_on(exe: &Path) -> bool {
        is_on_in(RUN, APPROVED, exe)
    }

    pub fn set(exe: &Path, on: bool) -> io::Result<()> {
        set_in(RUN, APPROVED, exe, on)
    }

    fn command(exe: &Path) -> String {
        format!("\"{}\" {BACKGROUND}", exe.display())
    }

    pub fn is_on_in(run: &str, approved: &str, exe: &Path) -> bool {
        let ours: Vec<u8> = bytes(&wide(&command(exe)));
        let listed = read(run, RRF_RT_REG_SZ).is_some_and(|value| value == ours);
        // An odd first byte: switched off in the Task Manager.
        let refused = read(approved, RRF_RT_REG_BINARY)
            .and_then(|value| value.first().copied())
            .is_some_and(|state| state % 2 == 1);
        listed && !refused
    }

    pub fn set_in(run: &str, approved: &str, exe: &Path, on: bool) -> io::Result<()> {
        if on {
            let (key, name, value) = (wide(run), wide(VALUE), wide(&command(exe)));
            let size = u32::try_from(value.len() * 2).map_err(io::Error::other)?;
            // SAFETY: the three texts are NUL-terminated UTF-16 strings that outlive the call, and
            // `size` is the size of `value` in bytes, its NUL included.
            check(unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    value.as_ptr().cast(),
                    size,
                )
            })?;
        } else {
            delete(run)?;
        }
        // The choice made here replaces the one of the Task Manager.
        delete(approved)
    }

    fn delete(key: &str) -> io::Result<()> {
        let (key, name) = (wide(key), wide(VALUE));
        // SAFETY: both are NUL-terminated UTF-16 strings that outlive the call.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) } {
            ERROR_FILE_NOT_FOUND => Ok(()),
            code => check(code),
        }
    }

    fn check(code: u32) -> io::Result<()> {
        if code == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(code as i32))
        }
    }

    fn read(key: &str, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
        let (key, name) = (wide(key), wide(VALUE));
        let mut value = vec![0_u8; 4096];
        let mut size = value.len() as u32;
        // SAFETY: the texts are NUL-terminated UTF-16 strings, and `size` is the room in `value`;
        // all of them outlive the call. A value that does not fit is an error.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                kind,
                std::ptr::null_mut(),
                value.as_mut_ptr().cast(),
                &mut size,
            )
        };
        value.truncate(size as usize);
        (code == ERROR_SUCCESS).then_some(value)
    }

    fn bytes(text: &[u16]) -> Vec<u8> {
        text.iter().flat_map(|unit| unit.to_le_bytes()).collect()
    }

    #[cfg(test)]
    pub mod tests {
        use super::*;

        /// Two keys of the test alone: the real ones belong to the person at the machine.
        struct Keys(String);

        impl Drop for Keys {
            fn drop(&mut self) {
                let key = wide(&self.0);
                // SAFETY: a NUL-terminated UTF-16 string that outlives the call.
                unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, key.as_ptr()) };
            }
        }

        #[test]
        fn the_choice_is_written_read_and_removed() {
            let keys = Keys(format!(r"Software\HoneyPot.Test.{}", std::process::id()));
            let (run, approved) = (format!(r"{}\Run", keys.0), format!(r"{}\Ok", keys.0));
            let exe = Path::new(r"C:\Program Files\HoneyPot\honeypot-desktop.exe");
            let on = |exe| is_on_in(&run, &approved, exe);

            assert!(!on(exe));
            set_in(&run, &approved, exe, false).unwrap();
            set_in(&run, &approved, exe, true).unwrap();
            assert!(on(exe));
            // Another copy of the app does not start with the session.
            assert!(!on(Path::new(r"D:\HoneyPot\honeypot-desktop.exe")));

            // Switched off in the Task Manager, then on again here.
            let (key, name) = (wide(&approved), wide(VALUE));
            let refused = [3_u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
            // SAFETY: NUL-terminated strings, and the size is the one of `refused`.
            let code = unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_BINARY,
                    refused.as_ptr().cast(),
                    refused.len() as u32,
                )
            };
            check(code).unwrap();
            assert!(!on(exe));
            set_in(&run, &approved, exe, true).unwrap();
            assert!(on(exe));

            set_in(&run, &approved, exe, false).unwrap();
            assert!(!on(exe));
        }

        #[test]
        fn the_uninstaller_removes_the_same_values() {
            let script =
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../installer/honeypot.iss");
            let script = std::fs::read_to_string(script).unwrap();
            for key in [RUN, APPROVED] {
                let line = format!("Subkey: \"{key}\"; ValueType: none; ValueName: \"{VALUE}\"");
                assert!(script.contains(&line), "{line}");
            }
        }
    }
}

/// The autostart entry of the Linux desktops (XDG Autostart).
#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use std::path::PathBuf;

    fn file() -> Option<PathBuf> {
        let set = |name| std::env::var_os(name).filter(|value| !value.is_empty());
        let config = set("XDG_CONFIG_HOME").map(PathBuf::from);
        let config = config.or_else(|| Some(PathBuf::from(set("HOME")?).join(".config")))?;
        Some(config.join("autostart/honeypot.desktop"))
    }

    pub fn is_on(exe: &Path) -> bool {
        let text = file().and_then(|file| std::fs::read_to_string(file).ok());
        text.is_some_and(|text| entry::starts(&text, exe))
    }

    pub fn set(exe: &Path, on: bool) -> io::Result<()> {
        let file = file().ok_or(io::ErrorKind::NotFound)?;
        if on {
            if let Some(folder) = file.parent() {
                std::fs::create_dir_all(folder)?;
            }
            return std::fs::write(file, entry::text(exe));
        }
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod system {
    use super::*;

    pub fn is_on(_: &Path) -> bool {
        false
    }

    pub fn set(_: &Path, _: bool) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }
}

/// What the autostart entry of a Linux desktop says.
#[cfg(any(target_os = "linux", test))]
mod entry {
    use super::*;

    /// The command line, quoted as the Desktop Entry specification asks: once for the argument,
    /// then once more for the text value. `%` starts a field code.
    fn command(exe: &Path) -> String {
        let mut quoted = String::new();
        for letter in exe.display().to_string().chars() {
            if matches!(letter, '"' | '`' | '$' | '\\') {
                quoted.push('\\');
            }
            quoted.push(letter);
        }
        let quoted = quoted.replace('\\', r"\\").replace('%', "%%");
        format!("Exec=\"{quoted}\" {BACKGROUND}")
    }

    /// `TryExec`: once the app is removed, the desktop leaves the entry aside.
    pub fn text(exe: &Path) -> String {
        let command = command(exe);
        let exe = exe.display().to_string().replace('\\', r"\\");
        format!(
            "[Desktop Entry]\nType=Application\nName=HoneyPot\n{command}\nTryExec={exe}\n\
             Icon=honeypot\nTerminal=false\n"
        )
    }

    /// Whether the entry starts this program, and was not switched off by the desktop.
    pub fn starts(text: &str, exe: &Path) -> bool {
        let command = command(exe);
        let has = |wanted: &str| text.lines().any(|line| line.trim() == wanted);
        has(&command) && !has("Hidden=true") && !has("X-GNOME-Autostart-enabled=false")
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_entry_starts_the_app_until_the_desktop_switches_it_off() {
            let exe = Path::new("/home/ana/my $apps/100%/honeypot-desktop");
            let text = text(exe);
            let line = "Exec=\"/home/ana/my \\\\$apps/100%%/honeypot-desktop\" --background";
            assert!(text.lines().any(|l| l == line), "{text}");
            assert!(starts(&text, exe));
            assert!(!starts(&text, Path::new("/usr/bin/honeypot-desktop")));
            assert!(!starts(&format!("{text}Hidden=true\n"), exe));
            let gnome = format!("{text}X-GNOME-Autostart-enabled=false\n");
            assert!(!starts(&gnome, exe));
        }
    }
}
